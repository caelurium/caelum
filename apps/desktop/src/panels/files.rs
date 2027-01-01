mod preview;
mod search;
mod tree;
pub(crate) use search::file_search_scene;

use caelum_core::application::{Checkout, Task, Workspace as Application};
use rune::{Cursor, Drag, El, Phase, Tx, col, icon, row, text};
use rune_kit::{Kit, diff, glyphs};

use crate::live::{Live, live, live_mut};
use crate::{Workspace, quiet_button, ui};

use super::Target;

/// The tree, path matches and text matches use the same monochrome symbols.
fn file_icon(path: &str) -> &'static rune::Icon {
    static CODE: rune::Icon = rune::Icon {
        name: "file-source",
        view: 16.,
        body: r#"<path d="m4.5 4.5-3.5 3.5 3.5 3.5m7-7 3.5 3.5-3.5 3.5M9.5 2.5l-3 11" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linejoin="round" stroke-linecap="round"/>"#,
    };
    static BOOK: rune::Icon = rune::Icon {
        name: "file-docs",
        view: 16.,
        body: r#"<path d="M8 4c-2-1.5-4.5-1.5-6.5-1v10c2-.5 4.5-.5 6.5 1 2-1.5 4.5-1.5 6.5-1V3c-2-.5-4.5-.5-6.5 1Zm0 0v10" fill="none" stroke="currentColor" stroke-width="1.2" stroke-linejoin="round"/>"#,
    };
    let name = path.rsplit('/').next().unwrap_or(path);
    let ext = name.rsplit_once('.').map_or("", |(_, ext)| ext);
    match ext.to_ascii_lowercase().as_str() {
        "lock" => &glyphs::LOCK,
        "md" | "mdx" | "markdown" | "rst" => &BOOK,
        "sh" | "bash" | "zsh" | "fish" => &ui::TERMINAL,
        "toml" | "yaml" | "yml" | "ini" | "conf" | "cfg" | "env" => &ui::SLIDERS,
        _ => {
            let icon = rune_kit::file_icon(name);
            if icon.name == glyphs::FILE_CODE.name {
                &CODE
            } else {
                icon
            }
        }
    }
}

#[derive(Default)]
pub(super) struct Browser {
    project: Option<String>,
    tree: tree::Tree,
    search: search::Search,
    height: f32,
    pub(super) viewport: crate::media::Viewport,
}

pub(crate) fn context_project(l: &Live) -> Option<String> {
    if l.managed_thread() {
        return crate::checkouts::displayed_checkout(l);
    }
    crate::checkouts::displayed_project(l).map(str::to_owned)
}

// A General chat's scratch directory scopes file reads, never the project browser.
fn chat_owner(l: &Live, project: &str) -> Option<usize> {
    let index = crate::split::composer_target(l)?;
    let session = &l.app.sessions[index];
    (session.unbound
        && session.scope.project == project
        && caelum_core::remote::native::checkout_id(project).is_none())
    .then_some(index)
}

pub(crate) fn chat_preview(l: &Live) -> Option<&Target> {
    let (index, target) = l.panels.chat_preview.as_ref()?;
    (chat_owner(l, &target.0) == Some(*index) && l.app.services.checkouts.contains_key(&target.0))
        .then_some(target)
}

pub(super) fn sync_document(l: &mut Live) -> Option<Target> {
    if let Some(target) = chat_preview(l) {
        return Some(target.clone());
    }
    l.panels.set_chat_preview(None);
    let project = context_project(l)?;
    let checkout = l.app.services.checkouts.get(&project)?;
    Some((project, checkout.selected_file.clone()?))
}

