//! Virtual outline over the checkout's paged listings. The keyboard cursor can
//! browse freely; only opening a file changes the selected tab.
use super::{Application, Live, Workspace, context_project, live, live_mut, open};
use crate::{panels::changes::status_badge, quiet_button, ui};
use caelum_core::application::{Checkout, Task};
use caelum_protocol::ProjectEntryKind;
use rune::{El, Key, KeyEvent, ScrollSpec, Tx, col, text};
use rune_kit::{
    Kit, ScrollBar, TreeItem, TreeKey, TreeModel, TreeRow, TreeStyle, file_icon, glyphs,
};
use std::collections::BTreeSet;

pub(super) const ROW: f32 = 28.;
pub(super) const LIST: &str = "file-list";

#[derive(Default)]
pub(super) struct Tree {
    model: TreeModel<Node>,
    revision: Option<u64>,
    expanded: BTreeSet<String>,
    selected: Option<String>,
    reveal: Option<String>,
}

enum Node {
    Entry(String),
    More { path: String, offset: usize },
    Empty,
    Unloaded(String),
}

impl Node {
    fn name(&self) -> &str {
        match self {
            Self::Entry(path) => path.rsplit('/').next().unwrap_or(path),
            Self::More { .. } => "More files",
            Self::Empty => "Empty folder",
            Self::Unloaded(_) => "",
        }
    }
}

fn id(path: &str) -> String {
    format!("file-tree-{path}")
}

fn directory(
    model: &mut TreeModel<Node>,
    checkout: &Checkout,
    expanded: &BTreeSet<String>,
    path: &str,
) {
    let parent = (!path.is_empty()).then(|| id(path));
    let parent = parent.as_deref();
    let Some(listing) = checkout.directories.get(path) else {
        model.insert(
            parent,
            format!("file-unloaded-{path}"),
            Node::Unloaded(path.into()),
        );
        return;
    };
    if listing.entries.is_empty() {
        model.insert(parent, format!("file-empty-{path}"), Node::Empty);
    }
    for entry in &listing.entries {
        let key = id(&entry.path);
        let node = Node::Entry(entry.path.clone());
        if entry.kind != ProjectEntryKind::Directory {
            model.insert(parent, key, node);
        } else if model.insert_branch(parent, &key, node) && expanded.contains(&entry.path) {
            model.set_expanded(&key, true);
            directory(model, checkout, expanded, &entry.path);
        }
    }
    if let Some(offset) = listing.next_offset {
        model.insert(
            parent,
            format!("file-more-{path}"),
            Node::More {
                path: path.into(),
                offset,
            },
        );
    }
}

/// Follow a tab, link or search result through the actual listings. Request
/// just the next missing page, even when a parent folder is on a later page.
fn follow(app: &mut Application, project: &str, target: &str) -> bool {
    let checkout = &app.services.checkouts[project];
    if checkout.selected_file.as_deref() != Some(target)
        || target
            .split('/')
            .any(|part| matches!(part, "" | "." | ".."))
    {
        return false;
    }
    let mut parent = "";
    for end in target
        .match_indices('/')
        .map(|(i, _)| i)
        .chain([target.len()])
    {
        let path = &target[..end];
        let offset = match checkout.directories.get(parent) {
            None => 0,
            Some(listing) => {
                if let Some(entry) = listing.entries.iter().find(|e| e.path == path) {
                    if entry.kind != ProjectEntryKind::Directory || path == target {
                        return false;
                    }
                    app.preferences
                        .files
                        .entry(project.into())
                        .or_default()
                        .expanded
                        .insert(path.into());
                    parent = path;
                    continue;
                }
                let Some(next) = listing
                    .next_offset
                    .filter(|&n| n > 0 && n == listing.entries.len())
                else {
                    return false;
                };
                next
            }
        };
        let task = Task::Directory {
            project: project.into(),
            path: parent.into(),
            offset,
        };
        if app.services.error(&task).is_some() {
            return false;
        }
        if !app.services.busy(&task) {
            app.task(task);
        }
        return true;
    }
    false
}

impl Tree {
    pub(super) fn reveal(&mut self, path: &str) {
        // Selecting the same tab again should scroll back to its row.
        self.selected = None;
        self.reveal = (!self.model.contains(&id(path))).then(|| path.into());
        if self.reveal.is_some() {
            self.revision = None;
        }
    }

