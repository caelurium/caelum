//! App-owned context menus. Actions and editor selections belong to the clicked object.
pub(crate) mod automation;
mod files;
pub(crate) mod monitor;
mod project;
mod session;
mod workspace;
mod worktree;

pub(crate) use files::path;
pub(crate) use project::{project, project_group, project_tab, remote_checkout};
pub(crate) use session::{actions as session, button as session_button};
pub(crate) use workspace::{button as workspace_button, workspace};
pub(crate) use worktree::{actions as worktree, button as worktree_button};

use std::rc::Rc;

use crate::{
    Workspace,
    composer::chrome::Draft,
    live::{Live, live, live_mut},
    panels, ui,
};
use caelum_core::application::{Attachment, Task};
use rune::{El, Icon, Key, KeyEvent, PointerPress, TextEdit, Tx};
use rune_kit::{Kit, MenuItem, glyphs};

type Choose = Box<dyn FnOnce(&mut Workspace, &str, &mut Tx)>;

#[derive(Default)]
pub struct State {
    opened: Option<Opened>,
    revision: u64,
    paste: Option<(String, Scope, bool)>,
}

struct Opened {
    anchor: Anchor,
    origin: String,
    scope: Scope,
    menu: Menu,
    choose: Choose,
}

enum Anchor {
    /// A secondary press anchors at the pointer.
    Point(PointerPress),
    /// A row control opens the same menu directly below itself.
    Trigger {
        key: String,
        menu: &'static str,
        label: &'static str,
    },
    Tabs {
        menu: &'static str,
        label: &'static str,
    },
    /// The workspace menu anchors to its own toolbar button.
    Workspace,
    Monitor,
}

impl Anchor {
    fn workspace(&self) -> bool {
        matches!(self, Self::Workspace)
    }
}

impl From<PointerPress> for Anchor {
    fn from(at: PointerPress) -> Self {
        Self::Point(at)
    }
}

impl From<Option<PointerPress>> for Anchor {
    /// The workspace menu passes `None` when its toolbar button opens it.
    fn from(at: Option<PointerPress>) -> Self {
        at.map_or(Self::Workspace, Self::Point)
    }
}

#[derive(PartialEq, Eq)]
struct Scope {
    session: Option<usize>,
    remote: Option<(String, String)>,
    project: Option<String>,
    screen: panels::Screen,
    inspector: panels::Screen,
    overlay: Option<panels::Screen>,
    route: Option<u64>,
    settings: crate::settings::Page,
    models: bool,
    side: Option<usize>,
    question: Option<String>,
    file: Option<String>,
    review: Option<(String, String)>,
    background: bool,
}

impl Scope {
    fn of(l: &Live) -> Self {
        let session = crate::split::composer_target(l).or(l.app.selected);
        let project = panels::inspector_project(l);
        Self {
            session,
            remote: l.app.remote.saved.selected.as_ref().and_then(|id| {
                l.app
                    .remote
                    .saved
                    .checkouts
                    .get(id)
                    .map(|c| (id.clone(), c.thread.editor_key(id).to_owned()))
            }),
            screen: l.panels.screen,
            inspector: l.panels.inspector,
            overlay: l.panels.overlay(),
            route: l.panels.route_id(),
            settings: l.panels.settings_page,
            models: l.models.is_open(),
            side: session.filter(|i| l.commands.side_editors.contains_key(i)),
            question: session
                .and_then(|index| crate::questions::active(l, index).map(|p| p.request_id.clone())),
            file: project
                .as_ref()
                .and_then(|p| l.app.services.checkouts.get(p))
                .and_then(|c| c.selected_file.clone()),
            project,
            review: l.panels.review.clone(),
            background: l.app.window_background,
        }
    }
}

struct Item {
    id: String,
    key: Option<String>,
    title: String,
    detail: Option<String>,
    selected: Option<bool>,
    enabled: bool,
    danger: bool,
    icon: Option<&'static Icon>,
    shortcut: Option<&'static str>,
}

impl Item {
    fn new(id: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            key: None,
            title: title.into(),
            detail: None,
            selected: None,
            enabled: true,
            danger: false,
            icon: None,
            shortcut: None,
        }
    }
    fn key(mut self, key: impl Into<String>) -> Self {
        self.key = Some(key.into());
        self
    }
    fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }
    fn danger(mut self, danger: bool) -> Self {
        self.danger = danger;
        self
    }
    fn icon(mut self, icon: &'static Icon) -> Self {
        self.icon = Some(icon);
        self
    }
    fn shortcut(mut self, shortcut: &'static str) -> Self {
        self.shortcut = Some(shortcut);
        self
    }
}

