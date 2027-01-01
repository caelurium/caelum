use super::*;
use caelum_protocol::ProjectFileContent;

fn content(path: &str, body: &str) -> ProjectFileContent {
    ProjectFileContent {
        path: path.into(),
        content: body.into(),
        size_bytes: body.len() as u64,
        truncated: false,
    }
}

fn put_file(rt: &mut Runtime<Workspace>, path: &str, body: &str) {
    rt.update(|s, _| {
        s.live
            .as_mut()
            .unwrap()
            .app
            .services
            .checkouts
            .entry("/project".into())
            .or_default()
            .files
            .insert(path.into(), content(path, body));
    });
}

fn open_file(rt: &mut Runtime<Workspace>, path: &str) {
    rt.update(|s, _| {
        let live = s.live.as_mut().unwrap();
        live.app.open_file("/project".into(), path.into());
        live.app.services.revision += 1;
        crate::panels::show(s, crate::panels::Screen::Files);
    });
    advance(rt, 0.5);
}

fn project_file(rt: &mut Runtime<Workspace>, path: &str, body: &str) {
    put_file(rt, path, body);
    open_file(rt, path);
}

fn key(path: &str) -> String {
    crate::code_view::source_key("/project", path)
}

fn rendered(path: &str) -> String {
    format!("{}/rendered/markdown", key(path))
}

fn has_key(rt: &Runtime<Workspace>, key: &str) -> bool {
    rt.elements()
        .iter()
        .any(|element| !element.exiting && element.key.as_deref() == Some(key))
}

pub(super) fn click_text(rt: &mut Runtime<Workspace>, text: &str) {
    let element = rt
        .elements()
        .into_iter()
        .find(|element| {
            !element.exiting && element.role == "link" && element.label.as_deref() == Some(text)
        })
        .or_else(|| {
            rt.elements()
                .into_iter()
                .find(|element| !element.exiting && element.text.as_deref() == Some(text))
        })
        .unwrap_or_else(|| panic!("missing text {text}"));
    let [x, y, width, height] = element.rect;
    let (x, y) = (x + width / 2.0, y + height / 2.0);
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    advance(rt, 0.5);
}

#[test]
fn markdown_with_diagrams_renders_by_default_and_keeps_modes_per_file() {
    let mut rt = live_runtime();
    let readme = "# Delivery plan\n\nShip the rendered preview.\n\n```mermaid\nflowchart LR\n  A[Draft] --> B[Ship]\n```\n";
    project_file(&mut rt, "README.md", readme);
    assert_eq!(element(&rt, &rendered("README.md")).role, "document");
    assert!(rt.find("file-view-rendered").is_some());
    assert!(rt.find("file-view-source").is_some());

    click(&mut rt, "file-view-source");
    advance(&mut rt, 0.3);
    assert!(!has_key(&rt, &rendered("README.md")));
    assert!(rt.elements().iter().any(|element| {
        !element.exiting
            && element.path.contains(&key("README.md"))
            && element
                .text
                .as_deref()
                .is_some_and(|text| text.contains("flowchart LR"))
    }));

    project_file(
        &mut rt,
        "NOTES.md",
        "# Notes\n\nThis is a literal example.\n\n```text\nflowchart LR\n  A-->B\n```\n",
    );
    assert!(!has_key(&rt, &rendered("NOTES.md")));
    click(&mut rt, "file-view-rendered");
    advance(&mut rt, 0.3);
    assert!(has_key(&rt, &rendered("NOTES.md")));

    open_file(&mut rt, "README.md");
    assert!(!has_key(&rt, &rendered("README.md")));
    open_file(&mut rt, "NOTES.md");
    assert!(has_key(&rt, &rendered("NOTES.md")));

    project_file(&mut rt, "MAP.md", "```\nflowchart LR\n  A-->B\n```\n");
    assert!(has_key(&rt, &rendered("MAP.md")));
}

#[test]
fn rendered_links_use_the_file_policy_and_render_selections_attach() {
    let (mut rt, done) = crate::tests::diagrams::diagram_runtime();
    let source = (1..=80)
        .map(|line| format!("pub fn line_{line}() {{}}\n"))
        .collect::<String>();
    put_file(&mut rt, "src/lib.rs", &source);
    let body = "# Design\n\n[Jump to input](../src/lib.rs#L40)\n\n```mermaid\nflowchart LR\n  A-->B\n```\n";
    project_file(&mut rt, "docs/design.md", body);
    assert!(has_key(&rt, &rendered("docs/design.md")));

    click_text(&mut rt, "Jump to input");
    let live = rt.state.live.as_ref().unwrap();
    assert_eq!(
        live.app.services.checkouts["/project"]
            .selected_file
            .as_deref(),
        Some("src/lib.rs")
    );
    assert!(live.panels.pending_line.is_none());
    assert!(
        live.app.preferences.files["/project"].line["src/lib.rs"] > 20,
        "line links reveal the target through the source viewer"
    );

    open_file(&mut rt, "docs/design.md");
    // Wait for the worker to replace the source block before selecting the document.
    crate::tests::diagrams::wait_for_diagrams(&mut rt, &done, 1);
    rt.update(|_, tx| tx.select_all_text(rendered("docs/design.md")));
    advance(&mut rt, 0.4);
    assert_eq!(
        element(&rt, "attach-preview").label.as_deref(),
        Some("Add selection")
    );
    click(&mut rt, "attach-preview");
    let live = rt.state.live.as_ref().unwrap();
    let attachment = live.app.sessions[0].attachments.last().unwrap();
    assert_eq!(attachment.path, "docs/design.md");
    assert!(attachment.content.contains("Design"));
    assert!(attachment.start_line.is_none());
}

