mod preview;

use caelum_core::application::Task;
use caelum_protocol::{ProjectEntryKind, ProjectSearchMode};
use rune::{El, ScrollSpec, Tx, col, row, text};
use rune_kit::{Kit, ScrollBar, diff, glyphs};

use crate::context::EditMenu;
use crate::live::{Live, live, live_mut};
use crate::{Workspace, quiet_button, ui};

use super::{action, label};

fn context_project(l: &Live) -> Option<String> {
    if l.panels.screen == super::Screen::Remote {
        let id = l.app.remote.saved.selected.as_deref()?;
        return Some(caelum_core::remote::native::project_key(id));
    }
    l.app.active_project.clone()
}

fn select_tab(s: &mut Workspace, path: &str, tx: &mut Tx) {
    let l = live_mut(s);
    let Some(project) = context_project(l) else {
        return;
    };
    let Some(checkout) = l.app.services.checkouts.get(&project) else {
        return;
    };
    if !checkout.tabs.iter().any(|tab| tab == path) {
        return;
    }
    if checkout.selected_file.as_deref() == Some(path) {
        tx.scroll_into_view(format!(
            "file-tab-{}",
            crate::code_view::source_key(&project, path)
        ));
    } else {
        l.panels.preview_page = 0;
        l.panels.selection = None;
    }
    l.app.open_file(project, path.to_owned());
}

fn tab_switcher(s: &Workspace, k: &Kit) -> El {
    crate::context::tab_switcher(
        s,
        k,
        "file-switcher",
        "Open files",
        |l| {
            let Some(c) = context_project(l).and_then(|p| l.app.services.checkouts.get(&p)) else {
                return vec![];
            };
            c.tabs
                .iter()
                .map(|path| {
                    let (dir, name) = path.rsplit_once('/').unwrap_or(("", path));
                    crate::context::Tab {
                        id: path.clone(),
                        title: name.into(),
                        detail: (!dir.is_empty()).then(|| dir.into()),
                        selected: c.selected_file.as_ref() == Some(path),
                    }
                })
                .collect()
        },
        select_tab,
    )
}

fn tab_name(name: &str, selected: bool, truncated: bool, k: &Kit) -> El {
    let label = |s: &str| {
        text(s)
            .font(if selected { k.ty.ui_medium } else { k.ty.ui })
            .color(if selected {
                k.c.text_base
            } else {
                k.c.text_muted
            })
            .group_color(k.c.text_base)
    };
    // Only split a clipped filename, so normal text keeps its kerning.
    let Some(dot) = name
        .rfind('.')
        .filter(|&i| truncated && i > 0 && name.len() - i <= 6)
    else {
        return label(name).min_w(0.0).grow(1.0).truncate();
    };
    let (stem, suffix) = name.split_at(dot);
    row()
        .min_w(0.0)
        .grow(1.0)
        .center_y()
        .child(label(stem).min_w(0.0).shrink().truncate())
        .child(label(suffix))
}

fn refresh_project(l: &mut Live, project: &str) {
    if let Some(path) = l
        .app
        .services
        .checkouts
        .get(project)
        .and_then(|checkout| checkout.selected_file.clone())
    {
        l.app.task(Task::File {
            project: project.into(),
            path,
        });
    }
    l.app.task(Task::Directory {
        project: project.into(),
        path: String::new(),
        offset: 0,
    });
}

fn run_search(s: &mut Workspace, _: &mut Tx) {
    let live = live_mut(s);
    let Some(project) = context_project(live) else {
        return;
    };
    live.app.task(Task::Search {
        project,
        query: live.panels.search.text.clone(),
        mode: if live.panels.content_search {
            ProjectSearchMode::Content
        } else {
            ProjectSearchMode::Files
        },
    });
}

pub(super) fn files(s: &Workspace, k: &Kit) -> El {
    let project = live(s).app.active_project.clone();
    match project {
        Some(project) => files_at(s, k, &project),
        None => ui::empty(
            "No project open",
            "Open a project to browse, search and read its files.",
            k,
        ),
    }
}