pub(crate) struct Tab {
    pub id: String,
    pub title: String,
    pub detail: Option<String>,
    pub selected: bool,
}

/// Use the same focus return, dismissal and stale-target checks as row menus.
pub(crate) fn tab_switcher(
    s: &Workspace,
    k: &Kit,
    menu: &'static str,
    label: &'static str,
    tabs: impl Fn(&Live) -> Vec<Tab> + 'static,
    select: fn(&mut Workspace, &str, &mut Tx),
) -> El {
    let origin = format!("{menu}-trigger");
    crate::quiet_button(&glyphs::CHEVRON_DOWN, label)
        .expanded(is_open_for(s, &origin))
        .on_press({
            let origin = origin.clone();
            move |s: &mut Workspace| {
                let mut entries = Menu::new();
                for (i, tab) in tabs(live(s)).into_iter().enumerate() {
                    let mut item = Item::new(tab.id, tab.title).key(format!("{menu}-{i}"));
                    item.detail = tab.detail;
                    item.selected = Some(tab.selected);
                    entries = entries.item(item);
                }
                if !entries.0.is_empty() {
                    let anchor = Anchor::Tabs { menu, label };
                    show(s, anchor, origin.clone(), entries, select);
                }
            }
        })
        .build(k)
        .press_on_return()
        .has_popup(rune::HasPopup::Menu)
        .key(origin)
}

#[derive(Default)]
struct Menu(Vec<Option<Item>>);
impl Menu {
    fn new() -> Self {
        Self::default()
    }
    fn item(mut self, item: Item) -> Self {
        self.0.push(Some(item));
        self
    }
    fn separator(mut self) -> Self {
        if !self.0.is_empty() {
            self.0.push(None);
        }
        self
    }

    fn split_actions(mut self, l: &Live, choose_target: bool) -> Self {
        use crate::split::SplitOrientation::{Horizontal, Vertical};

        let width = l.window_width.get();
        if l.app.selected.is_none() || !Horizontal.fits(width) {
            return self;
        }
        if Vertical.fits(width) {
            let title = if choose_target {
                "Split right…"
            } else {
                "Open in split right"
            };
            self = self.item(
                Item::new("split-vertical", title)
                    .key("split-session-vertical")
                    .icon(Vertical.icon()),
            );
        }
        let title = if choose_target {
            "Split below…"
        } else {
            "Open in split below"
        };
        self.item(
            Item::new("split-horizontal", title)
                .key("split-session-horizontal")
                .icon(Horizontal.icon()),
        )
        .separator()
    }
}

fn show(
    s: &mut Workspace,
    anchor: impl Into<Anchor>,
    origin: String,
    menu: Menu,
    choose: impl FnOnce(&mut Workspace, &str, &mut Tx) + 'static,
) {
    let anchor = anchor.into();
    let l = live_mut(s);
    l.context.revision += 1;
    l.context.paste = None;
    l.context.opened = Some(Opened {
        anchor,
        origin,
        scope: Scope::of(l),
        menu,
        choose: Box::new(choose),
    });
}

pub fn is_open(s: &Workspace) -> bool {
    s.live.as_ref().is_some_and(is_open_in)
}

pub(crate) fn is_open_in(l: &Live) -> bool {
    l.context
        .opened
        .as_ref()
        .is_some_and(|m| m.scope == Scope::of(l))
}

pub fn is_open_for(s: &Workspace, origin: &str) -> bool {
    s.live.as_ref().is_some_and(|l| {
        l.context
            .opened
            .as_ref()
            .is_some_and(|m| m.origin == origin)
    })
}

pub(crate) fn close_live(l: &mut Live) {
    l.context.opened = None;
    l.context.paste = None;
    l.context.revision += 1;
}

pub fn close(s: &mut Workspace) {
    close_live(live_mut(s));
}

pub fn sync(l: &mut Live, tx: &mut Tx) -> bool {
    if let Some((origin, scope, waited)) = l.context.paste.take()
        && scope == Scope::of(l)
    {
        if l.focus_key.as_deref() == Some(&origin) {
            tx.request_paste();
        } else if !waited {
            l.context.paste = Some((origin, scope, true));
            tx.wake_after(std::time::Duration::ZERO);
        }
    }
    if l.context
        .opened
        .as_ref()
        .is_some_and(|m| m.scope != Scope::of(l))
    {
        l.context.opened = None;
        l.context.revision += 1;
        return true;
    }
    false
}

pub fn key(s: &mut Workspace, event: &KeyEvent) -> bool {
    if matches!(event.key, Key::Escape | Key::Tab) {
        close(s);
        return true;
    }
    false
}

