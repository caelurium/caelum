use rune::{Env, Key, KeyEvent, Mods, Runtime, runtime::ElementInfo};

use super::{Workspace, spec};

mod appearance;
mod approval_rules;
mod archive_notice;
mod attention;
mod auto_resume;
mod automations;
mod checkpoints;
mod composer;
mod context;
mod context_breakdown;
mod conversation_controls;
mod conversations;
mod copy_feedback;
mod diagrams;
mod files;
mod handoff;
mod home;
mod layout;
mod lifecycle;
mod message_actions;
mod models;
mod navigation;
mod new_thread;
mod overlap;
mod paste_hydration;
mod provider_errors;
mod providers;
mod questions;
mod redraw;
mod remote;
mod review;
mod runner_split;
mod session_feed;
mod sessions;
mod settings;
mod smoke;
mod starters;
mod subagents;
mod tabs;
mod task_rail;
mod terminal;
mod tools;
mod transcript;
mod turn_browser;
mod turn_latency;
mod turn_summary;
mod typography;
mod updates;
mod worktrees;

fn runtime(size: (f32, f32)) -> Runtime<Workspace> {
    mount((spec().init)(), size, 1.0, 0.5)
}

fn mount(state: Workspace, size: (f32, f32), scale: f32, seconds: f64) -> Runtime<Workspace> {
    let app = spec();
    let mut rt = Runtime::new(state, app.view, size, Env::new(true, scale));
    rt.poll = app.poll;
    rt.on_key = app.on_key;
    rt.set_font_families(app.families.0, app.families.1);
    advance(&mut rt, seconds);
    rt
}

pub(crate) fn advance(rt: &mut Runtime<Workspace>, seconds: f64) {
    // Commit input at the next frame, then sample settling motion at 20 Hz.
    // Rune services intermediate poll deadlines inside each headless step.
    let mut ticks = (seconds * 60.0).ceil() as usize;
    let mut step = 1;
    while ticks > 0 {
        rt.frame(step as f64 / 60.0);
        ticks -= step;
        step = ticks.min(3);
        if let Some(focused) = crate::live::presented_focus(rt) {
            rt.update(|s, _| s.live.as_mut().unwrap().focus_key = focused);
        }
    }
}

pub(crate) fn element(rt: &Runtime<Workspace>, key: &str) -> ElementInfo {
    rt.elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some(key) && !e.exiting)
        .unwrap_or_else(|| panic!("missing {key}"))
}

fn assert_no_key_prefix(rt: &Runtime<Workspace>, prefix: &str) {
    for e in rt.elements() {
        assert!(
            e.key.as_deref().is_none_or(|key| !key.starts_with(prefix)),
            "{e:?}"
        );
    }
}

fn status_dot(rt: &Runtime<Workspace>, key: &str) -> Option<rune::Color> {
    let owner = element(rt, key);
    rt.elements()
        .into_iter()
        .find(|e| !e.exiting && e.path.starts_with(&owner.path) && e.visible[2..] == [6., 6.])
        .map(|e| e.fill)
}

pub(crate) fn click(rt: &mut Runtime<Workspace>, key: &str) {
    let (x, y) = rt.find(key).unwrap_or_else(|| panic!("missing {key}"));
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    advance(rt, 0.1);
}

pub(crate) fn reveal(rt: &mut Runtime<Workspace>, key: &str) {
    rt.update(|_, tx| tx.scroll_into_view(key));
    advance(rt, 0.2);
    let row = element(rt, key);
    assert!(row.visible[3] >= row.rect[3] - 1.0, "{row:?}");
}

pub(crate) fn key(rt: &mut Runtime<Workspace>, key: Key, mods: Mods) {
    rt.key(KeyEvent { key, mods });
    rt.frame(1.0 / 60.0);
}

fn cmd_key(rt: &mut Runtime<Workspace>, ch: char) {
    key(
        rt,
        Key::Command(ch),
        Mods {
            cmd: true,
            ..Default::default()
        },
    );
}

fn overview_shortcut(rt: &mut Runtime<Workspace>) {
    cmd_key(rt, 'j');
    advance(rt, 0.4);
}

pub(crate) fn fill(rt: &mut Runtime<Workspace>, field: &str, value: &str) {
    click(rt, field);
    cmd_key(rt, 'a');
    rt.paste(value);
    advance(rt, 0.1);
}

fn assert_escape_restores_session_zero(rt: &mut Runtime<Workspace>) {
    fill(rt, "session-search", "no result");
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.text.as_deref() == Some("No matching sessions"))
    );
    key(rt, Key::Escape, Mods::default());
    advance(rt, 0.2);
    assert!(rt.find("live-session-0").is_some());
}

fn search_settings(rt: &mut Runtime<Workspace>, query: &str) {
    cmd_key(rt, 'f');
    advance(rt, 0.2);
    assert!(element(rt, "settings-search").focused);
    rt.paste(query);
    advance(rt, 0.2);
}

fn show_launcher(rt: &mut Runtime<Workspace>) {
    rt.update(|s, _| crate::panels::open_launcher(s));
    advance(rt, 0.25);
}

fn launch_key(path: &str) -> String {
    crate::code_view::source_key(path, "launch")
}