#[test]
fn find_switches_rendered_markdown_to_source_for_raw_diagram_lines() {
    let mut rt = live_runtime();
    let mut body =
        String::from("# Rendering\n\nIntro.\n\n```mermaid\nflowchart LR\n  A-->B\n```\n\n");
    for line in 1..=50 {
        body.push_str(&format!("Paragraph {line}.\n\n"));
    }
    project_file(&mut rt, "docs/render.md", &body);
    assert!(has_key(&rt, &rendered("docs/render.md")));

    click(&mut rt, "find-in-file");
    advance(&mut rt, 0.3);
    assert!(!has_key(&rt, &rendered("docs/render.md")));
    assert!(has_key(&rt, &key("docs/render.md")));
    fill(&mut rt, "local-file-search", "flowchart");
    advance(&mut rt, 0.5);
    assert!(
        rt.elements().iter().any(|element| {
            !element.exiting
                && element.path.contains(&key("docs/render.md"))
                && element.text.as_deref() == Some("flowchart LR")
                && element.visible[3] > 0.0
        }),
        "find reaches raw diagram lines through the source view"
    );
}

#[test]
fn rendered_mode_keeps_source_selection_separate() {
    let mut rt = live_runtime();
    project_file(
        &mut rt,
        "README.md",
        "# Plan\n\n```mermaid\nflowchart LR\n  A-->B\n```\n",
    );
    click(&mut rt, "file-view-source");
    advance(&mut rt, 0.3);
    let gutter = rt
        .elements()
        .into_iter()
        .find(|element| {
            element.path.contains(&key("README.md")) && element.path.ends_with("/new/n")
        })
        .expect("source gutter");
    let [x, y, width, height] = gutter.rect;
    rt.pointer_down(x + width / 2.0, y + height / 2.0);
    rt.pointer_up(x + width / 2.0, y + height / 2.0);
    advance(&mut rt, 0.3);
    assert_eq!(
        element(&rt, "attach-preview").label.as_deref(),
        Some("Add selection")
    );

    click(&mut rt, "find-in-file");
    fill(&mut rt, "local-file-search", "flowchart");
    advance(&mut rt, 0.5);
    let saved = rt
        .state
        .live
        .as_ref()
        .unwrap()
        .app
        .snapshot()
        .preferences
        .files["/project"]
        .scroll["README.md"];

    click(&mut rt, "file-view-rendered");
    advance(&mut rt, 0.3);
    assert_eq!(
        element(&rt, "attach-preview").label.as_deref(),
        Some("Add to prompt"),
        "a raw source selection is not attached from rendered mode"
    );
    click(&mut rt, "file-view-source");
    advance(&mut rt, 0.4);
    assert_eq!(
        element(&rt, "attach-preview").label.as_deref(),
        Some("Add selection"),
        "the source selection returns with the source view"
    );
    let restored = rt
        .state
        .live
        .as_ref()
        .unwrap()
        .app
        .snapshot()
        .preferences
        .files["/project"]
        .scroll["README.md"];
    assert!(
        (saved[1] - restored[1]).abs() < 1.0,
        "the source reading position returns with the source view: {saved:?}, {restored:?}"
    );

    rt.update(|s, _| {
        let live = s.live.as_mut().unwrap();
        live.app
            .services
            .checkouts
            .get_mut("/project")
            .unwrap()
            .files
            .get_mut("README.md")
            .unwrap()
            .content
            .push_str("\nNew line.\n");
        live.app.services.revision += 1;
    });
    advance(&mut rt, 0.4);
    assert_eq!(
        element(&rt, "attach-preview").label.as_deref(),
        Some("Add to prompt"),
        "refreshing the file invalidates its old selection"
    );
}

