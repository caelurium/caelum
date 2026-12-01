use super::{Workspace, live_mut, open};
use caelum_core::application::{
    Entry, EntryKind, Provider, Scope, SessionKey,
    presentation::now,
    swarm::{Activity, Model, Phase, Role, Run, Setup, Turn, Worker, WorkerState},
};
use caelum_protocol::{QuestionPrompt, SessionOrigin};
use serde_json::json;
use std::sync::Arc;

const WRITER_BRIEF: &str = "\
### Update the settings loader first

The CLI and desktop read the same workspace setting. Make the shared loader the source of truth before changing either caller.

- Prefer `workspace.profile` when both keys exist.
- Keep `profile` as a fallback for older checkouts.

### Migrate the callers

**Desktop:** read the active profile from the shared loader and keep the current selection on refresh.

**CLI:** preserve the `--profile` override. Cover both an explicit flag and a workspace default in the migration tests.";

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Scene {
    Launcher,
    Board,
    Messages,
    Orchestrator,
}

pub(crate) fn scene(s: &mut Workspace, scene: Scene) {
    let l = live_mut(s);
    let lead = 0;
    l.app.sessions[lead].scope.provider = Provider::OpenCode;
    l.app.sessions[lead].remote_id = Some("ses_swarm_lead".into());
    l.app.sessions[lead].title = "Settings migration".into();
    l.app.sessions[lead].conversation = Default::default();
    let scope = l.app.sessions[lead].scope.clone();
    let goal = "Migrate the settings API across the workspace";
    let explorer = Model {
        id: Some("example/swift".into()),
        effort: None,
    };
    let writer = Model {
        id: Some("example/coder".into()),
        effort: Some("high".into()),
    };
    l.app.choices.insert(scope.clone(),serde_json::from_value(json!({"models":[
        {"id":"example/swift","name":"Swift","efforts":[]},{"id":"example/coder","name":"Coder","efforts":[{"id":"high","name":"High"}]}],"agents":[],"defaultModel":"example/swift"})).unwrap());
    for id in ["runner-a", "runner-b"] {
        let checkout=serde_json::from_value(json!({
            "source":{"project":scope.project,"repository":"example/project","base":"main","account":"fixture"},
            "opencode_runner":true,"root":"/vm/project",
            "phase":{"Ready":{"branch":"main","machine":{"key":{"host":"Boat","account":"fixture","id":id},"name":id,"state":"ready","auto_stop_unix":null}}}
        })).unwrap();
        l.app.remote.saved.checkouts.insert(id.into(), checkout);
    }
    let mut pool = l.app.swarm_runners(lead);
    for r in &mut pool {
        r.readers = 16;
        r.writers = 9;
        let remote = Scope {
            project: r.project.clone(),
            provider: Provider::OpenCode,
        };
        l.app.choices.insert(remote, l.app.choices[&scope].clone());
    }
    let setup = Setup {
        pool,
        workers: 50,
        writers: 18,
        explorer_model: explorer.clone(),
        writer_model: writer.clone(),
        ..Default::default()
    };
    if scene != Scene::Launcher {
        let finished = scene == Scene::Orchestrator;
        let topics = [
            "Config loader",
            "CLI flags",
            "Desktop preferences",
            "Provider defaults",
            "Snapshot migration",
            "Worktree setup",
            "Model catalogue",
            "Session restore",
            "Command templates",
            "Review settings",
        ];
        let areas = ["Trace", "Map", "Audit", "Update", "Verify"];
        let details = [
            "Reading config.toml and mapping the legacy keys",
            "Checking flag precedence in the CLI",
            "Tracing settings through the desktop composer",
            "Comparing provider defaults against the migration guide",
            "Checking compatibility with saved workspaces",
        ];
        let mut workers = Vec::new();
        let mut questions = Vec::new();
        let started = now().saturating_sub(492_000);
        let mut activity = vec![Activity {
            at: started,
            worker: None,
            text: "Assigned 50 tasks from the pinned Git revision".into(),
        }];
        for n in 0..50 {
            let role = if n >= 32 { Role::Write } else { Role::Explore };
            let model = if role == Role::Write {
                writer.clone()
            } else {
                explorer.clone()
            };
            let title = format!("{} {}", areas[n / 10], topics[n % 10].to_lowercase());
            let brief = details[n % details.len()].to_owned();
            let state = if n >= 43 && !finished {
                WorkerState::Queued
            } else {
                let key = SessionKey {
                    scope: Scope {
                        provider: Provider::OpenCode,
                        project: format!(
                            "{}/0123456789abcdef0123456789abcdef/{}",
                            setup.placement(n).unwrap().project,
                            if role == Role::Write {
                                format!("worker-{:02}", n + 1)
                            } else {
                                "explore".into()
                            }
                        ),
                    },
                    id: format!("ses_swarm_worker_{n}"),
                };
                let child = l.app.new_session(key.scope.clone());
                let session = &mut l.app.sessions[child];
                session.origin = Some(SessionOrigin::Orchestration {
                    orchestration_id: "example".into(),
                    task_id: n.to_string(),
                });
                session.remote_id = Some(key.id.clone());
                session.title = title.clone();
                session.options.model = model.id.clone();
                session.options.effort = model.effort.clone();
                let turn = if finished || n % 4 == 1 {
                    Turn::Complete
                } else {
                    Turn::Running
                };
                session.conversation.set_working(turn == Turn::Running);
                if !finished && (n == 0 || n == 8) {
                    questions.push(QuestionPrompt{provider:"opencode".into(),project_path:key.scope.project.clone(),session_id:key.id.clone(),request_id:format!("swarm-question-{n}"),title:"Keep the legacy settings key as a fallback?".into(),fields:vec![json!({"key":"fallback","type":"boolean","title":"Keep legacy fallback","required":true})]});
                }
                activity.push(Activity {
                    at: started + 7_000 * n as u64,
                    worker: Some(n),
                    text: if turn == Turn::Complete {
                        "Submitted findings"
                    } else {
                        "Started working"
                    }
                    .into(),
                });
                WorkerState::Child { key, turn }
            };
            let report = if state.settled() {
                "Found the legacy callers and documented their replacements.".into()
            } else {
                String::new()
            };
            workers.push(Worker {
                task: None,
                title,
                brief,
                role,
                model,
                state,
                report,
            });
        }
        l.app.questions = questions;
        let mut run = Run {
            mailbox: Default::default(),
            notebook: None,
            paused_runners: Default::default(),
            retired_runners: Default::default(),
            handoffs: Vec::new(),
            id: "example".into(),
            title: None,
            goal: goal.into(),
            started,
            setup: setup.clone(),
            phase: Phase::Ready {
                base: "a".repeat(40),
                reader: Some("/worktrees/swarm/explore".into()),
            },
            workers,
            activity,
            explorer_confirmation: None,
            writer_confirmation: None,
        };
        if scene == Scene::Messages {
            shared_messages(&mut run);
        }
        if finished {
            let chat = &mut l.app.sessions[lead].conversation;
            run.finish_confirmation(Role::Explore, WRITER_BRIEF.into(), chat);
            chat.entries.extend([
                Entry::new(
                    "question".into(),
                    EntryKind::User,
                    "How are the writers checking compatibility?".into(),
                    true,
                ),
                Entry::new(
                    "answer".into(),
                    EntryKind::Assistant,
                    "They’re testing both the legacy setting and the explicit CLI override.".into(),
                    true,
                ),
            ]);
            run.finish_confirmation(Role::Write, "Both callers now use the shared loader. **One decision remains:** when to retire the legacy `profile` key.".into(), chat);
        }
        l.app.sessions[lead].swarm.run = Some(Arc::new(run));
    }
    l.app.select(lead);
    l.sync_editors();
    open(s, lead);
    let ui = &mut live_mut(s).swarm;
    ui.goal.replace_text(goal);
    ui.count.replace_text("50");
    ui.writers.replace_text("18");
    ui.setup = setup;
    ui.advanced = true;
    if scene == Scene::Orchestrator {
        ui.show_orchestrator();
    } else if scene == Scene::Messages {
        ui.tab = super::Tab::Messages;
    }
}

