use caelum_core::application::{
    Command, Event, Provider, QueueState, Reply, Scope, Summary, Workspace,
};
use caelum_protocol::{CodexEvent, SessionHistoryPage};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tear_host::{serve_tests, Choice, Failure, Host, HostCtx, Hosts, Test, TestInfo, World};

struct Queue;

#[derive(Clone, Copy, Serialize, Deserialize)]
enum Action {
    Send,
    Cancel,
    Disconnect,
    Deadline,
    CancelTimer,
    Resume,
    Offline,
    Fatal,
    Success,
}

#[derive(Serialize)]
enum Request {
    Send(u64, String),
    Resume(u64),
}

#[derive(Default)]
struct Trial {
    workspace: Workspace,
    pending: Option<Request>,
    prompts: Vec<String>,
    admitted: Option<String>,
}

impl Host for Queue {
    type App = Trial;
    type Action = Action;
    type Reply = ();
    type Snap = Value;

    fn open(&self, _: &HostCtx) -> Result<Trial, Failure> {
        let mut app = Trial::default();
        let index = app.workspace.new_session(Scope {
            project: "/project".into(),
            provider: Provider::Codex,
        });
        app.workspace.sessions[index].remote_id = Some("thread".into());
        Ok(app)
    }

    fn act(&self, app: &mut Trial, action: Action, _: &HostCtx) -> Result<(), Failure> {
        let w = &mut app.workspace;
        match action {
            Action::Send => {
                let text = format!("prompt {}", app.prompts.len() + 1);
                app.prompts.push(text.clone());
                if !w.send(0, text) {
                    return Err(Failure::assert("submit", "valid prompt rejected"));
                }
            }
            Action::Cancel => w.cancel(0),
            Action::Disconnect => w.apply(Event::Codex(CodexEvent {
                project_path: w.sessions[0].scope.project.clone(),
                method: "codex/processExited".into(),
                params: json!({}),
                request_id: None,
            })),
            Action::Deadline => {
                let at = w.sessions[0].waiting_resume().unwrap().resume_at_ms;
                w.poll_auto_resume(at);
            }
            Action::CancelTimer => {
                w.cancel_auto_resume(0);
            }
            Action::Resume => {
                w.resume_queue(0);
                if w.sessions[0].queue_state != QueueState::Active {
                    return Err(Failure::assert(
                        "manual-resume",
                        "retry state survived manual resume",
                    ));
                }
            }
            Action::Offline | Action::Fatal | Action::Success => {
                let request = app.pending.take().unwrap();
                let id = match request {
                    Request::Send(id, _) | Request::Resume(id) => id,
                };
                let cancelled = w.sessions[0].stopping();
                let reply = match (action, request) {
                    (Action::Offline, _) => Err("connection refused".into()),
                    (Action::Fatal, _) => Err("Invalid API key".into()),
                    (_, Request::Send(_, text)) => {
                        app.admitted = Some(text);
                        Ok(Reply::Sent(None))
                    }
                    (_, Request::Resume(_)) => Ok(Reply::Resumed(
                        Summary {
                            key: w.sessions[0].key().unwrap(),
                            title: "Thread".into(),
                            working: false,
                            options: Default::default(),
                            updated_at: None,
                            parent_id: None,
                        },
                        SessionHistoryPage {
                            data: vec![],
                            next_cursor: None,
                            is_working: Some(false),
                            model: None,
                            effort: None,
                            agent: None,
                        },
                    )),
                };
                w.apply(Event::Completed(id, reply));
                if cancelled && app.admitted.is_none() && w.sessions[0].waiting_resume().is_some() {
                    return Err(Failure::assert(
                        "cancel",
                        "cancelled send scheduled a retry",
                    ));
                }
            }
        }
        for (id, cmd) in w.commands() {
            let request = match cmd {
                Command::Send(..) if w.sessions[0].disconnected => {
                    return Err(Failure::assert("connected", "sent before reconnect"));
                }
                Command::Send(_, text, ..) => Request::Send(id, text),
                Command::Resume(_) => Request::Resume(id),
                _ => continue,
            };
            if app.pending.replace(request).is_some() {
                return Err(Failure::assert("single-flight", "overlapping requests"));
            }
        }
        Ok(())
    }

    fn observe(&self, app: &Trial, _: &HostCtx) -> Option<Value> {
        let s = &app.workspace.sessions[0];
        Some(json!({
            "pending": app.pending, "queued": s.queue.len(), "offline": s.disconnected,
            "waiting": s.waiting_resume().is_some(), "retries": s.queue_state.retries(),
            "paused": s.queue_paused(), "stopping": s.stopping(),
        }))
    }
}

impl Test for Queue {
    type State = ();
    type Action = Action;

    fn info(&self) -> TestInfo {
        TestInfo {
            id: "submission".into(),
            hosts: vec!["workspace".into()],
            max_steps: Some(24),
            ..Default::default()
        }
    }

    fn hosts(&self) -> Hosts {
        Hosts::new().host("workspace", Queue)
    }

    fn state(&self) {}

    fn choices(&self, w: &World<Self::State>) -> Vec<Choice<Action>> {
        use Action::*;
        let app = w.app::<Trial>("workspace");
        let s = &app.workspace.sessions[0];
        let mut choices = vec![];
        // Stop at admission: running turns are outside this test's provider contract.
        if app.admitted.is_some() {
            return choices;
        }
        if app.prompts.len() < 3 && s.failed_prompt.is_none() && !s.disconnected && s.can_submit() {
            choices.push(Choice::exact(Send));
        }
        if matches!(app.pending, Some(Request::Send(..))) && !s.stopping() {
            choices.push(Choice::exact(Cancel));
            if !s.disconnected {
                choices.push(Choice::exact(Disconnect).weight(3));
            }
        }
        if app.pending.is_some() {
            choices.push(Choice::exact(Offline).weight(5));
            choices.push(Choice::exact(Fatal));
            choices.push(Choice::exact(Success));
        }
        if s.waiting_resume().is_some() {
            choices.push(Choice::exact(Deadline).weight(4));
            choices.push(Choice::exact(CancelTimer));
        }
        if s.queue_paused() && !s.queue.is_empty() && app.pending.is_none() {
            choices.push(Choice::exact(Resume));
        }
        choices
    }

    fn act(&self, w: &mut World<Self::State>, action: Action) -> Result<(), Failure> {
        w.send("workspace", action);
        Ok(())
    }

    fn check(&self, w: &World<Self::State>) -> Result<(), Failure> {
        let app = w.app::<Trial>("workspace");
        let s = &app.workspace.sessions[0];
        // Before the first admission every accepted prompt must still be accounted
        // for, including a rejected direct prompt returned to the composer.
        let mut actual = Vec::new();
        actual.extend(s.failed_prompt.iter());
        actual.extend(app.admitted.iter());
        if let Some(Request::Send(_, text)) = &app.pending {
            actual.push(text);
        }
        actual.extend(s.queue.iter().map(|p| &p.text));
        if actual.into_iter().ne(&app.prompts) {
            return Err(Failure::assert(
                "prompts",
                "lost, duplicated or reordered prompt",
            ));
        }
        if matches!(s.queue_state, QueueState::Retrying { .. }) && app.pending.is_none() {
            return Err(Failure::assert(
                "retry-progress",
                "retry has no outstanding request",
            ));
        }
        Ok(())
    }
}

fn main() {
    serve_tests(vec![Box::new(Queue)]).expect("serve workspace test");
}