pub fn overlay(s: &Workspace, k: &Kit, layers: &mut Vec<El>) {
    if !is_open(s) {
        return;
    }
    let state = &live(s).context;
    let opened = state.opened.as_ref().unwrap();
    let revision = state.revision;
    let icons = opened
        .menu
        .0
        .iter()
        .flatten()
        .any(|item| item.icon.is_some());
    layers.push(ui::popup_scrim("context-scrim", close));
    let (mut menu, label) = match &opened.anchor {
        Anchor::Point(at) => (
            rune_kit::Menu::new("context").at(at.x, at.y),
            "Context menu",
        ),
        Anchor::Trigger { key, menu, label } => {
            let at = rune::memo::window_layout(key).map_or(
                PointerPress { x: 16.0, y: 60.0 },
                |[x, y, _, height]| PointerPress {
                    x,
                    y: y + height + 4.0,
                },
            );
            (rune_kit::Menu::new(*menu).at(at.x, at.y), *label)
        }
        Anchor::Tabs { menu, label } => (
            rune_kit::Menu::new(*menu).placement(rune_kit::Placement::BottomEnd),
            *label,
        ),
        Anchor::Monitor => (
            rune_kit::Menu::new("monitor").placement(rune_kit::Placement::TopStart),
            "Monitor",
        ),
        Anchor::Workspace => (
            rune_kit::Menu::new("workspace").placement(rune_kit::Placement::BottomEnd),
            "Workspace menu",
        ),
    };
    let switcher = matches!(opened.anchor, Anchor::Tabs { .. });
    let threads = matches!(
        opened.anchor,
        Anchor::Tabs {
            menu: "thread-switcher",
            ..
        }
    );
    menu = menu.open(true).min_width(if threads {
        // Leave the title its usual room beside the project, status and shortcut.
        376.0
    } else if switcher {
        320.0
    } else {
        232.0
    });
    for entry in &opened.menu.0 {
        let Some(item) = entry else {
            menu = menu.separator();
            continue;
        };
        let id = item.id.clone();
        let mut row = MenuItem::new(&item.title)
            .danger(item.danger)
            .disabled(!item.enabled)
            .on_select_tx(move |s: &mut Workspace, tx| {
                if live(s).context.revision != revision || !is_open(s) {
                    return;
                }
                let opened = live_mut(s).context.opened.take().unwrap();
                close(s);
                (opened.choose)(s, &id, tx);
            });
        if let Some(key) = &item.key {
            row = row.key(key);
        }
        if let Some(detail) = &item.detail {
            row = row.description(detail);
        }
        if let Some(selected) = item.selected {
            row = row.checked(selected);
        }
        if let Some(icon) = item.icon {
            row = row.icon(icon);
        } else if icons {
            row = row.lead(rune::el().size(14.0, 14.0).a11y_hidden());
        }
        if let Some(shortcut) = item.shortcut {
            row = row.shortcut(ui::shortcut(shortcut));
        }
        if threads {
            row = ui::tabs::menu_row(live(s), k, &item.id, row);
        }
        menu = menu.item(row);
    }

    menu.build(k, layers);
    let surface = layers
        .pop()
        .unwrap()
        .label(label)
        .modal(true, close)
        .on_key(|s: &mut Workspace, event, _| key(s, event))
        .focus_return(&opened.origin);
    let surface = if threads {
        surface.on_key_preview(ui::tabs::shortcut)
    } else {
        surface
    };
    layers.push(if switcher {
        surface.max_w(400.0)
    } else {
        surface
    });
}

fn selection(tx: &Tx, origin: &str) -> Option<String> {
    tx.text_selection()
        .filter(|selection| {
            selection
                .texts()
                .iter()
                .any(|text| text.path().split('/').any(|part| part == origin) && text.is_selected())
        })
        .map(|selection| selection.text().to_owned())
}

