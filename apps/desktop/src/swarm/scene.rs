use super::{Workspace, live_mut, open};
use caelum_core::application::{
    Provider, Scope, SessionKey,
    presentation::now,
    swarm::{Activity, Model, Phase, Role, Run, Setup, Turn, Worker, WorkerState},
};
use caelum_protocol::{QuestionPrompt, SessionOrigin};
use serde_json::json;
use std::sync::Arc;

pub(crate) fn scene(s: &mut Workspace, board: bool) {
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
    if board {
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
            let state = if n >= 43 {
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
                let turn = if n % 4 == 1 {
                    Turn::Complete
                } else {
                    Turn::Running
                };
                session.conversation.set_working(turn == Turn::Running);
                if n == 0 || n == 8 {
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
                title,
                brief,
                role,
                model,
                state,
                report,
            });
        }
        l.app.questions = questions;
        l.app.sessions[lead].swarm.run = Some(Arc::new(Run {
            paused_runners: Default::default(),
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
        }));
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
}
