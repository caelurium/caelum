use super::{markdown::click_text, *};
use crate::{
    code_view::source_key,
    live::{live, live_mut},
    panels::{self, Screen},
};
use caelum_core::application::{Command, Event, Provider, Reply, Task, TaskReply};
use caelum_protocol::ProjectFileContent;

fn chat(s: &mut Workspace, markdown: &str) {
    let l = live_mut(s);
    let index = l.app.new_general_session(Provider::OpenCode);
    l.app.sessions[index].conversation.history(
        Provider::OpenCode,
        &[serde_json::json!({
            "id": "reply", "type": "assistant", "finish": "stop",
            "content": [{"type": "text", "text": markdown}]
        })],
        false,
    );
    l.sync_editors();
}

fn general(markdown: &str, size: (f32, f32)) -> Runtime<Workspace> {
    let mut s = Workspace::live(None);
    chat(&mut s, markdown);
    assert!(live(&s).app.projects.is_empty());
    mount(s, size, 1., 0.5)
}

fn empty(rt: &Runtime<Workspace>) -> bool {
    rt.elements()
        .iter()
        .any(|e| !e.exiting && e.text.as_deref() == Some("No project open") && e.visible[3] > 0.)
}

fn request(rt: &mut Runtime<Workspace>, path: &str) -> (u64, String) {
    assert!(rt.state.inspector.is_open());
    assert!(!empty(rt));
    for key in [
        "file-search",
        "file-list",
        "file-tree-divider",
        "refresh-files",
    ] {
        assert!(rt.find(key).is_none(), "unexpected project control: {key}");
    }
    let l = live_mut(&mut rt.state);
    assert_eq!(l.panels.inspector, Screen::Files);
    assert_eq!(panels::inspector_project(l), None);
    let owner = l.app.sessions[l.app.selected.unwrap()]
        .scope
        .project
        .clone();
    let commands = l.app.commands();
    assert!(!commands.iter().any(|(_, cmd)| matches!(cmd,
        Command::Task(Task::Directory { project, .. } | Task::Search { project, .. }) if project == &owner
    )));
    let (id, _) = commands
        .iter()
        .find(|(_, cmd)| {
            matches!(cmd,
                Command::Task(Task::File { project, path: p }) if project == &owner && p == path
            )
        })
        .unwrap_or_else(|| panic!("missing read for {path}"));
    (*id, source_key(&owner, path))
}

fn complete(rt: &mut Runtime<Workspace>, id: u64, path: &str, content: &str) {
    rt.update(|s, _| {
        live_mut(s).app.apply(Event::Completed(
            id,
            Ok(Reply::Task(TaskReply::File(ProjectFileContent {
                path: path.into(),
                content: content.into(),
                size_bytes: content.len() as u64,
                truncated: false,
            }))),
        ));
    });
    advance(rt, 0.5);
}

fn visible_line(rt: &Runtime<Workspace>, key: &str, line: &str) -> bool {
    rt.elements().iter().any(|e| {
        !e.exiting && e.path.contains(key) && e.text.as_deref() == Some(line) && e.visible[3] > 0.
    })
}

#[test]
fn transcript_markdown_opens_rendered_and_follows_a_relative_line_link_without_a_tree() {
    let mut rt = general(
        "[Read the plan](file:///tmp/docs/ship%20plan.md)",
        (800., 620.),
    );
    let path = "/tmp/docs/ship plan.md";
    click_text(&mut rt, "Read the plan");
    let (id, key) = request(&mut rt, path);
    complete(
        &mut rt,
        id,
        path,
        "# Release plan\n\n[Open source](../src/main.rs#L80-L85)\n",
    );
    let rendered = format!("{key}/rendered/markdown");
    assert_eq!(element(&rt, &rendered).role, "document");
    assert!(visible_line(&rt, &key, "Release plan"));
    assert!(!empty(&rt));
    click_text(&mut rt, "Open source");
    let source = "/tmp/src/main.rs";
    let (id, source_key) = request(&mut rt, source);
    let code = (1..=150)
        .map(|i| format!("fn line_{i}() {{}}\n"))
        .collect::<String>();
    complete(&mut rt, id, source, &code);
    assert!(visible_line(&rt, &source_key, "fn line_80() {}"));
    assert!(!visible_line(&rt, &source_key, "fn line_1() {}"));
    assert!(live(&rt.state).panels.pending_line.is_none());
    assert!(rt.find(&format!("close-file-tab-{key}")).is_none());
    click(&mut rt, "find-in-file");
    fill(&mut rt, "local-file-search", "line_130");
    advance(&mut rt, 0.4);
    assert!(visible_line(&rt, &source_key, "fn line_130() {}"));
    click(&mut rt, &format!("close-file-tab-{source_key}"));
    advance(&mut rt, 0.3);
    assert!(empty(&rt));
    assert!(rt.find("local-file-search").is_none());
    assert!(rt.find("file-browser").is_none());
    assert!(rt.find(&source_key).is_none());
}

