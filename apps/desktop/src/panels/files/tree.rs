//! Virtual outline over the checkout's paged listings. The keyboard cursor can
//! browse freely; only opening a file changes the selected tab.
use super::{Application, Live, Workspace, context_project, live, live_mut, open};
use crate::{panels::changes::status_badge, quiet_button, ui};
use caelum_core::application::{Checkout, Task};
use caelum_protocol::{GitFileStatus, ProjectEntryKind};
use rune::{El, Key, KeyEvent, ScrollSpec, Tx, col, el, icon, row, text};
use rune_kit::{Kit, ScrollBar, TreeKey, TreeModel, TreeRow};
use std::{collections::BTreeSet, rc::Rc};

pub(super) const ROW: f32 = 28.;
pub(super) const LIST: &str = "file-list";

#[derive(Default)]
pub(super) struct Tree {
    model: TreeModel<Node>,
    revision: Option<u64>,
    expanded: BTreeSet<String>,
    changes: ChangeIndex,
    selected: Option<String>,
    reveal: Option<String>,
}

/// Git reports tracked and untracked paths separately. Index the original
/// positions so lookups don't reorder Changes or duplicate the paths.
#[derive(Default)]
struct ChangeIndex {
    revision: Option<u64>,
    by_path: Vec<usize>,
}

impl ChangeIndex {
    fn sync(&mut self, revision: u64, changes: &[GitFileStatus]) {
        if self.revision == Some(revision) {
            return;
        }
        self.revision = Some(revision);
        // Most service updates leave the paths in the same order. Re-sorting
        // the existing permutation is linear in that common case.
        if self.by_path.len() != changes.len() {
            self.by_path.clear();
            self.by_path.extend(0..changes.len());
        }
        self.by_path
            .sort_unstable_by_key(|&i| (&changes[i].path, i));
    }

    fn lookup<'a>(
        &self,
        changes: &'a [GitFileStatus],
        path: &str,
        collapsed: bool,
    ) -> Option<&'a GitFileStatus> {
        // A retained virtual row may render before the next tree sync.
        if self.by_path.len() != changes.len() {
            return None;
        }
        let lower_bound = |key: &str| {
            let start = self
                .by_path
                .partition_point(|&i| changes[i].path.as_str() < key);
            self.by_path.get(start).map(|&i| &changes[i])
        };
        let first = lower_bound(path)?;
        if first.path == path {
            return Some(first);
        }
        if !collapsed {
            return None;
        }
        let suffix = first.path.strip_prefix(path)?;
        if suffix.starts_with('/') {
            return Some(first);
        }
        // A sibling such as `src-old` can sort between `src` and `src/`.
        let prefix = format!("{path}/");
        lower_bound(&prefix).filter(|change| change.path.starts_with(&prefix))
    }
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
    parent: Option<&str>,
) {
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
        } else if !expanded.contains(&entry.path) {
            model.insert_branch(parent, key, node);
        } else if model.insert_branch(parent, &key, node) {
            model.set_expanded(&key, true);
            directory(model, checkout, expanded, &entry.path, Some(&key));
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
        self.changes.sync(
            app.services.revision,
            checkout.git.as_ref().map_or(&[], |git| &git.changes),
        );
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
        let revealing = self.reveal.is_some();
        let previous = self
            .model
            .cursor()
            .filter(|_| !switched && !revealing)
            .map(str::to_owned);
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
            if let Some(saved) = app.preferences.files.get(project) {
                self.expanded.clone_from(&saved.expanded);
            } else {
                self.expanded.clear();
            }
            directory(&mut self.model, checkout, &self.expanded, "", None);
            self.revision = Some(checkout.directory_revision);
        }
        self.selected.clone_from(&checkout.selected_file);
        if let Some(cursor) = previous {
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
            .no_focus_ring()
            .on_key(key)
            .scroll(ScrollSpec {
                stick_bottom: false,
            });
        if let Some(cursor) = self.model.cursor() {
            list = list.active_descendant(cursor);
        }
        if !l.app.services.checkouts[project]
            .directories
            .contains_key("")
            && l.app.services.busy(&Task::Directory {
                project: project.into(),
                path: String::new(),
                offset: 0,
            })
        {
            return (list.child(ui::skeleton("Loading files", 4, k)), ROW * 4.);
        }
        let kit = k.clone();
        let owner = Rc::<str>::from(project);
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
                    if l.panels.browser.project.as_deref() != Some(&owner) {
                        return rune::el();
                    }
                    let Some((node, r)) = l.panels.browser.tree.model.row(i) else {
                        return rune::el();
                    };
                    item(l, owner.clone(), node, r, &kit)
                },
            )
            .virtual_rows_version((project, self.revision, &self.expanded));
        (
            list.child(rows).scroll_edge_fade(7.).scroll_bar(k),
            count as f32 * ROW,
        )
    }
}

