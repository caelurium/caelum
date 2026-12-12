//! Offline Files and Changes inspector scenes.
use super::finish_fixture_reads;
use crate::{Workspace, panels};
use serde_json::json;

pub(super) fn scene(state: &mut Workspace, name: &str) -> bool {
    let Some(l) = state.live.as_mut().filter(|l| l.fixture) else {
        return false;
    };
    let project = "/projects/caelum";
    if name == "changes-statuses" {
        let checkout = l.app.services.checkouts.get_mut(project).unwrap();
        checkout.git = Some(serde_json::from_value(json!({
            "projectPath":project,"repositoryRoot":project,"branch":"main",
            "changes":[
                {"path":"crates/caelum-core/src/application/presentation/a_deeply_nested_module_that_needs_truncation.rs","indexStatus":"A","worktreeStatus":" "},
                {"path":"apps/desktop/src/panels/changes.rs","indexStatus":" ","worktreeStatus":"M"},
                {"path":"apps/desktop/src/panels/legacy_changes_surface.rs","indexStatus":"D","worktreeStatus":" "},
                {"path":"docs/design/notes/fresh-untracked-review-notes-with-a-long-name.md","indexStatus":"?","worktreeStatus":"?"}
            ]
        })).unwrap());
        checkout.diffs.clear();
        l.panels.clear_change_selection();
        l.app.services.revision += 1;
        state.inspector.set_open(true);
        finish_fixture_reads(state.live.as_mut().unwrap());
        return true;
    }
    if matches!(name, "files-tree" | "files-search") {
        let checkout = l.app.services.checkouts.get_mut(project).unwrap();
        for (path, names) in [
            (
                "",
                &[
                    "assets/",
                    "src/",
                    "tests/",
                    "Cargo.lock",
                    "Cargo.toml",
                    "README.md",
                ][..],
            ),
            ("src", &["application/", "main.rs", "theme.rs"][..]),
            ("src/application", &["session.rs", "workspace.rs"][..]),
            ("tests", &["restore.rs"][..]),
        ] {
            let entries = names
                .iter()
                .map(|entry| {
                    let name = entry.trim_end_matches('/');
                    let path = if path.is_empty() {
                        name.into()
                    } else {
                        format!("{path}/{name}")
                    };
                    let kind = if entry.ends_with('/') {
                        "directory"
                    } else {
                        "file"
                    };
                    json!({"name":name,"path":path,"kind":kind})
                })
                .collect::<Vec<_>>();
            checkout.directories.insert(
                path.into(),
                serde_json::from_value(json!({
                    "path":path,"entries":entries,"total":entries.len(),"nextOffset":null
                }))
                .unwrap(),
            );
        }
        checkout.git = Some(
            serde_json::from_value(json!({
                "projectPath":project,"repositoryRoot":project,"branch":"main",
                "changes":[
                    {"path":"src/application/workspace.rs","indexStatus":" ","worktreeStatus":"M"},
                    {"path":"tests/restore.rs","indexStatus":"A","worktreeStatus":" "}
                ]
            }))
            .unwrap(),
        );
        let selected = "src/main.rs";
        let content = "mod application;\nmod theme;\n\nuse application::Workspace;\n\nfn main() {\n    let app = Workspace::restore();\n    app.run();\n}\n";
        checkout.files.insert(
            selected.into(),
            caelum_protocol::ProjectFileContent {
                path: selected.into(),
                content: content.into(),
                size_bytes: content.len() as u64,
                truncated: false,
            },
        );
        checkout.tabs = vec![selected.into()];
        checkout.selected_file = Some(selected.into());
        l.app
            .preferences
            .files
            .entry(project.into())
            .or_default()
            .expanded
            .extend(["src".into(), "src/application".into()]);
        l.app.services.revision += 1;
        crate::panels::show(state, panels::Screen::Files);
        let l = state.live.as_mut().unwrap();
        finish_fixture_reads(l);
        if name == "files-search" {
            let results = serde_json::from_value(json!({
                "matches":[
                    {"path":"src/main.rs","line":4,"preview":"use application::Workspace;"},
                    {"path":"src/main.rs","line":7,"preview":"    let app = Workspace::restore();"},
                    {"path":"src/application/workspace.rs","line":12,"preview":"pub struct Workspace {"},
                    {"path":"src/application/workspace.rs","line":28,"preview":"impl Workspace {"},
                    {"path":"tests/restore.rs","line":18,"preview":"    let app = Workspace::open(checkout);"}
                ],"truncated":false,"skipped":0
            })).unwrap();
            panels::file_search_scene(l, "Workspace", results);
        }
        return true;
    }
    if !matches!(
        name,
        "files" | "files-tabs" | "files-loading" | "changes-empty"
    ) {
        return false;
    }
    let checkout = l.app.services.checkouts.get_mut(project).unwrap();
    if name == "changes-empty" {
        checkout.git.as_mut().unwrap().changes.clear();
        checkout.diffs.clear();
        state.inspector.set_open(true);
        return true;
    }
    if matches!(name, "files" | "files-tabs") {
        checkout.directories.insert(String::new(), serde_json::from_value(json!({
            "path":"","entries":[{"name":"src","path":"src","kind":"directory","sizeBytes":null},{"name":"Cargo.toml","path":"Cargo.toml","kind":"file","sizeBytes":245}],"total":2,"nextOffset":null
        })).unwrap());
        checkout.files.insert("Cargo.toml".into(), caelum_protocol::ProjectFileContent {
            path:"Cargo.toml".into(),content:"[package]\nname = \"caelum-desktop\"\nversion = \"0.1.13\"\nedition = \"2024\"\n\n[dependencies]\ncaelum-core = { path = \"../../crates/caelum-core\" }\n".into(),size_bytes:245,truncated:false
        });
        checkout.tabs = vec!["Cargo.toml".into()];
        checkout.selected_file = Some("Cargo.toml".into());
        if name == "files-tabs" {
            for path in [
                "src/application/independent_session_workspace.rs",
                "README.md",
            ] {
                checkout.files.insert(
                    path.into(),
                    caelum_protocol::ProjectFileContent {
                        path: path.into(),
                        content:
                            "// Each checkout retains its own draft.\nlet owner = session.key();\n"
                                .into(),
                        size_bytes: 70,
                        truncated: false,
                    },
                );
                checkout.tabs.push(path.into());
            }
        }
    }
    l.app.services.revision += 1;
    crate::panels::show(state, panels::Screen::Files);
    if matches!(name, "files" | "files-tabs") {
        finish_fixture_reads(state.live.as_mut().unwrap());
    }
    true
}
