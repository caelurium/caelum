//! Offline Files and Changes inspector scenes.
use super::finish_fixture_reads;
use crate::{Workspace, panels};
use serde_json::json;

const IMAGE_NAME: &str = "black-hole-ascii-dark-background.png";

pub(super) fn scene(state: &mut Workspace, name: &str) -> bool {
    let Some(l) = state.live.as_mut().filter(|l| l.fixture) else {
        return false;
    };
    let project = "/projects/caelum";
    if name == "files-chat" {
        use caelum_core::application::{Provider, Scope};
        let owner = "/scratch/workshop";
        let path = "/tmp/workshop.md";
        let index = l.app.new_background_session(Scope {
            project: owner.into(),
            provider: Provider::OpenCode,
        });
        let chat = &mut l.app.sessions[index];
        chat.unbound = true;
        chat.title = "Workshop notes".into();
        chat.conversation.history(
            Provider::OpenCode,
            &[
                json!({"id":"prompt","type":"user","text":"Save the agenda for Friday’s workshop."}),
                json!({"id":"answer","type":"assistant","finish":"stop","content":[
                    {"type":"text","text":format!("Saved the [workshop agenda](file://{path}).")}
                ]}),
            ],
            false,
        );
        let content = "# Friday workshop\n\n## Agenda\n\n- Review the [prototype](prototype.md).\n- Compare keyboard and pointer navigation.\n- Assign follow-ups.";
        l.app
            .services
            .checkouts
            .entry(owner.into())
            .or_default()
            .files
            .insert(
                path.into(),
                caelum_protocol::ProjectFileContent {
                    path: path.into(),
                    content: content.into(),
                    size_bytes: content.len() as u64,
                    truncated: false,
                },
            );
        panels::open_link(
            state,
            index,
            &format!("file://{path}"),
            &mut rune::Tx::default(),
        );
        finish_fixture_reads(state.live.as_mut().unwrap());
        return true;
    }
    if name == "changes-projects" {
        use caelum_core::application::{Access, Binding, Provider};
        let primary = l.app.selected.unwrap();
        l.app.sessions[primary].scope.provider = Provider::Codex;
        l.app.sessions[primary].projects = Some(vec![]);
        for (name, access) in [("nova", Access::Write), ("conflux", Access::Read)] {
            let path = format!("/projects/{name}");
            l.app.projects.push(caelum_protocol::ProjectInfo {
                name: name.into(),
                path: path.clone(),
            });
            l.app.sessions[primary]
                .projects
                .as_mut()
                .unwrap()
                .push(Binding {
                    worktree: path.clone(),
                    access,
                });
            let changes = if access == Access::Write {
                json!([{"path":"Cargo.toml","indexStatus":" ","worktreeStatus":"M"}])
            } else {
                json!([])
            };
            l.app
                .services
                .checkouts
                .entry(path.clone())
                .or_default()
                .git = Some(
                serde_json::from_value(json!({
                    "projectPath":path,"repositoryRoot":path,"branch":"main","changes":changes
                }))
                .unwrap(),
            );
        }
    }
    if matches!(name, "changes-statuses" | "changes-projects") {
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
    if matches!(
        name,
        "files-tree" | "files-image" | "files-binary" | "files-search" | "files-browse"
    ) {
        let checkout = l.app.services.checkouts.get_mut(project).unwrap();
        let browse = name == "files-browse";
        let listings: &[(&str, &[&str])] = if browse {
            &[
                (
                    "",
                    &[
                        "apps/",
                        "crates/",
                        "docs/",
                        "scripts/",
                        "Cargo.lock",
                        "Cargo.toml",
                        "README.md",
                    ],
                ),
                ("apps", &["desktop/"]),
                ("apps/desktop", &["assets/", "src/", "Cargo.toml"]),
                (
                    "apps/desktop/src",
                    &["live/", "panels/", "main.rs", "theme.rs"],
                ),
                (
                    "apps/desktop/src/panels",
                    &[
                        "files/",
                        "context_breakdown.rs",
                        "inspector_view.rs",
                        "navigation.rs",
                    ],
                ),
                (
                    "apps/desktop/src/panels/files",
                    &["preview.rs", "search.rs", "tree.rs"],
                ),
            ]
        } else {
            &[
                (
                    "",
                    &[
                        "assets/",
                        "src/",
                        "tests/",
                        "Cargo.lock",
                        "Cargo.toml",
                        "README.md",
                    ],
                ),
                (
                    "assets",
                    &[IMAGE_NAME, "clouds-sunlit-ascii.png", "icon.png"],
                ),
                ("src", &["application/", "main.rs", "theme.rs"]),
                ("src/application", &["session.rs", "workspace.rs"]),
                ("tests", &["restore.rs"]),
            ]
        };
        for &(path, names) in listings {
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
        if browse {
            checkout.git = Some(serde_json::from_value(json!({
                "projectPath":project,"repositoryRoot":project,"branch":"main",
                "changes":[
                    {"path":"apps/desktop/src/panels/files/tree.rs","indexStatus":" ","worktreeStatus":"M"},
                    {"path":"apps/desktop/src/panels/inspector_view.rs","indexStatus":"A","worktreeStatus":" "},
                    {"path":"docs/desktop.md","indexStatus":" ","worktreeStatus":"M"}
                ]
            })).unwrap());
            l.app
                .preferences
                .files
                .entry(project.into())
                .or_default()
                .expanded = listings
                .iter()
                .skip(1)
                .map(|(path, _)| (*path).into())
                .collect();
            state.inspector.set_width(state.inspector.min_width());
            l.app.services.revision += 1;
            crate::panels::show(state, panels::Screen::Files);
            finish_fixture_reads(state.live.as_mut().unwrap());
            return true;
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
        let main = "src/main.rs";
        let content = "mod application;\nmod theme;\n\nuse application::Workspace;\n\nfn main() {\n    let app = Workspace::restore();\n    app.run();\n}\n";
        checkout.files.insert(
            main.into(),
            caelum_protocol::ProjectFileContent {
                path: main.into(),
                content: content.into(),
                size_bytes: content.len() as u64,
                truncated: false,
            },
        );
        checkout.tabs = vec![main.into()];
        let expanded = &mut l
            .app
            .preferences
            .files
            .entry(project.into())
            .or_default()
            .expanded;
        if name == "files-binary" {
            let path = "assets/data.bin";
            checkout.tabs.push(path.into());
            checkout
                .binaries
                .insert(path.into(), (4096, (0..=255).cycle().take(1024).collect()));
        } else if name == "files-image" {
            let image = caelum_core::application::Attachment::image(
                format!("assets/{IMAGE_NAME}"),
                include_bytes!("../../assets/black-hole-ascii.png"),
            )
            .unwrap();
            checkout.tabs.push(image.path.clone());
            l.app
                .services
                .images
                .insert((project.into(), image.path), image.content);
            expanded.insert("assets".into());
        } else {
            expanded.extend(["src".into(), "src/application".into()]);
        }
        checkout.selected_file = checkout.tabs.last().cloned();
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