pub(super) fn boat(s: &Workspace, k: &Kit) -> El {
    let l = live(s);
    let Some(id) = l.app.remote.saved.selected.as_deref() else {
        return ui::empty(
            "No VM selected",
            "Choose a remote checkout to browse its files.",
            k,
        );
    };
    let Some(checkout) = l.app.remote.saved.checkouts.get(id) else {
        return ui::empty(
            "VM unavailable",
            "Refresh the remote checkout and try again.",
            k,
        );
    };
    if checkout.native_target().is_none() {
        return ui::empty(
            "Files unavailable",
            "Boat does not expose a project file browser for this checkout.",
            k,
        );
    }
    let project = caelum_core::remote::native::project_key(id);
    let cached =
        l.app.services.checkouts.get(&project).is_some_and(|c| {
            !c.directories.is_empty() || !c.files.is_empty() || c.search.is_some()
        });
    let connected = caelum_core::remote::native::lane(&project)
        .and_then(|lane| l.native.status(lane))
        .is_some_and(|status| matches!(status, caelum_core::remote::native::Status::Connected));
    if !cached && !connected {
        return ui::empty(
            "Files unavailable",
            "Reconnect to the VM to browse this checkout.",
            k,
        );
    }
    files_at(s, k, &project)
}

pub(super) fn prepare_boat(s: &mut Workspace) {
    let l = live_mut(s);
    let Some(id) = l.app.remote.saved.selected.clone() else {
        return;
    };
    let Some(checkout) = l.app.remote.saved.checkouts.get(&id) else {
        return;
    };
    if checkout.native_target().is_none() {
        return;
    }
    let project = caelum_core::remote::native::project_key(&id);
    let connected = caelum_core::remote::native::lane(&project)
        .and_then(|lane| l.native.status(lane))
        .is_some_and(|status| matches!(status, caelum_core::remote::native::Status::Connected));
    if connected {
        refresh_project(l, &project);
    }
}