pub fn message(
    el: El,
    index: usize,
    entry_index: usize,
    origin: String,
    user_entry: Option<String>,
    bookmark_entry: Option<String>,
) -> El {
    el.focusable(true)
        .tab_index(-1)
        .on_secondary_press(move |s: &mut Workspace, at, tx| {
            let text = live(s)
                .app
                .sessions
                .get(index)
                .and_then(|session| session.conversation.entries.get(entry_index))
                .map(caelum_core::application::presentation::entry_text)
                .unwrap_or_default();
            let selected = selection(tx, &origin);
            let mut menu = Menu::new();
            if selected.is_some() {
                menu = menu
                    .item(Item::new("selection", "Copy selection").icon(&glyphs::COPY))
                    .separator();
            }
            menu = menu
                .item(Item::new("copy", "Copy message").icon(&glyphs::COPY))
                .item(
                    Item::new("reuse", "Use in prompt")
                        .icon(&ui::EDIT)
                        .enabled(live(s).app.selected == Some(index)),
                );
            let bookmark = bookmark_entry.clone();
            if let Some(ref entry_id) = bookmark {
                let bookmarked = live(s).app.sessions[index].is_bookmarked(entry_id);
                menu = menu.item(
                    Item::new(
                        "bookmark",
                        if bookmarked {
                            "Remove bookmark"
                        } else {
                            "Bookmark message"
                        },
                    )
                    .icon(&ui::BOOKMARK),
                );
            }
            let entry = user_entry.clone();
            let owner = live(s).app.sessions[index].key();
            if entry.is_some() {
                menu = menu
                    .separator()
                    .item(Item::new("edit", "Edit in new branch…"))
                    .item(Item::new("rewind", "Rewind before this prompt…"));
            }
            show(s, at, origin.clone(), menu, move |s, pick, tx| match pick {
                "bookmark" => {
                    if let Some(entry_id) = bookmark {
                        live_mut(s).app.toggle_bookmark(index, entry_id);
                    }
                }
                "edit" | "rewind" if live(s).app.sessions[index].key() == owner => {
                    use caelum_core::application::HistoryAction;
                    crate::commands::history(
                        s,
                        index,
                        if pick == "edit" {
                            HistoryAction::Edit
                        } else {
                            HistoryAction::Rewind
                        },
                        entry,
                    );
                }
                "selection" => tx.copy(selected.unwrap_or_default()),
                "copy" => tx.copy(text.clone()),
                "reuse" if live(s).app.selected == Some(index) => {
                    let l = live_mut(s);
                    let draft = &mut l.drafts[index];
                    draft.set_caret(draft.text.len());
                    draft.insert(&if draft.text.is_empty() {
                        text
                    } else {
                        format!("\n\n{text}")
                    });
                    draft.focused = true;
                    crate::completion::changed(s, tx);
                }
                _ => {}
            });
        })
}

pub fn file(
    el: El,
    project: String,
    path: String,
    content: String,
    range: Option<(usize, usize)>,
    origin: String,
) -> El {
    el.on_secondary_press(move |s: &mut Workspace, at, _| {
        let owner = Draft::for_file(live(s), &project);
        let project = project.clone();
        let path = path.clone();
        let content = content.clone();
        let menu = Menu::new()
            .item(
                Item::new(
                    "copy",
                    if range.is_some() {
                        "Copy selection"
                    } else {
                        "Copy content"
                    },
                )
                .icon(&glyphs::COPY),
            )
            .item(Item::new("path", "Copy relative path"))
            .item(Item::new("full-path", "Copy full path"))
            .separator()
            .item(
                Item::new("attach", "Add to prompt")
                    .icon(&ui::FILE)
                    .enabled(owner.is_some()),
            )
            .item(
                Item::new("reveal", "Reveal in Finder")
                    .icon(&ui::FOLDER)
                    .enabled(caelum_core::remote::native::checkout_id(&project).is_none()),
            );
        show(s, at, origin.clone(), menu, move |s, pick, tx| match pick {
            "copy" => tx.copy(content.clone()),
            "path" => tx.copy(path.clone()),
            "full-path" => tx.copy(
                std::path::Path::new(live(s).app.checkout_directory(&project).as_ref())
                    .join(&path)
                    .to_string_lossy(),
            ),
            "attach" => {
                if let Some(draft) = owner {
                    draft.attach_snapshot(
                        live_mut(s),
                        &project,
                        Attachment::new(path, content, range, false),
                    );
                }
            }
            "reveal" => live_mut(s).app.task(Task::Reveal {
                project: project.clone(),
                path: path.clone(),
            }),
            _ => {}
        });
    })
}

pub fn link(s: &mut Workspace, index: usize, url: &str, at: PointerPress, _: &mut Tx) {
    let url = url.to_owned();
    let origin = live(s)
        .focus_key
        .clone()
        .unwrap_or_else(|| format!("live-draft-{index}"));
    let menu = Menu::new()
        .item(Item::new("open", "Open link").icon(&ui::EXTERNAL))
        .item(Item::new("copy", "Copy link address").icon(&glyphs::COPY));
    show(s, at, origin, menu, move |s, pick, tx| match pick {
        "open" => panels::open_link(s, index, &url, tx),
        "copy" => tx.copy(url),
        _ => {}
    });
}

