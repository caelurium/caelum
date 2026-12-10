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
    if name == "files-tree" {
        let checkout = l.app.services.checkouts.get_mut(project).unwrap();
        let mut entries = vec![
            json!({"name":"src","path":"src","kind":"directory","sizeBytes":null}),
            json!({"name":"Cargo.toml","path":"Cargo.toml","kind":"file","sizeBytes":245}),
            json!({"name":"README.md","path":"README.md","kind":"file","sizeBytes":120}),
        ];
        for i in 0..24 {
            let name = format!("module_{i:02}_with_a_descriptive_workspace_name.rs");
            entries.push(json!({
                "name":name,
                "path":format!("crates/caelum-core/src/{name}"),
                "kind":"file",
                "sizeBytes":512
            }));
        }
        let total = entries.len();
        checkout.directories.insert(
            String::new(),
            serde_json::from_value(json!({
                "path":"","entries":entries,"total":total,"nextOffset":null
            }))
            .unwrap(),
        );
        checkout.directories.insert(
            "src".into(),
            serde_json::from_value(json!({
                "path":"src","entries":[
                    {"name":"main.rs","path":"src/main.rs","kind":"file","sizeBytes":400},
                    {"name":"application","path":"src/application","kind":"directory","sizeBytes":null}
                ],"total":2,"nextOffset":null
            }))
            .unwrap(),
        );
        let selected = "src/main.rs";
        checkout.files.insert(
            selected.into(),
            caelum_protocol::ProjectFileContent {
                path: selected.into(),
                content: "fn main() {\n    let workspace = Workspace::restore();\n    workspace.run();\n}\n"
                    .into(),
                size_bytes: 400,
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
            .insert("src".into());
        l.app.services.revision += 1;
        crate::panels::show(state, panels::Screen::Files);
        finish_fixture_reads(state.live.as_mut().unwrap());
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