fn files_at(s: &Workspace, k: &Kit, project: &str) -> El {
    let live = live(s);
    let project = project.to_owned();
    let mut browser = col().w_full().gap(4.0).key("file-browser").child(
        row()
            .gap(4.0)
            .center_y()
            .w_full()
            .child(
                ui::search_field(
                    &live.panels.search,
                    "Find files or text",
                    "Search files or text…",
                    k,
                )
                .grow(1.0)
                .min_w(0.0)
                .edit_menu("file-search", |s| Some(&mut live_mut(s).panels.search))
                .on_submit(run_search),
            )
            .child(
                quiet_button(&glyphs::SEARCH, "Find · Enter")
                    .on_press_tx(run_search)
                    .build(k)
                    .key("find-files"),
            )
            .child({
                let project = project.to_owned();
                quiet_button(&ui::REFRESH, "Refresh files")
                    .on_press(move |s: &mut Workspace| refresh_project(live_mut(s), &project))
                    .build(k)
            }),
    );
    browser = browser.child(
        row().w_full().center_y().child(
            ui::segmented_track()
                .label("Search mode")
                .child(
                    ui::segment("Paths", !live.panels.content_search, k)
                        .on_press(|s: &mut Workspace| live_mut(s).panels.content_search = false),
                )
                .child(
                    ui::segment("Content", live.panels.content_search, k)
                        .on_press(|s: &mut Workspace| live_mut(s).panels.content_search = true),
                ),
        ),
    );
    let Some(checkout) = live.app.services.checkouts.get(&project) else {
        return browser.child(ui::skeleton("Loading files", 4, k));
    };
    let mut listing = col().w_full().gap(2.0);
    if !live.panels.search.text.is_empty() {
        if let Some(results) = &checkout.search {
            if results.matches.is_empty() {
                listing = listing.child(ui::empty(
                    "No matches",
                    "Try a different file or content search.",
                    k,
                ));
            }
            for hit in &results.matches {
                let project = project.clone();
                let path = hit.path.clone();
                let line = hit.line;
                let context_project = project.clone();
                let context_path = path.clone();
                listing = listing.child(crate::context::path(
                    ui::choice(
                        &format!(
                            "{}{}",
                            hit.path,
                            hit.line.map(|l| format!(":{l}")).unwrap_or_default()
                        ),
                        hit.preview.as_deref().unwrap_or("Open file"),
                        false,
                        k,
                    )
                    .on_press(move |s: &mut Workspace| {
                        let live = live_mut(s);
                        live.panels.pending_line = line.map(|l| (project.clone(), path.clone(), l));
                        live.panels.selection = None;
                        live.app.open_file(project.clone(), path.clone());
                    }),
                    context_project,
                    context_path,
                    false,
                    format!("file-result-{}-{}", hit.path, line.unwrap_or_default()),
                ));
            }
            if results.truncated || results.skipped > 0 {
                listing = listing.child(label(
                    format!("Bounded results · {} files skipped", results.skipped),
                    k,
                ));
            }
        } else if live.app.services.busy(&Task::Search {
            project: project.clone(),
            query: live.panels.search.text.clone(),
            mode: if live.panels.content_search {
                ProjectSearchMode::Content
            } else {
                ProjectSearchMode::Files
            },
        }) {
            listing = listing.child(ui::skeleton("Searching files", 2, k));
        } else {
            listing = listing.child(ui::empty(
                "No matches",
                "Try a different file or content search.",
                k,
            ));
        }
    } else {
        listing = listing.child(directory(s, k, &project, "", 0));
    }
    // The tree keeps its content height but may use a share of the inspector,
    // so a tall pane browses without pinching the preview to a fixed strip.
    let panel_height = rune::memo::window_layout("inspector-panel").map_or(720.0, |rect| rect[3]);
    let tree_height = (panel_height * 0.28).clamp(112.0, 320.0);
    browser = browser.child(
        col()
            .w_full()
            .min_h(0.0)
            .scroll(ScrollSpec {
                stick_bottom: false,
            })
            .child(listing)
            .max_h(tree_height)
            .key("file-list")
            .scroll_bar(k),
    );
    let mut tabs = row()
        .key("file-tabs")
        .role("tablist")
        .label("Open files")
        .focus_group()
        .focus_follows()
        .min_w(0.0)
        .grow(1.0)
        .scroll_x();
    // Measure the fixed sibling, never the scroller's (potentially unbounded) content.
    let available = rune::memo::window_layout("file-list").map_or(376.0, |r| r[2]);
    let count = checkout.tabs.len().max(1) as f32;
    let mut names = std::collections::HashSet::new();
    let mut crowded = false;
    let widths = checkout
        .tabs
        .iter()
        .map(|path| {
            let name = path.rsplit('/').next().unwrap_or(path);
            let width = (rune::text::measure(name, &[], k.ty.ui_medium, None).0 + 42.0).max(86.0);
            crowded |= !names.insert(name) || width > (available / count).min(240.0);
            width
        })
        .collect::<Vec<_>>();
    let switcher = count > 1.0 && crowded;
    let space = available - if switcher { 28.0 } else { 0.0 };
    let limit = (space / count).clamp(108.0, 240.0);
    for (path, natural) in checkout.tabs.iter().zip(widths) {
        let project = project.clone();
        let path = path.clone();
        let close_path = path.clone();
        let close_project = project.clone();
        let selected = checkout.selected_file.as_ref() == Some(&path);
        let key = format!("file-tab-{}", crate::code_view::source_key(&project, &path));
        let close_key = format!("close-{key}");
        let context_project = project.clone();
        let context_path = path.clone();
        let context_key = key.clone();
        let focused = live
            .focus_key
            .as_ref()
            .is_some_and(|f| f == &key || f == &close_key);
        let name = path.rsplit('/').next().unwrap_or(&path);
        let width = natural.min(limit);
        let close = quiet_button(&glyphs::CLOSE, "Close file")
            .on_press(move |s: &mut Workspace| {
                {
                    let c = live_mut(s)
                        .app
                        .services
                        .checkouts
                        .get_mut(&close_project)
                        .unwrap();
                    c.tabs.retain(|p| p != &close_path);
                    if c.selected_file.as_ref() == Some(&close_path) {
                        c.selected_file = c.tabs.last().cloned();
                    }
                }
                let target = (close_project.clone(), close_path.clone());
                let panels = &mut live_mut(s).panels;
                panels.source_selections.remove(&target);
                if panels.selection.as_ref().is_some_and(|selection| {
                    selection.project == target.0 && selection.path == target.1
                }) {
                    panels.selection = None;
                }
            })
            .build(k)
            .key(close_key)
            .label(format!("Close {path}"))
            .size(20.0, 24.0)
            .group_opacity(if selected || focused { 1.0 } else { 0.0 }, 1.0);
        tabs = tabs.child(crate::context::path(
            k.interactive(
                row()
                    .h(32.0)
                    .w(width)
                    .px(8.0)
                    .gap(4.0)
                    .center_y()
                    .fill(if selected {
                        k.c.layer_01
                    } else {
                        rune::Color::TRANSPARENT
                    })
                    .child(tab_name(name, selected, natural > limit, k))
                    .child(close)
                    .children(selected.then(|| {
                        // The underline mounts once per selection, including opens from
                        // the file tree, search, links and restored checkouts.
                        let tab = key.clone();
                        rune::el()
                            .h(2.0)
                            .fill(k.c.text_accent)
                            .pin(Some(0.0), None, Some(0.0), Some(0.0))
                            .on_mount(move |_: &mut Workspace, tx| tx.scroll_into_view(&tab))
                    })),
            )
            .key(key)
            .role("tab")
            .label(&path)
            .help(&path)
            .hover_group()
            .focus_group()
            .focus_return(if checkout.tabs.len() == 1 {
                "find-files"
            } else {
                "file-tabs"
            })
            .focusable(true)
            .focus_selected(selected)
            .focus_ring(1.5, -1.5, k.c.border_focus)
            .on_press_tx(move |s, tx| select_tab(s, &path, tx)),
            context_project,
            context_path,
            false,
            context_key,
        ));
    }
    if !checkout.tabs.is_empty() {
        // Keep a little scroll room after the last tab so focus-reveal can
        // bring it fully inside the viewport on fractional-scale layouts.
        tabs = tabs.child(rune::el().w(12.0));
        browser = browser.child(
            row()
                .w_full()
                .center_y()
                .border_sides([0., 0., 1., 0.], k.c.border_weak)
                .child(tabs)
                .children(switcher.then(|| tab_switcher(s, k))),
        );
    }
    let Some(path) = &checkout.selected_file else {
        if live.app.services.busy(&Task::Directory {
            project: project.clone(),
            path: String::new(),
            offset: 0,
        }) && !checkout.directories.contains_key("")
        {
            return browser.grow(1.0);
        }
        return browser
            .child(ui::empty(
                "Explore your project",
                "Choose a file to read, search or attach.",
                k,
            ))
            .grow(1.0);
    };
    let Some(file) = checkout.files.get(path) else {
        return browser
            .child(ui::skeleton("Loading preview", 4, k))
            .grow(1.0);
    };
    let viewer = preview::file(s, k, &project, path, file);
    browser.child(viewer).grow(1.0).min_h(0.0)
}