pub fn pull_request(el: El, project: String, url: String) -> El {
    el.on_secondary_press(move |s: &mut Workspace, at, _| {
        let project = project.clone();
        let url = url.clone();
        let mut menu = Menu::new().item(Item::new("open", "Open pull request").icon(&ui::BRANCH));
        if live(s).can_split_review() {
            menu = menu.item(
                Item::new("split", "Open in split right")
                    .icon(crate::split::SplitOrientation::Vertical.icon())
                    .shortcut("⇧↵"),
            );
        }
        let menu = menu
            .item(Item::new("browser", "Open in browser").icon(&ui::EXTERNAL))
            .separator()
            .item(Item::new("copy", "Copy pull request URL").icon(&glyphs::COPY));
        show(
            s,
            at,
            crate::code_view::source_key(&url, "pull-request"),
            menu,
            move |s, pick, tx| match pick {
                "open" | "split" => {
                    crate::overview::open_pull_request(s, project, url, pick == "split", tx)
                }
                "browser" => {
                    let _ = tx.open_url(&url);
                }
                "copy" => tx.copy(url),
                _ => {}
            },
        );
    })
}

/// Wire the model and its menu together so editing from a menu uses the same
/// undo history, change notifications and paste route as typing in the field.
pub trait EditMenu {
    fn edit_menu(
        self,
        key: impl Into<String>,
        edit: impl Fn(&mut Workspace) -> Option<&mut TextEdit> + 'static,
    ) -> El;
    fn edit_menu_changed(
        self,
        key: impl Into<String>,
        edit: impl Fn(&mut Workspace) -> Option<&mut TextEdit> + 'static,
        changed: impl Fn(&mut Workspace, &mut Tx) + 'static,
    ) -> El;
}

impl EditMenu for El {
    fn edit_menu(
        self,
        key: impl Into<String>,
        edit: impl Fn(&mut Workspace) -> Option<&mut TextEdit> + 'static,
    ) -> El {
        self.edit_menu_changed(key, edit, |_, _| {})
    }

    fn edit_menu_changed(
        self,
        key: impl Into<String>,
        edit: impl Fn(&mut Workspace) -> Option<&mut TextEdit> + 'static,
        changed: impl Fn(&mut Workspace, &mut Tx) + 'static,
    ) -> El {
        let key = key.into();
        let edit = Rc::new(edit);
        let model = edit.clone();
        let changed = Rc::new(changed);
        let change = changed.clone();
        self.key(&key)
            .on_edit(move |s| model(s).expect("mounted editor"))
            .on_input_change(move |s, tx| change(s, tx))
            .on_secondary_press(move |s: &mut Workspace, at, _| {
                if s.live.is_none() {
                    return;
                }
                let Some(editor) = edit(s) else {
                    return;
                };
                let snapshot = editor.clone();
                let mut undo = editor.clone();
                undo.undo();
                let mut redo = editor.clone();
                redo.redo();
                let selected = !editor.selected().is_empty() && !editor.is_secure();
                let menu = Menu::new()
                    .item(
                        Item::new("undo", "Undo")
                            .shortcut("⌘Z")
                            .enabled(undo.text != editor.text),
                    )
                    .item(
                        Item::new("redo", "Redo")
                            .shortcut("⇧⌘Z")
                            .enabled(redo.text != editor.text),
                    )
                    .separator()
                    .item(Item::new("cut", "Cut").shortcut("⌘X").enabled(selected))
                    .item(Item::new("copy", "Copy").shortcut("⌘C").enabled(selected))
                    .item(Item::new("paste", "Paste").shortcut("⌘V"))
                    .separator()
                    .item(
                        Item::new("all", "Select all")
                            .shortcut("⌘A")
                            .enabled(!editor.text.is_empty()),
                    );
                let edit = edit.clone();
                let changed = changed.clone();
                let origin = key.clone();
                show(s, at, key.clone(), menu, move |s, pick, tx| {
                    let Some(editor) = edit(s) else {
                        return;
                    };
                    if editor.text != snapshot.text || editor.range() != snapshot.range() {
                        return;
                    }
                    editor.focused = true;
                    match pick {
                        "undo" => editor.undo(),
                        "redo" => editor.redo(),
                        "cut" => {
                            tx.copy(editor.selected());
                            editor.insert("");
                        }
                        "copy" => tx.copy(editor.selected()),
                        "paste" => {
                            let l = live_mut(s);
                            l.context.paste = Some((origin, Scope::of(l), false));
                            tx.wake_after(std::time::Duration::ZERO);
                            return;
                        }
                        "all" => editor.set_selection(0, editor.text.len()),
                        _ => {}
                    }
                    if editor.text != snapshot.text {
                        changed(s, tx);
                    }
                });
            })
    }
}
