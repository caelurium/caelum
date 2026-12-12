mod preview;
mod search;
mod tree;
pub(crate) use search::file_search_scene;

use caelum_core::application::{Task, Workspace as Application};
use rune::{Cursor, Drag, El, Phase, Tx, col, row, text};
use rune_kit::{Kit, diff, glyphs};

use crate::live::{Live, live, live_mut};
use crate::{Workspace, quiet_button, ui};

use super::Screen;

#[derive(Default)]
pub(super) struct Browser {
    project: Option<String>,
    tree: tree::Tree,
    search: search::Search,
    height: f32,
}

pub(crate) fn context_project(l: &Live) -> Option<String> {
    if l.panels.screen == Screen::Remote {
        return crate::checkouts::displayed_checkout(l);
    }
    crate::checkouts::displayed_project(l).map(str::to_owned)
}

fn sync_owner(l: &mut Live) -> bool {
    let owner = context_project(l);
    let browser = &mut l.panels.browser;
    if browser.project == owner {
        return false;
    }
    browser.project = owner;
    browser.tree = Default::default();
    browser.search = Default::default();
    // A pane or Home destination can change while the inspector stays open.
    if l.panels.screen != Screen::Remote
        && let Some(project) = &browser.project
        && !l
            .app
            .services
            .checkouts
            .get(project)
            .is_some_and(|c| c.directories.contains_key(""))
    {
        let root = Task::Directory {
            project: project.clone(),
            path: String::new(),
            offset: 0,
        };
        if !l.app.services.busy(&root) && l.app.services.error(&root).is_none() {
            refresh_tree(&mut l.app, project);
        }
    }
    true
}

pub(crate) fn poll(l: &mut Live, tx: &mut Tx) -> bool {
    let changed = sync_owner(l);
    let browser = &mut l.panels.browser;
    let Some(project) = &browser.project else {
        return changed;
    };
    if changed {
        tx.wake_after(std::time::Duration::ZERO);
    }
    if browser.search.active() {
        browser.search.poll(&mut l.app, project, l.clock, tx) || changed
    } else {
        browser.tree.sync(&mut l.app, project, tx) || changed
    }
}

pub(super) fn focus_search(l: &mut Live, content: bool) {
    sync_owner(l);
    l.panels.browser.search.focus(content, l.clock);
}

pub(super) fn open(l: &mut Live, project: &str, path: &str, line: Option<usize>) {
    sync_owner(l);
    l.panels.pending_line = line.map(|line| (project.into(), path.into(), line));
    l.panels.preview_page = line.unwrap_or(1).saturating_sub(1) / 200;
    l.panels.selection = None;
    l.app.open_file(project.into(), path.into());
    if l.panels.browser.project.as_deref() == Some(project) {
        l.panels.browser.tree.reveal(path);
    }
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
        l.panels.pending_line = None;
        l.panels.preview_page = 0;
        l.panels.selection = None;
    }
    l.app.open_file(project, path.to_owned());
    l.panels.browser.tree.reveal(path);
}