    pub(super) fn sync(&mut self, app: &mut Application, project: &str, tx: &mut Tx) -> bool {
        let Some(checkout) = app.services.checkouts.get(project) else {
            return false;
        };
        let rebuild = self.revision != Some(checkout.directory_revision)
            || app
                .preferences
                .files
                .get(project)
                .map_or(!self.expanded.is_empty(), |saved| {
                    saved.expanded != self.expanded
                });
        let switched = self.selected != checkout.selected_file;
        if !rebuild && !switched {
            return false;
        }
        let previous = self.model.cursor().map(str::to_owned);
        let revealing = self.reveal.is_some();
        if let Some(path) = &self.reveal {
            if follow(app, project, path) {
                tx.wake_after(std::time::Duration::ZERO);
            } else {
                self.reveal = None;
            }
        }
        let checkout = &app.services.checkouts[project];
        if rebuild {
            self.model = TreeModel::new().key(LIST);
            self.expanded = app
                .preferences
                .files
                .get(project)
                .map(|saved| saved.expanded.clone())
                .unwrap_or_default();
            directory(&mut self.model, checkout, &self.expanded, "");
            self.revision = Some(checkout.directory_revision);
        }
        self.selected.clone_from(&checkout.selected_file);
        if !switched
            && !revealing
            && let Some(cursor) = previous
        {
            self.model.select(&cursor);
        } else if let Some(path) = &self.selected {
            self.model.reveal(&id(path), tx);
        } else if let Some(first) = self.model.visible_id(0).map(str::to_owned) {
            self.model.select(&first);
        }
        true
    }

    pub(super) fn view(&self, l: &Live, project: &str, k: &Kit) -> (El, f32) {
        let count = self.model.visible_len();
        let mut list = col()
            .key(LIST)
            .role("tree")
            .label("Project files")
            .w_full()
            .min_h(0.)
            .focusable(true)
            .on_key(key)
            .scroll(ScrollSpec {
                stick_bottom: false,
            });
        if let Some(cursor) = self.model.cursor() {
            list = list.active_descendant(cursor);
        }
        let root = Task::Directory {
            project: project.into(),
            path: String::new(),
            offset: 0,
        };
        if !l.app.services.checkouts[project]
            .directories
            .contains_key("")
            && l.app.services.busy(&root)
        {
            return (list.child(ui::skeleton("Loading files", 4, k)), ROW * 4.);
        }
        let kit = k.clone();
        let owner = project.to_owned();
        let rows = col()
            .w_full()
            .instant_changes()
            .growth(rune::GrowthSpec::default())
            .virtual_rows(
                count,
                ROW,
                |s: &Workspace, i| {
                    live(s)
                        .panels
                        .browser
                        .tree
                        .model
                        .visible_id(i)
                        .unwrap_or_default()
                        .into()
                },
                move |s: &Workspace, i| {
                    let l = live(s);
                    if l.panels.browser.project.as_ref() != Some(&owner) {
                        return rune::el();
                    }
                    let Some((node, r)) = l.panels.browser.tree.model.row(i) else {
                        return rune::el();
                    };
                    item(l, &owner, node, r, &kit)
                },
            )
            .virtual_rows_version((project, self.revision, &self.expanded));
        (list.child(rows).scroll_bar(k), count as f32 * ROW)
    }
}