fn secondary(rt: &mut Runtime<Workspace>, target: &str) {
    let (x, y) = rt
        .find(target)
        .unwrap_or_else(|| panic!("missing {target}"));
    rt.pointer_move(x, y);
    rt.secondary_down(x, y);
    rt.secondary_up(x, y);
    advance(rt, 0.2);
    assert!(rt.popup_menu().is_none(), "context menus are app-owned");
    assert!(rt.find("context-menu").is_some());
}

fn context_item(rt: &Runtime<Workspace>, label: &str) -> ElementInfo {
    menu_item(rt, "context-menu", label)
}

fn menu_item(rt: &Runtime<Workspace>, menu: &str, label: &str) -> ElementInfo {
    rt.elements()
        .into_iter()
        .find(|e| {
            !e.exiting
                && matches!(e.role, "menuitem" | "menuitemcheckbox")
                && e.path.contains(menu)
                && e.label.as_deref() == Some(label)
        })
        .unwrap_or_else(|| panic!("missing {label} in {menu}"))
}

fn choose_workspace_action(rt: &mut Runtime<Workspace>, label: &str) {
    click(rt, "workspace-trigger");
    let key = menu_item(rt, "workspace-menu", label).key.unwrap();
    click(rt, &key);
}

fn choose_context(rt: &mut Runtime<Workspace>, label: &str) {
    let key = context_item(rt, label).key.unwrap();
    click(rt, &key);
    advance(rt, 0.3);
    assert!(!crate::context::is_open(&rt.state));
}

pub(crate) fn design_runtime(scene: &str, size: (f32, f32)) -> Runtime<Workspace> {
    let app = spec();
    let mut state = crate::evaluation::design();
    if !crate::home::scene(&mut state, scene) {
        crate::evaluation::scene(&mut state, scene);
    }
    // Match the desktop's font metrics even when the host has no Inter or OpenMono.
    let text = rune::text::TextSystem::new(app.fonts, app.families);
    let mut rt = Runtime::with_text(state, app.view, size, Env::new(true, 1.0), text);
    rt.poll = app.poll;
    rt.on_key = app.on_key;
    advance(&mut rt, 0.4);
    rt
}

fn live_runtime() -> Runtime<Workspace> {
    live_runtime_size((1280.0, 1000.0))
}

fn live_runtime_size(size: (f32, f32)) -> Runtime<Workspace> {
    use caelum_core::application::{Provider, Scope};
    let mut state = Workspace::live(None);
    let live = state.live.as_mut().unwrap();
    live.app.projects.push(caelum_protocol::ProjectInfo {
        name: "Project".into(),
        path: "/project".into(),
    });
    for provider in Provider::ALL {
        live.app.new_session(Scope {
            project: "/project".into(),
            provider,
        });
    }
    live.app.select(0);
    live.poll(&mut rune::Tx::default());
    mount(state, size, 1.0, 0.5)
}

fn install_worktrees(
    live: &mut crate::live::Live,
    project: &str,
    branches: &[&str],
    suggestion: Option<&str>,
    rows: serde_json::Value,
) {
    let listing = serde_json::from_value(serde_json::json!({
        "project": {"name": "Project", "path": project},
        "storageDirectory": "/worktrees",
        "branches": branches,
        "defaultBase": "main",
        "suggestedBranch": suggestion,
        "worktrees": rows
    }))
    .unwrap();
    live.app
        .services
        .checkouts
        .entry(project.to_owned())
        .or_default()
        .worktrees = Some(listing);
}

fn create_worktree_request(live: &mut crate::live::Live, expected: &str) -> u64 {
    use caelum_core::application::{Command, Task};
    live.app
        .commands()
        .into_iter()
        .find_map(|(id, command)| match command {
            Command::Task(Task::CreateWorktree { base, branch, .. })
                if base == "main" && branch == expected =>
            {
                Some(id)
            }
            _ => None,
        })
        .unwrap_or_else(|| panic!("missing CreateWorktree for {expected} from main"))
}

fn acknowledge_send(app: &mut caelum_core::application::Workspace) {
    use caelum_core::application::{Command, Event, Reply};
    let (request, _) = app
        .commands()
        .into_iter()
        .find(|(_, command)| matches!(command, Command::Send(..)))
        .expect("missing Send");
    app.apply(Event::Completed(request, Ok(Reply::Done)));
}

fn assert_background_refresh(rt: &mut Runtime<Workspace>) {
    use caelum_core::application::Command;
    let app = &mut crate::live::live_mut(&mut rt.state).app;
    let commands = app.commands();
    assert!(
        commands
            .iter()
            .any(|(_, c)| matches!(c, Command::Resume(key) if key.id == "background"))
    );
    assert!(
        !commands
            .iter()
            .any(|(_, c)| matches!(c, Command::RegenerateTitle(_)))
    );
    assert_eq!(app.selected, Some(0));
}

fn close_session(rt: &mut Runtime<Workspace>, index: usize) {
    advance(rt, 0.05);
    let owner = element(rt, &format!("live-session-{index}")).path;
    let close = rt
        .elements()
        .into_iter()
        .find(|e| !e.exiting && e.key.as_deref() == Some("close") && e.path.starts_with(&owner))
        .unwrap();
    let [x, y, width, height] = close.rect;
    let (x, y) = (x + width / 2.0, y + height / 2.0);
    rt.pointer_move(x, y);
    rt.frame(1.0 / 60.0);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    advance(rt, 0.3);
}