pub(crate) fn close_file(l: &mut Live, project: &str, path: &str) {
    let Some(checkout) = l.app.services.checkouts.get_mut(project) else {
        return;
    };
    checkout.tabs.retain(|p| p != path);
    if checkout.selected_file.as_deref() == Some(path) {
        checkout.selected_file = checkout.tabs.last().cloned();
    }
    let panels = &mut l.panels;
    panels
        .source_selections
        .remove(&(project.into(), path.into()));
    panels
        .selection
        .take_if(|s| s.project == project && s.path == path);
    panels
        .pending_line
        .take_if(|(p, f, _)| p == project && f == path);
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

fn tab_name(name: &str, selected: bool, k: &Kit) -> El {
    text(name)
        .font(if selected { k.ty.ui_medium } else { k.ty.ui })
        .color(if selected {
            k.c.text_base
        } else {
            k.c.text_muted
        })
        .group_color(k.c.text_base)
        .grow(1.0)
        .truncate_middle()
}

pub(super) fn refresh_project(l: &mut Live, project: &str) {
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
    refresh_tree(&mut l.app, project);
}

fn refresh_tree(app: &mut Application, project: &str) {
    let mut paths = vec![String::new()];
    if let Some(saved) = app.preferences.files.get(project) {
        paths.extend(saved.expanded.iter().cloned());
    }
    for path in paths {
        app.task(Task::Directory {
            project: project.into(),
            path,
            offset: 0,
        });
    }
}

pub(super) fn controls(l: &Live, k: &Kit) -> Option<El> {
    let project = context_project(l)?;
    let checkout = l.app.services.checkouts.get(&project)?;
    let search = &l.panels.browser.search;
    let searching = search.active();
    let expanded = l
        .app
        .preferences
        .files
        .get(&project)
        .is_some_and(|f| !f.expanded.is_empty());
    if l.panels.screen == Screen::Remote
        && checkout.directories.is_empty()
        && checkout.files.is_empty()
        && checkout.search.is_none()
    {
        return None;
    }
    Some(
        row()
            .center_y()
            .gap(4.)
            .children((expanded && !searching).then(|| tree::collapse_button(k)))
            .children(search.position(&l.app, &project, k))
            .child(
                quiet_button(
                    &ui::REFRESH,
                    if searching {
                        "Refresh results"
                    } else {
                        "Refresh file tree"
                    },
                )
                .on_press(move |s: &mut Workspace| {
                    let l = live_mut(s);
                    if context_project(l).as_ref() != Some(&project) {
                        return;
                    }
                    if searching {
                        l.panels.browser.search.run(&mut l.app, &project);
                    } else {
                        refresh_tree(&mut l.app, &project);
                        if l.app
                            .services
                            .checkouts
                            .get(&project)
                            .is_some_and(|c| c.git.is_some())
                        {
                            l.app.task(Task::Git {
                                project: project.clone(),
                            });
                        }
                    }
                })
                .build(k)
                .key("refresh-files"),
            ),
    )
}

pub(super) fn files(s: &Workspace, k: &Kit) -> El {
    match crate::checkouts::displayed_project(live(s)) {
        Some(project) => files_at(s, k, project),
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
    let state = &live.panels.browser;
    let mut browser = col()
        .w_full()
        .min_h(0.)
        .grow(1.)
        .key("file-browser")
        .child(state.search.field(k).mb(6.));
    let Some(checkout) = live.app.services.checkouts.get(&project) else {
        return browser.child(ui::skeleton("Loading files", 4, k));
    };
    let (list, natural, row_height) = if state.search.active() {
        // Keep the reader steady as a query changes and results arrive.
        (
            state.search.results(&live.app, &project, k),
            f32::INFINITY,
            state.search.row_height(),
        )
    } else {
        let (list, natural) = state.tree.view(live, &project, k);
        (list, natural, tree::ROW)
    };
    if checkout.selected_file.is_none() && checkout.tabs.is_empty() {
        return browser.child(list.grow(1.));
    }
    let [_, _, width, height] =
        rune::memo::window_layout("file-browser").unwrap_or([0., 0., 392., 660.]);
    let available = width - 16.;
    let (size, divider) = resize(state.height, natural, row_height, height, k);
    browser = browser.child(list.h(size)).child(divider);
    let mut tabs = row()
        .key("file-tabs")
        .role("tablist")
        .label("Open files")
        .focus_group()
        .focus_follows()
        .min_w(0.0)
        .grow(1.0)
        .scroll_x();
    let count = checkout.tabs.len().max(1) as f32;
    let mut names = std::collections::HashSet::new();
    let mut crowded = false;
    let widths = checkout
        .tabs
        .iter()
        .map(|path| {
            let name = path.rsplit('/').next().unwrap_or(path);
            let width = (rune::text::measure(name, &[], k.ty.ui_medium, None).0 + 36.0).max(86.0);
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
            .on_press(move |s: &mut Workspace| close_file(live_mut(s), &close_project, &close_path))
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
                    .pl(8.0)
                    .pr(4.0)
                    .gap(2.0)
                    .center_y()
                    .fill(if selected {
                        k.c.layer_01
                    } else {
                        rune::Color::TRANSPARENT
                    })
                    .child(tab_name(name, selected, k))
                    .child(close)
                    .children(selected.then(|| {
                        // The underline mounts once per selection, including opens from
                        // the file tree, search, links and restored checkouts.
                        let tab = key.clone();
                        rune::el()
                            .h(2.0)
                            .fill(k.c.text_accent)
                            .matched("file-tab-underline")
                            .matched_in_place()
                            .matched_motion(k.motion.disclosure)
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
                "file-search"
            } else {
                "file-tabs"
            })
            .focusable(true)
            .focus_selected(selected)
            .focus_ring(1.5, -1.5, k.c.border_focus),
            context_project,
            context_path,
            false,
            context_key,
            move |s, tx| select_tab(s, &path, tx),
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
        return browser.grow(1.0);
    };
    let Some(file) = checkout.files.get(path) else {
        return browser
            .child(ui::skeleton("Loading preview", 4, k))
            .grow(1.0);
    };
    let viewer = preview::file(s, k, &project, path, file);
    browser.child(viewer)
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

fn resize(saved: f32, natural: f32, row_height: f32, height: f32, k: &Kit) -> (f32, El) {
    // Keep two rows above the divider and leave room for tabs, actions and source.
    let min = tree::ROW * 2.;
    let max = (height - 326.).max(min);
    let rows = (height * 0.34 / row_height)
        .round()
        .min((max / row_height).floor());
    let auto = (rows * row_height).min(natural);
    let size = if saved == 0. { auto } else { saved }.clamp(min, max);
    let divider = col()
        .key("file-tree-divider")
        .w_full()
        .h(9.)
        .justify_center()
        .cursor(Cursor::ResizeRow)
        .preserve_focus_on_press(true)
        .role("separator")
        .label("Resize file tree")
        .help("Drag to resize · Double-click to reset")
        .hover_group()
        .child(ui::divider(k).fill(k.c.border_focus).group_opacity(0.3, 1.))
        .on_drag(move |s: &mut Workspace, drag: &mut Drag, tx: &mut Tx| {
            let height = &mut live_mut(s).panels.browser.height;
            match drag.phase {
                Phase::Down => drag.data = *height,
                Phase::Move => {
                    tx.instant();
                    let start = if drag.data == 0. { auto } else { drag.data };
                    *height = (start.clamp(min, max) + drag.dy).clamp(min, max);
                }
                Phase::Up if drag.cancelled() => *height = drag.data,
                Phase::Up => {}
            }
        })
        .on_double_press(|s: &mut Workspace| live_mut(s).panels.browser.height = 0.);
    (size, divider)
}