fn outline(model: &TreeModel<Node>, r: TreeRow<'_>, selected: bool, k: &Kit) -> El {
    // Each child's glyph starts under its parent's name. Bound only the visual
    // indent in deep trees; assistive navigation still gets the actual level.
    const INDENT: f32 = 20.;
    let depth = r.depth.min(6);
    let mut item = ui::selected_row(
        row()
            .role("treeitem")
            .level(r.depth + 1)
            .focus_selected(selected)
            .w_full()
            .h(ROW)
            .pl(8. + depth as f32 * INDENT)
            .pr(8.)
            .gap(6.)
            .center_y()
            .hover_group()
            .motion(k.motion.control),
        selected,
        k,
    );
    if !selected {
        item = item.hover(k.c.hover);
    }
    if r.cursor {
        item = item.focus_ring_for(LIST, 1., -1., k.c.border_focus);
    }
    if let Some(open) = r.expanded {
        item = item.expanded(open);
    }
    // End a guide at the last sibling, even when that sibling has children.
    let mut child = r.id;
    for level in (0..r.depth).rev() {
        let Some(parent) = model.parent(child) else {
            break;
        };
        // Beyond the indent limit, keep the visible ancestors in their columns.
        let last = level < depth && model.children(Some(parent)).last() == Some(child);
        child = parent;
        if level >= depth || (last && level + 1 < r.depth) {
            continue;
        }
        let x = 15. + level as f32 * INDENT;
        let guide = el().absolute(x, 0.).a11y_hidden();
        item = item.child(if last {
            guide
                .size(9., ROW / 2. + 1.)
                .corners([0., 0., 0., 6.])
                .border_sides([0., 0., 1., 1.], k.c.border_base)
        } else {
            guide.w(1.).h(ROW).fill(k.c.border_base)
        });
    }
    item
}

fn contents<'a>(l: &Live, project: &str, node: &'a Node, r: TreeRow<'_>, k: &Kit) -> (&'a str, El) {
    if let Some(open) = r.expanded {
        // Match the file glyph's 14pt column, accounting for the chevron's inset.
        return (node.name(), ui::disclosure(open, k).size(18., 18.).mx(-2.));
    }
    let (name, symbol) = match node {
        Node::Entry(path) => (node.name(), Some(super::file_icon(path))),
        Node::Unloaded(path) | Node::More { path, .. } => {
            let task = Task::Directory {
                project: project.into(),
                path: path.clone(),
                offset: 0,
            };
            if l.app.services.busy(&task) {
                ("Loading files…", None)
            } else if l.app.services.error(&task).is_some() {
                ("Retry loading files", Some(&ui::REFRESH))
            } else if matches!(node, Node::More { .. }) {
                (node.name(), Some(&ui::MORE))
            } else {
                ("Load files", Some(&ui::REFRESH))
            }
        }
        Node::Empty => (node.name(), None),
    };
    (
        name,
        symbol.map_or_else(|| el().w(14.), |glyph| icon(glyph, 14.)),
    )
}

fn with_status(
    row: El,
    checkout: &Checkout,
    index: &ChangeIndex,
    path: &str,
    collapsed: bool,
    k: &Kit,
) -> El {
    let Some(git) = &checkout.git else {
        return row;
    };
    let Some(change) = index.lookup(&git.changes, path, collapsed) else {
        return row;
    };
    let (description, badge) = if change.path == path {
        let (status, ink) = status_badge(&change.index_status, &change.worktree_status, k);
        let badge = text(&status)
            .font(k.ty.small_medium)
            .color(ink)
            .single_line();
        (status, badge)
    } else {
        ("Contains changes".into(), ui::status_dot(k.c.icon_muted))
    };
    row.description(description)
        .child(el().min_w(16.).center().a11y_hidden().child(badge))
}

fn item(l: &Live, project: Rc<str>, node: &Node, r: TreeRow<'_>, k: &Kit) -> El {
    let Some(checkout) = l.app.services.checkouts.get(project.as_ref()) else {
        return rune::el();
    };
    let selected =
        matches!(node, Node::Entry(path) if checkout.selected_file.as_ref() == Some(path));
    let (name, leading) = contents(l, &project, node, r, k);
    let strong = selected || r.expanded.is_some();
    let row = outline(&l.panels.browser.tree.model, r, selected, k)
        .child(
            leading
                .key("icon")
                .color(if selected || r.expanded == Some(true) {
                    k.c.icon_base
                } else {
                    k.c.icon_muted
                })
                .group_color(k.c.icon_base)
                .a11y_hidden(),
        )
        .child(
            text(name)
                .key("label")
                .font(if strong { k.ty.ui_medium } else { k.ty.ui })
                .color(if strong {
                    k.c.text_base
                } else if !matches!(node, Node::Entry(_)) {
                    k.c.text_muted
                } else {
                    k.c.text_base.mix(k.c.text_muted, 0.32)
                })
                .group_color(k.c.text_base)
                .min_w(0.)
                .grow(1.)
                .shrink()
                .truncate_middle()
                .a11y_hidden(),
        );
    let cursor = Rc::<str>::from(r.id);
    let owner = project.clone();
    let press = move |s: &mut Workspace, tx: &mut Tx| {
        let l = live_mut(s);
        if context_project(l).as_deref() != Some(&owner) {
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
        let row = with_status(
            row,
            checkout,
            &l.panels.browser.tree.changes,
            path,
            r.expanded == Some(false),
            k,
        );
        crate::context::path(
            row.label(path).help(path),
            project.to_string(),
            path.clone(),
            r.expanded.is_some(),
            r.id.into(),
            press,
        )
    } else {
        row.key(r.id).label(name).on_press(press)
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
        .on_press(|s: &mut Workspace, tx: &mut rune::Tx| {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn badges_distinguish_siblings_and_follow_git_only_refreshes() {
        let mut changes = ["src/main.rs", "src-old/main.rs", "src"].map(|path| GitFileStatus {
            path: path.into(),
            index_status: String::new(),
            worktree_status: "M".into(),
            modified_at: None,
            revision: String::new(),
        });
        let mut index = ChangeIndex::default();
        index.sync(1, &changes);
        assert_eq!(index.lookup(&changes, "src", true), Some(&changes[2]));

        changes[2].path = "zzz".into();
        index.sync(2, &changes);
        assert_eq!(index.lookup(&changes, "src", true), Some(&changes[0]));
        assert!(index.lookup(&changes, "src", false).is_none());
        changes[0].path = "src.rs".into();
        index.sync(3, &changes);
        assert!(index.lookup(&changes, "src", true).is_none());
    }
}