fn item(l: &Live, project: &str, node: &Node, mut r: TreeRow<'_>, k: &Kit) -> El {
    let Some(checkout) = l.app.services.checkouts.get(project) else {
        return rune::el();
    };
    let focused = r.cursor && l.focus_key.as_deref() == Some(LIST);
    let mut style = TreeStyle::from_kit(k).gap(6.).radius(k.radius.md);
    style.row_height = ROW;
    style.indent = 16.;
    style.selected = k.c.pressed;
    style.guide = k.c.border_weak;
    // Leave room for the filename even in a deeply nested minimum-width dock.
    r.depth = r.depth.min(7);
    let mut entry = TreeItem::new(node.name());
    let mut description = None;
    let mut selected = false;
    match node {
        Node::Entry(path) => {
            selected = checkout.selected_file.as_ref() == Some(path);
            let icon = match r.expanded {
                Some(true) => &glyphs::FOLDER_OPEN,
                Some(false) => &glyphs::FOLDER,
                None => file_icon(node.name()),
            };
            entry = entry.icon(icon);
            if selected || r.expanded == Some(true) {
                entry = entry.icon_color(k.c.icon_base);
                style = style.label(k.ty.ui_medium, k.c.text_base, k.c.text_base);
            }
            if let Some(git) = &checkout.git {
                if let Some(change) = git.changes.iter().find(|c| c.path == *path) {
                    let (status, ink) =
                        status_badge(&change.index_status, &change.worktree_status, k);
                    entry = entry.trailing(
                        text(&status)
                            .font(k.ty.small_medium)
                            .color(ink)
                            .a11y_hidden(),
                    );
                    description = Some(status);
                } else if r.expanded == Some(false)
                    && git.changes.iter().any(|c| {
                        c.path
                            .strip_prefix(path)
                            .is_some_and(|rest| rest.starts_with('/'))
                    })
                {
                    entry = entry.dot(k.c.icon_muted);
                    description = Some("Contains changes".into());
                }
            }
        }
        Node::Unloaded(path) | Node::More { path, .. } => {
            let task = Task::Directory {
                project: project.into(),
                path: path.clone(),
                offset: 0,
            };
            entry = if l.app.services.busy(&task) {
                TreeItem::new("Loading files…").label_color(k.c.text_muted)
            } else if l.app.services.error(&task).is_some() {
                TreeItem::new("Retry loading files").icon(&ui::REFRESH)
            } else if matches!(node, Node::More { .. }) {
                entry.icon(&ui::MORE)
            } else {
                TreeItem::new("Load files").icon(&ui::REFRESH)
            };
        }
        Node::Empty => entry = entry.label_color(k.c.text_muted),
    }
    let mut row = entry.build(k, &r.selected(selected), &style).key(r.id);
    if focused && !selected {
        row = row.fill(k.c.hover).outline(1., -1., k.c.border_focus);
    }
    if let Some(description) = description {
        row = row.description(description);
    }
    let cursor = r.id.to_owned();
    let owner = project.to_owned();
    let press = move |s: &mut Workspace, tx: &mut Tx| {
        let l = live_mut(s);
        if context_project(l).as_ref() != Some(&owner) {
            return;
        }
        l.panels.browser.tree.reveal = None;
        let model = &mut l.panels.browser.tree.model;
        model.select(&cursor);
        if model.is_branch(&cursor) {
            model.toggle(&cursor);
        }
        tx.focus(LIST, false);
        activate(l, &cursor);
    };
    if let Node::Entry(path) = node {
        crate::context::path(
            row.label(path).help(path),
            project.into(),
            path.clone(),
            r.expanded.is_some(),
            r.id.into(),
            press,
        )
    } else {
        row.on_press_tx(press)
    }
}

fn key(s: &mut Workspace, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if ev.key == Key::Escape {
        live_mut(s).focus();
        return true;
    }
    let l = live_mut(s);
    let model = &mut l.panels.browser.tree.model;
    let before = model
        .cursor()
        .map(|key| (key.to_owned(), model.is_expanded(key)));
    match model.handle_key(ev, Node::name, tx) {
        TreeKey::Ignored => return false,
        TreeKey::Open(key) => activate(l, &key),
        TreeKey::Handled => {
            if let Some((key, open)) = before
                && open != model.is_expanded(&key)
            {
                activate(l, &key);
            }
        }
    }
    l.panels.browser.tree.reveal = None;
    true
}

fn activate(l: &mut Live, key: &str) {
    let Some(project) = context_project(l) else {
        return;
    };
    if l.panels.browser.project.as_ref() != Some(&project) {
        return;
    }
    let model = &l.panels.browser.tree.model;
    let Some(node) = model.get(key) else { return };
    let (path, offset) = match node {
        Node::Empty => return,
        Node::Unloaded(path) => (path, 0),
        Node::More { path, offset } => (path, *offset),
        Node::Entry(path) if model.is_branch(key) => {
            let saved = l.app.preferences.files.entry(project.clone()).or_default();
            if !model.is_expanded(key) {
                saved.expanded.remove(path);
                return;
            }
            saved.expanded.insert(path.clone());
            (path, 0)
        }
        Node::Entry(path) => {
            let path = path.clone();
            open(l, &project, &path, None);
            return;
        }
    };
    let task = Task::Directory {
        project,
        path: path.clone(),
        offset,
    };
    if !l.app.services.busy(&task) {
        l.app.task(task);
    }
}

pub(super) fn collapse_button(k: &Kit) -> El {
    static COLLAPSE: rune::Icon = rune::Icon {
        name: "collapse-folders",
        view: 16.,
        body: r#"<path d="M4 2l4 4 4-4M4 14l4-4 4 4" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"/>"#,
    };
    quiet_button(&COLLAPSE, "Collapse all folders")
        .on_press_tx(|s: &mut Workspace, tx| {
            let l = live_mut(s);
            if let Some(project) = context_project(l)
                && let Some(saved) = l.app.preferences.files.get_mut(&project)
            {
                saved.expanded.clear();
                l.panels.browser.tree.model.collapse_all();
                l.panels.browser.tree.reveal = None;
                tx.scroll_to_instant(LIST, 0., 0.);
                tx.focus(LIST, true);
            }
        })
        .build(k)
        .key("file-tree-collapse")
}
