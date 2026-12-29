//! Settings search over section names, controls and saved SSH hosts.
mod catalog;

use super::{Page, is_open, row_key};
use crate::{
    Workspace,
    live::{Live, live, live_mut},
    ui,
};
use rune::{El, Key, KeyEvent, Tx, col, icon, row, text};
use rune_kit::Kit;
use std::borrow::Cow;

#[derive(Clone, PartialEq)]
enum Target {
    Section,
    Machine(String, Option<String>),
    Row(&'static str),
    AppearanceAction(&'static str),
    Key {
        scroll: &'static str,
        focus: &'static str,
    },
}

// Dynamic targets can move or disappear while Settings is open.
#[derive(Clone, PartialEq)]
pub(crate) struct Cursor {
    page: Page,
    target: Target,
}

struct Hit {
    cursor: Cursor,
    title: Cow<'static, str>,
    detail: Cow<'static, str>,
    rank: (u8, usize),
}

fn selected(l: &Live, entries: &[Hit]) -> Option<usize> {
    match &l.panels.settings_search_cursor {
        Some(cursor) => entries.iter().position(|e| e.cursor == *cursor),
        None => (!entries.is_empty()).then_some(0),
    }
}

fn rank(page: Page, title: &str, category: Option<&str>, query: &str) -> (u8, usize) {
    let score = if title == query || category.is_some_and(|name| name.eq_ignore_ascii_case(query)) {
        0
    } else if title.starts_with(query) {
        1
    } else if title.contains(query) {
        2
    } else {
        3
    };
    (
        score,
        Page::ALL.iter().position(|p| *p == page).unwrap_or(0),
    )
}

fn matching_entries(l: &Live, query: &str) -> Vec<Hit> {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return Vec::new();
    }
    let mut entries = catalog::matches(l, &query);
    for hit in crate::remote::matching_ssh_machines(l, &query) {
        let machine = hit.machine;
        let endpoint = machine.display_address();
        let mut detail = if endpoint == machine.name {
            "SSH".into()
        } else {
            format!("SSH · {endpoint}")
        };
        if let Some(path) = hit
            .checkout
            .and_then(|id| l.app.remote.saved.checkouts.get(id))
            .and_then(|c| c.root.as_deref())
        {
            detail.push_str(" · ");
            detail.push_str(path);
        }
        entries.push(Hit {
            cursor: Cursor {
                page: Page::Remote,
                target: Target::Machine(hit.id.into(), hit.checkout.map(str::to_owned)),
            },
            title: Cow::Owned(machine.name.clone()),
            detail: Cow::Owned(detail),
            rank: rank(Page::Remote, &machine.name.to_lowercase(), None, &query),
        });
    }
    entries.sort_by_key(|entry| entry.rank);
    entries
}

fn choose_result(s: &mut Workspace, entry: &Hit, tx: &mut Tx) {
    let l = live_mut(s);
    let Cursor { page, target } = &entry.cursor;
    super::select_page(l, *page);
    if *page == Page::Remote && !matches!(target, Target::Machine(..)) {
        crate::remote::show_machine_list(l);
        if let Target::Key { focus, .. } = *target {
            if focus == "boat-api-key" {
                l.remote.changing_boat = true;
            }
            if matches!(focus, "boat-api-key" | "settings-create-vm") && !l.fixture {
                l.app.list_machines();
                l.schedule();
            }
        }
    }
    match *target {
        Target::Machine(ref id, ref checkout) => {
            if checkout.is_none() {
                tx.scroll_to_y("settings-scroll", 0.);
            }
            crate::remote::show_ssh_match(s, id, checkout.as_deref());
        }
        Target::Section => {
            tx.scroll_to_y("settings-scroll", 0.0);
            tx.focus_when_shown(page.key(), true);
        }
        Target::Row(focus) => {
            tx.scroll_center_in("settings-scroll", row_key(&entry.title));
            tx.focus_when_shown(focus, true);
        }
        Target::AppearanceAction(focus) => {
            l.panels.settings_menu = Some("appearance-actions".into());
            tx.scroll_to_y("settings-scroll", 0.0);
            tx.focus_when_shown(focus, true);
        }
        Target::Key { scroll, focus } => {
            tx.scroll_center_in("settings-scroll", scroll);
            tx.focus_when_shown(focus, true);
        }
    }
}

pub(super) fn results(s: &Workspace, k: &Kit, query: &str) -> El {
    let l = live(s);
    let entries = matching_entries(l, query);
    if entries.is_empty() {
        return col()
            .w_full()
            .py(12.0)
            .child(ui::caption("No matching settings", k));
    }
    let cursor = selected(l, &entries);
    let mut list = col()
        .w_full()
        .gap(2.0)
        .role("list")
        .label("Settings search results")
        .focus_group()
        .key("settings-results");
    for (index, entry) in entries.into_iter().enumerate() {
        let page = entry.cursor.page;
        let selected = Some(index) == cursor;
        list = list.child(
            k.interactive(
                row()
                    .w_full()
                    .min_h(46.0)
                    .px(10.0)
                    .py(6.0)
                    .gap(10.0)
                    .center_y()
                    .radius(6.0)
                    .fill(if selected {
                        k.c.hover
                    } else {
                        rune::Color::TRANSPARENT
                    })
                    .child(icon(page.glyph(), 14.0).color(k.c.icon_muted))
                    .child(
                        col()
                            .grow(1.0)
                            .min_w(0.0)
                            .gap(1.0)
                            .child(
                                text(entry.title.as_ref())
                                    .font(k.ty.ui_medium)
                                    .color(k.c.text_base)
                                    .help_when_truncated(entry.title.as_ref())
                                    .truncate(),
                            )
                            .child(
                                ui::caption(entry.detail.as_ref(), k)
                                    .truncate_middle()
                                    .help_when_truncated(entry.detail.as_ref()),
                            ),
                    ),
            )
            .role("button")
            .label(if entry.cursor.target == Target::Section {
                entry.title.to_string()
            } else {
                format!("{} in {}", entry.title, page.label())
            })
            .description(entry.detail.as_ref())
            .focusable(true)
            .focus_selected(selected)
            .focus_ring(1.5, 0.0, k.c.border_focus)
            .on_press(move |s: &mut Workspace, tx: &mut Tx| choose_result(s, &entry, tx))
            .key(format!("settings-result-{index}")),
        );
    }
    list
}

pub(super) fn input_key(s: &mut Workspace, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let l = live(s);
    let query = l.panels.settings_search.text.trim();
    if query.is_empty() {
        return ev.key == Key::Escape && crate::on_key(s, ev, tx);
    }
    if ev.key == Key::Escape {
        let l = live_mut(s);
        l.panels.settings_search.clear();
        l.panels.settings_search_cursor = None;
        return true;
    }
    if !matches!(ev.key, Key::Up | Key::Down | Key::Enter) {
        return false;
    }
    let entries = matching_entries(l, query);
    if entries.is_empty() {
        return false;
    }
    let current = selected(l, &entries);
    match ev.key {
        Key::Down | Key::Up => {
            let next = if ev.key == Key::Down {
                current.map_or(0, |i| (i + 1) % entries.len())
            } else {
                (current.unwrap_or(0) + entries.len() - 1) % entries.len()
            };
            live_mut(s).panels.settings_search_cursor = Some(entries[next].cursor.clone());
            tx.scroll_center_in_instant("settings-scroll", format!("settings-result-{next}"));
            true
        }
        Key::Enter => {
            if let Some(i) = current
                && !tx.key_repeat()
            {
                choose_result(s, &entries[i], tx);
            }
            true
        }
        _ => false,
    }
}

pub(crate) fn key(s: &mut Workspace, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if !is_open(s) || !ev.is_command('f') {
        return false;
    }
    live_mut(s).panels.settings_search.focused = true;
    tx.focus_when_shown("settings-search", true);
    tx.select_all_text("settings-search");
    true
}
