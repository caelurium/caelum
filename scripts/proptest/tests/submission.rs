use caelum_core::application::{
    Command, Event, Provider, QueueState, Reply, Scope, Summary, Workspace,
};
use caelum_protocol::{CodexEvent, SessionHistoryPage};
use proptest::prelude::*;
use serde_json::json;

#[derive(Clone, Copy, Debug)]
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

impl Trial {
    fn new() -> Self {
        let mut app = Self::default();
        let index = app.workspace.new_session(Scope {
            project: "/project".into(),
            provider: Provider::Codex,
        });
        app.workspace.sessions[index].remote_id = Some("thread".into());
        app
    }

    // Map a uniform draw to a legal action in the current state. Repeated entries
    // weight failures, disconnects and deadlines towards the retry paths.
    fn choose(&self, draw: u16) -> Option<Action> {
        use Action::*;
        let s = &self.workspace.sessions[0];
        if self.admitted.is_some() {
            return None;
        }
        let mut choices = vec![];
        if self.prompts.len() < 3 && s.failed_prompt.is_none() && !s.disconnected && s.can_submit()
        {
            choices.push(Send);
        }
        if matches!(self.pending, Some(Request::Send(..))) && !s.stopping() {
            choices.push(Cancel);
            if !s.disconnected {
                choices.extend([Disconnect; 3]);
            }
        }
        if self.pending.is_some() {
            choices.extend([Offline; 5]);
            choices.extend([Fatal, Success]);
        }
        if s.waiting_resume().is_some() {
            choices.extend([Deadline; 4]);
            choices.push(CancelTimer);
        }
        if s.queue_paused() && !s.queue.is_empty() && self.pending.is_none() {
            choices.push(Resume);
        }
        choices
            .get(usize::from(draw) * choices.len() / 65536)
            .copied()
    }

    fn step(&mut self, action: Action) -> Result<(), TestCaseError> {
        let w = &mut self.workspace;
        match action {
            Action::Send => {
                let text = format!("prompt {}", self.prompts.len() + 1);
                self.prompts.push(text.clone());
                prop_assert!(w.send(0, text), "valid prompt rejected");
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
                prop_assert_eq!(
                    &w.sessions[0].queue_state,
                    &QueueState::Active,
                    "retry state survived manual resume"
                );
            }
            Action::Offline | Action::Fatal | Action::Success => {
                let request = self.pending.take().unwrap();
                let id = match request {
                    Request::Send(id, _) | Request::Resume(id) => id,
                };
                let cancelled = w.sessions[0].stopping();
                let reply = match (action, request) {
                    (Action::Offline, _) => Err("connection refused".into()),
                    (Action::Fatal, _) => Err("Invalid API key".into()),
                    (_, Request::Send(_, text)) => {
                        self.admitted = Some(text);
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
                if cancelled && self.admitted.is_none() {
                    prop_assert!(
                        w.sessions[0].waiting_resume().is_none(),
                        "cancelled send scheduled a retry"
                    );
                }
            }
        }
        for (id, cmd) in w.commands() {
            let request = match cmd {
                Command::Send(_, text, ..) => {
                    prop_assert!(!w.sessions[0].disconnected, "sent before reconnect");
                    Request::Send(id, text)
                }
                Command::Resume(_) => Request::Resume(id),
                _ => continue,
            };
            prop_assert!(
                self.pending.replace(request).is_none(),
                "overlapping requests"
            );
        }
        let s = &w.sessions[0];
        let mut actual = Vec::new();
        actual.extend(s.failed_prompt.iter());
        actual.extend(self.admitted.iter());
        if let Some(Request::Send(_, text)) = &self.pending {
            actual.push(text);
        }
        actual.extend(s.queue.iter().map(|p| &p.text));
        prop_assert!(
            actual.into_iter().eq(&self.prompts),
            "lost, duplicated or reordered prompt"
        );
        if matches!(s.queue_state, QueueState::Retrying { .. }) {
            prop_assert!(self.pending.is_some(), "retry has no outstanding request");
        }
        Ok(())
    }
}

#[test]
fn submission() {
    use proptest::test_runner::TestRunner;
    use std::cell::Cell;
    let steps = Cell::new(0);
    let mut runner = TestRunner::new(ProptestConfig {
        source_file: Some(concat!(env!("CARGO_MANIFEST_DIR"), "/", file!())),
        failure_persistence: Some(Box::new(
            proptest::test_runner::FileFailurePersistence::WithSource("regressions"),
        )),
        ..Default::default()
    });
    runner
        .run(&any::<[u16; 24]>(), |draws| {
            let mut app = Trial::new();
            let mut trace = vec![];
            for draw in draws {
                let Some(action) = app.choose(draw) else {
                    break;
                };
                trace.push(action);
                if let Err(error) = app.step(action) {
                    return Err(TestCaseError::fail(format!("{trace:?}: {error}")));
                }
            }
            steps.set(steps.get() + trace.len());
            Ok(())
        })
        .unwrap();
    eprintln!(
        "{} generated cases plus saved regressions, {} total steps",
        runner.config().cases,
        steps.get()
    );
}