pub(super) fn find_next(s: &mut Workspace, backwards: bool, tx: &mut Tx) {
    let l = live_mut(s);
    let Some(project) = context_project(l) else {
        return;
    };
    let Some(checkout) = l.app.services.checkouts.get(&project) else {
        return;
    };
    let Some(path) = checkout.selected_file.clone() else {
        return;
    };
    let Some(file) = checkout.files.get(&path) else {
        return;
    };
    let query = l.panels.find.text.to_lowercase();
    if query.is_empty() {
        return;
    }
    let lines: Vec<_> = file
        .content
        .lines()
        .enumerate()
        .filter(|(_, line)| line.to_lowercase().contains(&query))
        .map(|(i, _)| i + 1)
        .collect();
    if lines.is_empty() {
        return;
    }
    let super::Find::Open { cursor } = &mut l.panels.finding else {
        return;
    };
    let next = match *cursor {
        None => 0,
        Some(previous) if backwards => (previous + lines.len() - 1) % lines.len(),
        Some(previous) => (previous + 1) % lines.len(),
    };
    *cursor = Some(next);
    if let Some(document) = l.panels.documents.get_mut(&(project, path)) {
        let line = diff::LineRef::new(diff::Side::New, lines[next] as u32);
        document
            .diff
            .set_selection(Some(diff::LineRange::line(0, line)));
        document.diff.scroll_to_line(0, line, tx);
    }
}