fn shared_messages(run: &mut Run) {
    let at = run.started;
    run.notebook = Some(serde_json::from_value(json!({
        "round":0, "revision":5, "readers":{}, "notes":[
            {"revision":1,"at":at+18000,"from":0,"attempt":1,"kind":"Claim","text":"I’ll trace how the workspace chooses a profile."},
            {"revision":2,"at":at+25000,"from":0,"attempt":1,"kind":{"Ask":[1,1]},"receipt":"Service","text":"Does an explicit --profile flag override the workspace default?"},
            {"revision":3,"at":at+49000,"from":1,"attempt":1,"kind":{"Answer":[0,1]},"reply_to":2,"receipt":"Service","text":"Yes. cli.rs:31 checks the flag before consulting workspace.profile."},
            {"revision":4,"at":at+65000,"from":2,"attempt":1,"kind":"Finding","text":"settings.rs:84 still reads the legacy profile key as a fallback."},
            {"revision":5,"at":at+93000,"from":2,"attempt":1,"kind":{"Open":[1,1]},"work":"Claimed","text":"Which integration test covers the explicit profile flag?"}
        ]
    })).unwrap());
    run.mailbox=serde_json::from_value(json!({"1":{"attempt":1,"items":{"Questions":[5]},"message":"msg_ses_swarm_worker_1_mail1v5","state":"Sending"}})).unwrap();
    for (n, w) in run.workers.iter_mut().enumerate() {
        let mut task = json!({"attempt":1, "acceptance":"Verify the settings caller", "prerequisites":[], "result":"Pending"});
        if w.state.settled() {
            task["result"] = json!({"Accepted": w.report});
        }
        if n == 1 {
            task["result"] = json!({"Accepted":"cli.rs:31 gives --profile precedence over the workspace default."});
        } else if n == 32 {
            task["prerequisites"] = json!([1]);
            task["admissions"] = json!([{"at":at+75000,"attempt":1,"sources":[[1,1]]}]);
        }
        w.task = Some(serde_json::from_value(task).unwrap());
    }
    run.handoffs = serde_json::from_value(json!([{
        "from":0,"to":33,"posted":{"at":at+81000,"attempt":1},"delivery":"Unconfirmed",
        "text":"settings.rs:84 — keep the legacy fallback when moving desktop preferences to the shared loader."
    }])).unwrap();
}