fn sync_owner(l: &mut Live) -> bool {
    let owner = context_project(l);
    let managed = l.managed_thread();
    let browser = &mut l.panels.browser;
    if browser.project == owner {
        return false;
    }
    browser.project = owner;
    browser.tree = Default::default();
    browser.search = Default::default();
    // A pane or Home destination can change while the inspector stays open.
    if let Some(project) = &browser.project
        && (!managed || connected(&l.app, &l.native, project))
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
    if l.panels.browser.project.as_deref() == Some(project) {
        l.panels.set_chat_preview(None);
        l.app.open_file(project.into(), path.into());
        l.panels.browser.tree.reveal(path);
    } else if let Some(index) = chat_owner(l, project) {
        // Only the reader owns this file. A late reply can populate the cache,
        // but must never select a tab or expand a directory in a checkout.
        let target = (project.into(), path.into());
        if l.panels.set_chat_preview(Some((index, target))) {
            l.app.task(Task::file_preview(project, path));
        }
    } else {
        return;
    }
    l.panels.pending_line = line.map(|line| (project.into(), path.into(), line));
    l.panels.selection = None;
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
        l.panels.selection = None;
    }
    l.app.open_file(project, path.to_owned());
    l.panels.browser.tree.reveal(path);
}

pub(crate) fn close_file(l: &mut Live, project: &str, path: &str) {
    if chat_preview(l).is_some_and(|(p, f)| p == project && f == path) {
        l.panels.set_chat_preview(None);
        return;
    }
    let Some(checkout) = l.app.services.checkouts.get_mut(project) else {
        return;
    };
    checkout.tabs.retain(|p| p != path);
    if checkout.selected_file.as_deref() == Some(path) {
        checkout.selected_file = checkout.tabs.last().cloned();
    }
    l.panels
        .clear_file_selection(&(project.into(), path.into()));
}

impl super::Panels {
    fn set_chat_preview(&mut self, next: Option<(usize, Target)>) -> bool {
        if self.chat_preview == next {
            return false;
        }
        if let Some((_, target)) = self.chat_preview.take() {
            self.clear_file_selection(&target);
            self.documents.remove(&target);
        }
        self.close_find();
        self.find.clear();
        self.chat_preview = next;
        self.synced = None;
        true
    }

    fn clear_file_selection(&mut self, target: &Target) {
        self.source_selections.remove(target);
        self.selection
            .take_if(|s| s.project == target.0 && s.path == target.1);
        self.pending_line
            .take_if(|(p, f, _)| *p == target.0 && *f == target.1);
    }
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
        .min_w(0.)
        .shrink()
        .grow(1.0)
        .truncate_middle()
}