#[test]
fn markdown_line_links_reveal_source_and_can_return_to_rendered_mode() {
    let path = "/tmp/guide.md";
    let mut rt = general("[Jump](file:///tmp/guide.md:65)", (1280., 900.));
    click_text(&mut rt, "Jump");
    let (id, key) = request(&mut rt, path);
    let mut body = String::from("[More](#L110)\n\n");
    for i in 3..=160 {
        body.push_str(&format!("Paragraph {i}\n"));
    }
    complete(&mut rt, id, path, &body);
    assert!(visible_line(&rt, &key, "Paragraph 65"));
    assert!(!empty(&rt));
    click(&mut rt, "file-view-rendered");
    advance(&mut rt, 0.3);
    click_text(&mut rt, "More");
    assert!(visible_line(&rt, &key, "Paragraph 110"));
    assert!(rt.find(&format!("{key}/rendered/markdown")).is_none());
    assert!(live(&rt.state).panels.pending_line.is_none());
    let app = &live(&rt.state).app;
    let files = &app.snapshot().preferences.files[&app.sessions[0].scope.project];
    assert!(files.selected.is_none() && files.tabs.is_empty() && files.scroll.is_empty());
}

#[test]
fn hiding_the_inspector_keeps_the_preview_reachable_until_the_file_is_closed() {
    let mut rt = design_runtime("files-chat", (800., 620.));
    let key = source_key("/scratch/workshop", "/tmp/workshop.md");
    assert!(visible_line(&rt, &key, "Friday workshop"));
    click(&mut rt, "close-inspector");
    advance(&mut rt, 0.4);
    assert!(!rt.state.inspector.is_open());
    click(&mut rt, "files-toggle");
    advance(&mut rt, 0.4);
    assert!(visible_line(&rt, &key, "Friday workshop"));
    click(&mut rt, &format!("close-file-tab-{key}"));
    advance(&mut rt, 0.3);
    assert!(empty(&rt));
    click(&mut rt, "close-inspector");
    advance(&mut rt, 0.4);
    assert!(rt.find("files-toggle").is_none());
}

#[test]
fn changing_chats_drops_a_pending_preview_and_a_late_read_cannot_reopen_it() {
    let mut rt = general("[Open](file:///tmp/result.rs#L42)", (1280., 900.));
    click_text(&mut rt, "Open");
    let path = "/tmp/result.rs";
    let (id, key) = request(&mut rt, path);
    let close = format!("close-file-tab-{key}");
    assert!(rt.find(&close).is_some());
    click(&mut rt, "thread-tabs-new");
    advance(&mut rt, 0.3);
    assert_ne!(live(&rt.state).app.selected, Some(0));
    assert!(empty(&rt));
    assert!(live(&rt.state).panels.pending_line.is_none());
    complete(&mut rt, id, path, "fn late() {}\n");
    assert!(empty(&rt));
    assert!(rt.find(&close).is_none());
    click(&mut rt, "t-local-0");
    advance(&mut rt, 0.3);
    assert!(empty(&rt));
    assert!(rt.find(&key).is_none());
}

#[test]
fn switching_back_to_a_project_restores_its_tree_and_its_own_preview() {
    let mut rt = design_runtime("files-tree", (1280., 900.));
    let project = "/projects/caelum";
    let primary = live(&rt.state).app.selected.unwrap();
    rt.update(|s, _| {
        chat(s, "[Notes](file:///projects/caelum/notes.md)");
    });
    advance(&mut rt, 0.4);
    assert!(empty(&rt));
    click_text(&mut rt, "Notes");
    let path = "/projects/caelum/notes.md";
    let (id, key) = request(&mut rt, path);
    complete(&mut rt, id, path, "# Chat notes\n");
    assert!(visible_line(&rt, &key, "Chat notes"));
    click(&mut rt, "find-in-file");
    rt.update(|s, _| crate::live::select_session(s, primary));
    advance(&mut rt, 0.4);
    assert!(element(&rt, "file-tree-src/main.rs").item_selected);
    assert!(rt.find(&source_key(project, "src/main.rs")).is_some());
    assert!(rt.find("local-file-search").is_none());
    assert!(rt.find(&format!("close-file-tab-{key}")).is_none());
    assert_eq!(
        live(&rt.state).app.services.checkouts[project].tabs,
        ["src/main.rs"]
    );
}