fn directory(s: &Workspace, k: &Kit, project: &str, path: &str, depth: usize) -> El {
    let mut tree = col().w_full().gap(2.0);
    let Some(listing) = live(s)
        .app
        .services
        .checkouts
        .get(project)
        .and_then(|c| c.directories.get(path))
    else {
        return if live(s).app.services.busy(&Task::Directory {
            project: project.into(),
            path: path.into(),
            offset: 0,
        }) {
            tree.child(ui::skeleton("Loading files", 2, k))
        } else {
            tree.child(ui::caption("Files unavailable", k).padding(4.0))
        };
    };
    if listing.entries.is_empty() {
        return if path.is_empty() {
            tree.child(ui::empty(
                "No files found",
                "This checkout does not list any project files.",
                k,
            ))
        } else {
            tree.child(ui::caption("No files in this folder", k).padding(4.0))
        };
    }
    for entry in &listing.entries {
        let dir = entry.kind == ProjectEntryKind::Directory;
        let p = project.to_owned();
        let f = entry.path.clone();
        let expanded = live(s)
            .app
            .preferences
            .files
            .get(&p)
            .is_some_and(|saved| saved.expanded.contains(&f));
        tree = tree.child(crate::context::path(
            k.interactive(
                row()
                    .w_full()
                    .h(28.0)
                    .pl(6.0 + depth as f32 * 12.0)
                    .pr(6.0)
                    .gap(7.0)
                    .radius(6.0)
                    .center_y()
                    .child(
                        rune::icon(
                            if dir {
                                if expanded {
                                    &glyphs::CHEVRON_DOWN
                                } else {
                                    &glyphs::CARET_RIGHT
                                }
                            } else {
                                &ui::FILE
                            },
                            13.0,
                        )
                        .color(k.c.icon_muted),
                    )
                    .child(
                        text(&entry.name)
                            .font(k.ty.ui)
                            .color(k.c.text_base)
                            .truncate()
                            .min_w(0.0)
                            .grow(1.0),
                    ),
            )
            .role("button")
            .label(&entry.path)
            .focusable(true)
            .focus_ring(1.5, 0.0, k.c.border_focus)
            .on_press(move |s: &mut Workspace| {
                let live = live_mut(s);
                if dir {
                    let saved = live.app.preferences.files.entry(p.clone()).or_default();
                    if !saved.expanded.remove(&f) {
                        saved.expanded.insert(f.clone());
                        live.app.task(Task::Directory {
                            project: p.clone(),
                            path: f.clone(),
                            offset: 0,
                        });
                    }
                } else {
                    live.panels.preview_page = 0;
                    live.panels.selection = None;
                    live.app.open_file(p.clone(), f.clone());
                }
            })
            .key(format!("file-tree-{}", entry.path)),
            project.to_owned(),
            entry.path.clone(),
            dir,
            format!("file-tree-{}", entry.path),
        ));
        if dir && expanded && depth < 30 {
            tree = tree.child(directory(s, k, project, &entry.path, depth + 1));
        }
    }
    if let Some(offset) = listing.next_offset {
        tree = tree.child(action(
            "More files",
            Task::Directory {
                project: project.into(),
                path: path.into(),
                offset,
            },
            s,
            k,
        ));
    }
    tree
}
