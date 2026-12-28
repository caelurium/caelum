use super::{checkout, conversation};
use crate::{Workspace, live::live_mut, panels::Screen, settings::Page};
use caelum_core::remote::*;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub(crate) fn scene(s: &mut Workspace, name: &str) {
    if name == "native-auth" {
        super::native::scene(s, false);
        let l = live_mut(s);
        let index = l.app.selected.unwrap();
        l.app.sessions[index].error = Some("workspace routing discovery unauthorized (401)".into());
        return;
    }
    if matches!(name, "native-connected" | "native-offline") {
        super::native::scene(s, name == "native-offline");
        return;
    }
    if name.starts_with("ssh-") {
        super::personal::scene(s, name);
        return;
    }
    let l = live_mut(s);
    let source = Source {
        project: l.app.projects[0].path.clone(),
        account: "example-account".into(),
        repository: "example/project".into(),
        base: if name == "remote-handoff" {
            l.app
                .session_branch(&l.app.sessions[0])
                .expect("fixture session branch")
        } else {
            "main"
        }
        .into(),
        publish: match name {
            "remote-create" => Some(BranchPublication::Named("feat/health".into())),
            "remote-handoff" => Some(BranchPublication::OnMain),
            _ => None,
        },
        published_tip: Some("a".repeat(40)),
        environment: (!matches!(name, "remote-create" | "remote-handoff"))
            .then(|| "project".into()),
    };
    let machine = Machine {
        key: MachineId {
            host: Host::Boat,
            account: source.account.clone(),
            id: "vm-example".into(),
        },
        name: "dev-01".into(),
        state: "idle".into(),
        auto_stop_unix: Some(
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_secs() as i64
                + 42 * 60,
        ),
    };
    l.app.remote.inventory = Some(Inventory {
        account_label: Some("alex".into()),
        account: source.account.clone(),
        machines: vec![machine.clone()],
    });
    if name == "remote-handoff" {
        use caelum_core::application::{Command, Event, HandoffSource, Reply};
        l.app.sessions[0].remote_id = Some("source-session".into());
        super::Setup::Handoff.open(l);
        l.app.begin_vm_handoff(HandoffSource::Composer(0));
        let (request, _) = l
            .app
            .commands()
            .into_iter()
            .find(|(_, c)| matches!(c, Command::HandoffChat(_)))
            .expect("fixture session");
        l.apply(Event::Completed(
            request,
            Ok(Reply::HandoffChat(Chat {
                messages: vec![
                    Message::User("Check the rollout plan.".into()),
                    Message::Assistant("The rollout is ready to review.".into()),
                ],
                clipped: false,
            })),
        ));
        l.app.remote.picker = Some(Picker::Ready(source));
        return;
    }
    if name == "remote-settings" {
        l.panels.settings_page = Page::Remote;
        crate::panels::show(s, Screen::Settings);
        return;
    }
    if matches!(name, "remote-picker" | "remote-create") {
        l.app.remote.picker = Some(Picker::Ready(source));
        (if name == "remote-create" {
            super::Setup::Create
        } else {
            super::Setup::Pick
        })
        .open(l);
        return;
    }
    let id = "checkout-example".to_owned();
    l.app.leave_conversation();
    l.app.active_project = None;
    l.app.remote.saved.selected = Some(id.clone());
    let turn = if name == "remote-working" {
        Turn::Following(Run {
            provider: VmProvider::OpenCode,
            conversation: "thread-example".into(),
            prompt: "prompt-example".into(),
            id: "run-example".into(),
        })
    } else {
        Turn::Idle
    };
    let thread = serde_json::from_value(serde_json::json!({
        "conversation": "thread-example",
        "provider": VmProvider::OpenCode,
        "turn": turn,
        "last_activity": l.feed.displayed_at() - 120_000,
        "lines": [
            Line::new(Speaker::You, "Add a health check and show me the changes."),
            Line::new(Speaker::OpenCode, "I added a health check to `src/server.rs`."),
        ],
        "draft": "",
    }))
    .expect("valid preview thread");
    let mut c = Checkout {
        opencode_runner: false,
        defaults: None,
        source,
        lifetime: Lifetime::Hour,
        root: Some("/home/user/project".into()),
        phase: Phase::Ready {
            machine: machine.clone(),
            branch: "feat/remote-checkout".into(),
        },
        pinned_stats: true,
        other_threads: vec![],
        thread,
    };
    match name {
        "remote-runner" | "remote-login" | "remote-login-error" => {
            c.opencode_runner = true;
            c.thread = Thread::default();
            c.thread.provider = VmProvider::OpenCode;
        }
        "remote-trace" => trace::setup(&mut c),
        "remote-work" => {
            trace::setup(&mut c);
            c.thread.lines.insert(
                2,
                Line {
                    key: Some("route".into()),
                    tool_detail: Some("src/routes.rs".into()),
                    ..Line::new(Speaker::Tool(ToolState::Complete), "Read")
                },
            );
            c.thread
                .lines
                .push(Line::new(Speaker::Codex, "The health check test passed."));
        }
        "remote-model-draft" => {
            use caelum_protocol::{ProviderChoice, ProviderModelChoice};
            c.thread = Thread::default();
            c.thread.provider = VmProvider::Pi;
            c.thread.draft = "Review the changes on this branch.".into();
            let models = [
                ("example/fast", "Example Fast"),
                ("example/code", "Example Code"),
                ("example/reasoning", "Example Reasoning"),
            ]
            .map(|(id, name)| ProviderModelChoice {
                id: id.into(),
                name: name.into(),
                ..Default::default()
            });
            let reasoner = ProviderModelChoice {
                id: "example/reasoner".into(),
                name: "Example Reasoner".into(),
                provider: None,
                context_window: None,
                efforts: ["low", "medium", "high", "xhigh"]
                    .map(|id| ProviderChoice {
                        id: id.into(),
                        name: id.into(),
                    })
                    .into(),
                default_effort: Some("medium".into()),
                ..Default::default()
            };
            l.app.remote.models = ModelCatalogue::Ready(
                [
                    (VmProvider::Pi, models.into()),
                    (VmProvider::Codex, [reasoner].into()),
                ]
                .into(),
            );
        }
        "remote-working" => {
            l.app.remote.feeds.insert(
                id.clone(),
                Job::Wait(Instant::now() + Duration::from_secs(60)),
            );
            c.thread.lines.extend([
                Line {
                    tool_detail: Some("src/server.rs".into()),
                    ..Line::new(Speaker::Tool(ToolState::Complete), "Edit")
                },
                Line {
                    tool_detail: Some("cargo".into()),
                    ..Line::new(Speaker::Tool(ToolState::Running), "Bash")
                },
            ]);
        }
        "remote-creating" | "remote-setup-failed" => {
            c.phase = Phase::Create(Plan {
                token: id.clone(),
                branch: "feat/health".into(),
                size: Size::Small,
                lifetime: Lifetime::Hour,
            });
            c.thread = Thread::default();
            let job = if name == "remote-creating" {
                c.thread = Thread::with_continuation(
                    VmProvider::Codex,
                    Continuation {
                        id: "health-check-thread".into(),
                        title: "Add a health check".into(),
                        chat: Chat {
                            messages: vec![
                                Message::User("Where should the health check go?".into()),
                                Message::Assistant(
                                    "Add a `/health` route in `src/server.rs`.".into(),
                                ),
                            ],
                            clipped: false,
                        },
                        base: None,
                    },
                    "Implement it on this branch.".into(),
                );
                Job::Busy(1)
            } else {
                Job::Failed("Create checkout environment: Boat returned HTTP 403. Automatic setup needs environment.write.".into())
            };
            l.app.remote.jobs.insert(id.clone(), job);
        }
        "remote-stopped" => {
            let mut stopped = machine.clone();
            stopped.state = "archived".into();
            c.phase = Phase::Prepare {
                machine: stopped,
                new_branch: None,
            };
        }
        _ => {}
    }
    l.app.remote.saved.checkouts.insert(id.clone(), c);
    if !matches!(
        name,
        "remote-creating" | "remote-setup-failed" | "remote-stopped"
    ) {
        l.app.remote.monitor = Monitor::Showing {
            owner: id.clone(),
            sample: Sample {
                machine,
                vcpu: Some(4),
                memory_gb: Some(8),
                activity: Activity::Live(Some(Process {
                    name: "cargo".into(),
                    cpu_percent: 82.,
                    memory_mb: Some(610.),
                })),
            },
            next: Instant::now() + Duration::from_secs(60),
        };
    }
    l.remote.restored = true;
    conversation::sync_editor(l);
    checkout::enter(s);
    s.restore_docks();
    let l = live_mut(s);
    if matches!(name, "remote-login" | "remote-login-error") {
        super::login::fixture(l, &id, name == "remote-login-error");
    }
    if name == "remote-trace" {
        trace::open(l, &id);
    }
    if name == "remote-machine" {
        super::inspection::inspect_remote(l, &id);
    }
    if name == "remote-changes" {
        l.app.remote.changes.insert(id,Changes::Ready(Review{revision:Revision{branch:"feat/remote-checkout".into(),head:"a".repeat(40),index:"b".repeat(40),tree:"c".repeat(40)},
            status:"## feat/remote-checkout\n M src/server.rs".into(),patch:"diff --git a/src/server.rs b/src/server.rs\n--- a/src/server.rs\n+++ b/src/server.rs\n@@ -1,3 +1,4 @@\n fn routes() {\n+    add_health_check();\n     start_server();\n }\n".into()}));
        super::changes::sync(l);
        l.panels.inspector = Screen::Changes;
        s.inspector.set_open(true);
    }
}
mod trace;