pub(super) fn refresh_project(l: &mut Live, project: &str) {
    if l.managed_thread() && !connected(&l.app, &l.native, project) {
        return;
    }
    if let Some(path) = l
        .app
        .services
        .checkouts
        .get(project)
        .and_then(|checkout| checkout.selected_file.clone())
    {
        l.app.task(Task::file_preview(project, &path));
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

fn has_cached_files(app: &Application, project: &str, checkout: &Checkout) -> bool {
    !checkout.directories.is_empty()
        || !checkout.files.is_empty()
        || !checkout.binaries.is_empty()
        || checkout.search.is_some()
        || checkout.selected_file.as_ref().is_some_and(|path| {
            app.services
                .images
                .contains_key(&(project.into(), path.clone()))
        })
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
    if l.managed_thread() && !has_cached_files(&l.app, &project, checkout) {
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

fn connected(
    app: &Application,
    connections: &crate::remote::native::Connections,
    project: &str,
) -> bool {
    app.native_checkout(project)
        .and_then(|c| c.native_target())
        .is_some()
        && caelum_core::remote::native::lane(project)
            .and_then(|lane| connections.status(lane))
            .is_some_and(|status| matches!(status, caelum_core::remote::native::Status::Connected))
}

pub(super) fn files(s: &Workspace, k: &Kit) -> El {
    let l = live(s);
    let Some(project) = context_project(l) else {
        if let Some((owner, path)) = chat_preview(l) {
            return preview::selected(s, k, owner, path);
        }
        return ui::empty(
            "No project open",
            "Open a project to browse and search its files.",
            k,
        );
    };
    if l.managed_thread() && !connected(&l.app, &l.native, &project) {
        let supported = l
            .app
            .native_checkout(&project)
            .and_then(|c| c.native_target())
            .is_some();
        if supported
            && l.app
                .services
                .checkouts
                .get(&project)
                .is_some_and(|c| has_cached_files(&l.app, &project, c))
        {
            return files_at(s, k, &project);
        }
        return ui::empty(
            "Files unavailable",
            if supported {
                "Reconnect to the VM to browse this checkout."
            } else {
                "Boat does not expose a project file browser for this checkout."
            },
            k,
        );
    }
    files_at(s, k, &project)
}

fn files_at(s: &Workspace, k: &Kit, project: &str) -> El {
    let live = live(s);
    let state = &live.panels.browser;
    let mut browser = col()
        .w_full()
        .min_h(0.)
        .grow(1.)
        .key("file-browser")
        .child(state.search.field(k).mb(8.));
    let Some(checkout) = live.app.services.checkouts.get(project) else {
        return browser.child(ui::skeleton("Loading files", 4, k));
    };
    let (list, natural, row_height) = if state.search.active() {
        // Keep the reader steady as a query changes and results arrive.
        (
            state.search.results(&live.app, project, k),
            f32::INFINITY,
            state.search.row_height(),
        )
    } else {
        let (list, natural) = state.tree.view(live, project, k);
        (list, natural, tree::ROW)
    };
    if checkout.selected_file.is_none() && checkout.tabs.is_empty() {
        return browser.child(list.grow(1.));
    }
    let height = rune::memo::window_layout("file-browser").map_or(660., |r| r[3]);
    let (size, divider) = resize(state.height, natural, row_height, height, k);
    browser = browser.child(list.h(size)).child(divider);
    let Some(path) = &checkout.selected_file else {
        return browser.child(tabs(s, k, project, checkout));
    };
    if checkout.tabs.len() > 1 {
        browser = browser.child(tabs(s, k, project, checkout).mb(4.));
    }
    browser.child(preview::selected(s, k, project, path))
}

fn inline_tab(s: &Workspace, k: &Kit, project: &str) -> Option<El> {
    let l = live(s);
    if let Some((_, path)) = chat_preview(l) {
        return Some(tab(s, k, project, path, true, None));
    }
    let checkout = &l.app.services.checkouts[project];
    (checkout.tabs.len() == 1).then(|| tabs(s, k, project, checkout))
}

fn tabs(s: &Workspace, k: &Kit, project: &str, checkout: &Checkout) -> El {
    let tabs = row()
        .key("file-tabs")
        .role("tablist")
        .label("Open files")
        .focus_group()
        .focus_follows()
        .min_w(0.0)
        .center_y();
    let selected = |path: &String| checkout.selected_file.as_ref() == Some(path);
    if let [path] = checkout.tabs.as_slice() {
        return tabs.child(tab(s, k, project, path, selected(path), None));
    }
    let mut tabs = tabs.grow(1.).scroll_x().gap(2.);
    let available = rune::memo::window_layout("file-search-bar").map_or(372., |r| r[2]);
    let count = checkout.tabs.len() as f32;
    let mut names = std::collections::HashSet::new();
    let mut crowded = false;
    let widths = checkout
        .tabs
        .iter()
        .map(|path| {
            let name = path.rsplit('/').next().unwrap_or(path);
            let width = (rune::text::measure(name, &[], k.ty.ui_medium, None).0 + 33.).max(86.);
            crowded |= !names.insert(name) || width > (available / count - 2.).min(240.);
            width
        })
        .collect::<Vec<_>>();
    let space = available - if crowded { 24. } else { 0. };
    let limit = ((space + 2.) / count - 2.).clamp(100., 240.);
    for (path, natural) in checkout.tabs.iter().zip(widths) {
        tabs = tabs.child(tab(
            s,
            k,
            project,
            path,
            selected(path),
            Some(natural.min(limit)),
        ));
    }
    // Leave room for focus reveal on fractional-scale layouts.
    row()
        .w_full()
        .center_y()
        .child(tabs.child(rune::el().w(12.)))
        .children(crowded.then(|| tab_switcher(s, k)))
}

fn tab(
    s: &Workspace,
    k: &Kit,
    project: &str,
    path: &str,
    selected: bool,
    width: Option<f32>,
) -> El {
    let close_path = path.to_owned();
    let close_project = project.to_owned();
    let key = format!("file-tab-{}", crate::code_view::source_key(project, path));
    let close_key = format!("close-{key}");
    let focused = live(s)
        .focus_key
        .as_ref()
        .is_some_and(|f| f == &key || f == &close_key);
    let name = path.rsplit('/').next().unwrap_or(path);
    let close = quiet_button(&glyphs::CLOSE, "Close file")
        .on_press(move |s: &mut Workspace| close_file(live_mut(s), &close_project, &close_path))
        .build(k)
        .key(close_key)
        .label(format!("Close {path}"))
        .size(20.0, 24.0)
        .group_opacity(if selected || focused { 1.0 } else { 0.0 }, 1.0);
    let tab = row().h(30.).gap(2.).radius(k.radius.md).center_y();
    let tab = if let Some(width) = width {
        tab.w(width).pl(7.).pr(2.).children(selected.then(|| {
            // Mount on selection to reveal files opened from the tree or a link.
            let tab = key.clone();
            rune::el()
                .fill(ui::tonal_fill(k))
                .radius(k.radius.md)
                .matched("file-tab-selection")
                .matched_in_place()
                .matched_motion(k.motion.disclosure)
                .pin(Some(0.), Some(0.), Some(0.), Some(0.))
                .on_mount(move |_: &mut Workspace, tx| tx.scroll_into_view(&tab))
        }))
    } else {
        tab.pl(8.).pr(4.).min_w(0.).shrink().child(
            icon(file_icon(name), 14.)
                .color(k.c.icon_muted)
                .mr(4.)
                .a11y_hidden(),
        )
    };
    let tab = tab.child(tab_name(name, selected, k)).child(close);
    if chat_preview(live(s)).is_some() {
        return tab.key(key).help(path).hover_group();
    }
    let open = path.to_owned();
    crate::context::path(
        k.interactive(tab)
            .role("tab")
            .label(path)
            .help(path)
            .hover_group()
            .focus_group()
            .focus_return(if width.is_none() {
                "file-search"
            } else {
                "file-tabs"
            })
            .focusable(true)
            .focus_selected(selected)
            .focus_ring(1.5, -1.5, k.c.border_focus),
        project.into(),
        path.into(),
        false,
        key,
        move |s, tx| select_tab(s, &open, tx),
    )
}

fn matching_lines(content: &str, query: &str) -> impl Iterator<Item = usize> {
    content
        .lines()
        .enumerate()
        .filter(move |(_, line)| line.to_lowercase().contains(query))
        .map(|(i, _)| i + 1)
}

pub(super) fn find_next(s: &mut Workspace, backwards: bool, tx: &mut Tx) {
    let l = live_mut(s);
    let Some((project, path)) = l.panels.active_document.clone() else {
        return;
    };
    let Some(checkout) = l.app.services.checkouts.get(&project) else {
        return;
    };
    let Some(file) = checkout.files.get(&path) else {
        return;
    };
    let query = l.panels.find.text.to_lowercase();
    if query.is_empty() {
        return;
    }
    let lines: Vec<_> = matching_lines(&file.content, &query).collect();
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
    let max = (height - 284.).max(min);
    let rows = (height * 0.38 / row_height)
        .round()
        .min((max / row_height).floor());
    let auto = (rows * row_height).min(natural);
    let size = if saved == 0. { auto } else { saved }.clamp(min, max);
    let divider = col()
        .key("file-tree-divider")
        .w_full()
        .h(16.)
        .center()
        .cursor(Cursor::ResizeRow)
        .preserve_focus_on_press(true)
        .role("separator")
        .label("Resize file tree")
        .help("Drag to resize · Double-click to reset")
        .hover_group()
        .child(
            rune::el()
                .size(34., 3.)
                .radius(1.5)
                .fill(k.c.icon_muted)
                .group_opacity(0.45, 1.),
        )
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
