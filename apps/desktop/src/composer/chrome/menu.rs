//! Keep short menus direct. When choices overflow, search above the scrolling list.
use super::{Draft, Item, Kind, Menu, actions, close, targets};
use crate::{
    Workspace,
    live::{live, live_mut},
    ui,
};
use rune::{El, Key, KeyEvent, ScrollSpec, Tx, col, row};
use rune_kit::{Kit, Placement, ScrollBar};
use std::{ops::Range, rc::Rc};

const SEARCH: &str = "composer-menu-search";
const SCROLL: &str = "composer-menu-scroll";

struct Choices {
    owner: Draft,
    kind: Kind,
    items: Vec<Item>,
    active: Option<usize>,
}

impl Choices {
    fn rows(self: &Rc<Self>, range: Range<usize>, k: &Kit) -> El {
        let keys = self.clone();
        let list = self.clone();
        let kit = k.clone();
        let start = range.start;
        col()
            .w_full()
            .growth(rune::GrowthSpec::default())
            .role("list")
            .virtual_rows(
                range.len(),
                self.items[start].height(),
                move |_: &Workspace, i| keys.items[start + i].key.clone().into(),
                move |_: &Workspace, i| {
                    let actions = list.clone();
                    let index = start + i;
                    let active = list.active.map(|i| list.items[i].key.as_str());
                    list.items[index]
                        .view(active, &kit)
                        .on_press_tx(move |s, tx| {
                            actions.items[index].activate(s, tx, &actions.owner, actions.kind)
                        })
                },
            )
    }

    fn key(&self, s: &mut Workspace, ev: &KeyEvent, tx: &mut Tx) -> bool {
        let n = self.items.len();
        let next = match ev.key {
            Key::Enter => {
                if let Some(i) = self.active
                    && !tx.key_repeat()
                {
                    self.items[i].activate(s, tx, &self.owner, self.kind);
                }
                return true;
            }
            Key::Down => (1..=n)
                .map(|offset| (self.active.unwrap_or(n.saturating_sub(1)) + offset) % n)
                .find(|&i| self.items[i].enabled),
            Key::Up => (1..=n)
                .map(|offset| (self.active.unwrap_or(0) + n - offset) % n)
                .find(|&i| self.items[i].enabled),
            _ => return false,
        };
        if let Some(i) = next
            && let Some(menu) = &mut live_mut(s).composer.menu
        {
            let key = &self.items[i].key;
            menu.active = Some(key.clone());
            tx.scroll_center_in_instant(SCROLL, key);
        }
        true
    }

    fn search(self: &Rc<Self>, menu: &Menu, k: &Kit) -> El {
        let choices = self.clone();
        let label = match menu.kind {
            Kind::Templates => "Search templates",
            _ => "Search machines, branches, worktrees",
        };
        let input = ui::picker::input(&menu.query, label, &format!("{label}…"), k)
            .autofocus()
            .on_input_key(move |s, ev, tx| choices.key(s, ev, tx));
        ui::picker::filter(
            input,
            SEARCH,
            &menu.query,
            |s| Some(&mut live_mut(s).composer.menu.as_mut()?.query),
            reset,
            k,
        )
    }
}

fn reset(s: &mut Workspace, tx: &mut Tx) {
    if let Some(menu) = &mut live_mut(s).composer.menu {
        menu.active = None;
        tx.scroll_to_y(SCROLL, 0.);
    }
}

fn empty<'a>(s: &'a Workspace, menu: &Menu) -> &'a str {
    if !menu.query.text.trim().is_empty() {
        return if menu.kind == Kind::Templates {
            "No matching templates"
        } else {
            "No matching targets"
        };
    }
    if menu.kind != Kind::Templates {
        return "No choices available.";
    }
    match &live(s).app.templates {
        caelum_core::templates::Catalog::Loading { .. } => "Loading templates…",
        caelum_core::templates::Catalog::Failed { error, .. } => error,
        _ => "No prompt templates available.",
    }
}

pub(super) fn popup(s: &Workspace, k: &Kit, draft: &Draft, layers: &mut Vec<El>) {
    let Some(menu) = live(s).composer.menu.as_ref().filter(|m| &m.owner == draft) else {
        return;
    };
    let kind = menu.kind;
    let target = kind == Kind::Target;
    let anchor = kind.anchor();
    let window = rune::memo::window_layout("shell").unwrap_or([0., 0., 800., 620.]);
    let room = rune::memo::window_layout(anchor).map_or(300., |r| {
        (r[1] - window[1]).max(window[1] + window[3] - r[1] - r[3])
    });
    let limit = if target {
        (room - 26.).clamp(46., 344.)
    } else {
        (room - 62.).clamp(46., 276.)
    };
    let (mut items, mut branches) = if target {
        (targets::machines(s, draft), targets::branches(s, draft))
    } else {
        (actions::items(s, draft, kind), Vec::new())
    };
    // Measure before filtering so neither the search field nor the pointer target moves.
    let mut height = items.iter().chain(&branches).map(Item::height).sum::<f32>();
    if target {
        height += if branches.is_empty() { 26. } else { 57. };
    }
    let search = matches!(kind, Kind::Target | Kind::Templates)
        && (height > limit || !menu.query.text.is_empty());
    let query = menu.query.text.trim().to_lowercase();
    if !query.is_empty() {
        let matches = |item: &Item| {
            let text = format!("{} {}", item.name, item.detail).to_lowercase();
            query.split_whitespace().all(|word| text.contains(word))
        };
        items.retain(matches);
        branches.retain(matches);
    }
    let split = items.len();
    items.extend(branches);
    // Follow the key across late Git refreshes. Never activate a replacement at the old index.
    let active = match &menu.active {
        Some(key) => items
            .iter()
            .position(|item| item.enabled && item.key == *key),
        None if !query.is_empty() => items.iter().position(|item| item.enabled),
        _ => None,
    };
    let count = items.len();
    let list = Rc::new(Choices {
        owner: draft.clone(),
        kind,
        items,
        active,
    });
    let heading = |label| {
        row()
            .w_full()
            .h(26.)
            .px(10.)
            .center_y()
            .child(ui::caption(label, k))
    };
    let mut rows = col().w_full();
    if split > 0 {
        rows = rows
            .children(target.then(|| heading("Machine")))
            .child(list.rows(0..split, k));
    }
    if count > split {
        rows = rows
            .children((split > 0).then(|| ui::divider(k).mt(4.)))
            .child(heading("Branches & worktrees"))
            .child(list.rows(split..count, k));
    }
    if count == 0 {
        rows = rows.child(ui::caption(empty(s, menu), k).role("status").padding(8.));
    }
    let mut body = col().w((window[2] - 16.).clamp(1., 308.)).gap(4.);
    if search {
        body = body.child(list.search(menu, k)).child(ui::divider(k));
    } else if !target {
        body = body.child(ui::popup_header(kind.label(), None, None, k));
    }
    let body = if count == 0 && !search {
        body.child(rows)
    } else {
        body.child(
            col()
                .key(SCROLL)
                .w_full()
                .h(if search {
                    (limit - 41.).max(46.)
                } else {
                    height.min(limit)
                })
                .focus_group()
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .child(rows)
                .scroll_bar(k),
        )
    };
    ui::popup(
        "composer-context-menu",
        anchor,
        body.role("menu").label(kind.label()),
        Placement::TopStart,
        close,
        k,
        layers,
    );
}