#[test]
fn rendered_link_fragments_percent_decoding_and_schemes_follow_file_policy() {
    let mut rt = live_runtime();
    let body = "# Guide\n\n[Same heading](#anchor)\n\n[Other](other%20guide.md#anchor)\n\n[Same line](#L11)\n\n[Unsupported](ftp://example.com/x)\n\n```mermaid\nflowchart LR\n  A-->B\n```\n";
    put_file(&mut rt, "docs/other guide.md", "# Other\n");
    project_file(&mut rt, "docs/guide.md", body);
    assert!(has_key(&rt, &rendered("docs/guide.md")));

    click_text(&mut rt, "Same heading");
    assert_eq!(
        rt.state.live.as_ref().unwrap().app.services.checkouts["/project"]
            .selected_file
            .as_deref(),
        Some("docs/guide.md")
    );
    assert!(
        rt.state
            .live
            .as_ref()
            .unwrap()
            .panels
            .pending_line
            .is_none()
    );

    click_text(&mut rt, "Unsupported");
    assert_eq!(
        rt.state.live.as_ref().unwrap().app.services.checkouts["/project"]
            .selected_file
            .as_deref(),
        Some("docs/guide.md"),
        "unsupported schemes are not opened as files"
    );

    click_text(&mut rt, "Other");
    assert_eq!(
        rt.state.live.as_ref().unwrap().app.services.checkouts["/project"]
            .selected_file
            .as_deref(),
        Some("docs/other guide.md")
    );

    open_file(&mut rt, "docs/guide.md");
    assert!(has_key(&rt, &rendered("docs/guide.md")));
    click_text(&mut rt, "Same line");
    assert_eq!(
        rt.state.live.as_ref().unwrap().app.services.checkouts["/project"]
            .selected_file
            .as_deref(),
        Some("docs/guide.md")
    );
    assert!(!has_key(&rt, &rendered("docs/guide.md")));
    assert!(has_key(&rt, &key("docs/guide.md")));
}

#[test]
fn find_is_source_only_and_closes_when_rendered() {
    let mut rt = live_runtime();
    project_file(&mut rt, "NOTES.md", "# Notes\n\nPlain.\n");
    click(&mut rt, "find-in-file");
    assert!(rt.find("local-file-search").is_some());

    project_file(
        &mut rt,
        "README.md",
        "# Readme\n\n```mermaid\nflowchart LR\n  A-->B\n```\n",
    );
    assert!(!has_key(&rt, &rendered("README.md")));
    assert!(has_key(&rt, &key("README.md")));
    assert!(rt.find("local-file-search").is_some());

    click(&mut rt, "file-view-rendered");
    advance(&mut rt, 0.3);
    assert!(has_key(&rt, &rendered("README.md")));
    assert!(rt.find("local-file-search").is_none());
}

#[test]
fn saved_source_scroll_survives_auto_rendered_markdown() {
    let mut rt = live_runtime();
    rt.update(|s, _| {
        s.live
            .as_mut()
            .unwrap()
            .app
            .preferences
            .files
            .entry("/project".into())
            .or_default()
            .scroll
            .insert("README.md".into(), [0.0, 400.0]);
    });
    let mut body = String::from("# Scroll\n\n```mermaid\nflowchart LR\n  A-->B\n```\n\n");
    for line in 1..=120 {
        body.push_str(&format!("Paragraph {line}.\n\n"));
    }
    project_file(&mut rt, "README.md", &body);
    assert!(has_key(&rt, &rendered("README.md")));

    click(&mut rt, "file-view-source");
    advance(&mut rt, 0.4);
    let scroll = rt
        .state
        .live
        .as_ref()
        .unwrap()
        .app
        .snapshot()
        .preferences
        .files["/project"]
        .scroll["README.md"];
    assert!(
        scroll[1] > 300.0,
        "the saved source offset is kept for the source view: {scroll:?}"
    );
}

#[test]
fn external_markdown_artifacts_render_and_line_links_switch_to_source() {
    let mut rt = live_runtime();
    let path = std::env::temp_dir().join(format!(
        "caelum-rendered-artifact-{}.md",
        std::process::id()
    ));
    let artifact = path.to_string_lossy().into_owned();
    let mut body = String::from("# Artifact\n\n```mermaid\nflowchart LR\n  A-->B\n```\n\n");
    for line in 1..=40 {
        body.push_str(&format!("Line {line}.\n\n"));
    }
    put_file(&mut rt, &artifact, &body);
    rt.update(|s, tx| {
        crate::panels::open_link(s, 0, &format!("file://{artifact}"), tx);
    });
    advance(&mut rt, 0.5);
    assert_eq!(
        rt.state.live.as_ref().unwrap().app.services.checkouts["/project"]
            .selected_file
            .as_deref(),
        Some(artifact.as_str())
    );
    assert!(has_key(&rt, &rendered(&artifact)));

    rt.update(|s, tx| {
        crate::panels::open_link(s, 0, &format!("file://{artifact}#L40"), tx);
    });
    advance(&mut rt, 0.6);
    assert!(!has_key(&rt, &rendered(&artifact)));
    assert!(has_key(&rt, &key(&artifact)));
    assert!(rt.state.live.as_ref().unwrap().app.preferences.files["/project"].line[&artifact] > 10);
}
