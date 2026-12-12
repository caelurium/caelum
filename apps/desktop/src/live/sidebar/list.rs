use std::{collections::HashMap, ops::Range, rc::Rc};

use caelum_core::application::FeedSession;
use rune::{El, col, el};
use rune_kit::Kit;

use super::{Item, group, live, live_mut, reorder, row, session, vm};
use crate::{Workspace, live::Live};

// Rune reports a range within each virtual list even when its entire
// section is offscreen. The sticky heading tells us which lists are in view.
#[derive(Default)]
struct Window {
    shown: bool,
    rows: Vec<FeedSession>,
}

#[derive(Default)]
pub(super) struct Visible(HashMap<Option<group::Group>, Window>);

impl Visible {
    pub(super) fn rows(&self) -> impl Iterator<Item = &FeedSession> {
        self.0.values().filter(|w| w.shown).flat_map(|w| &w.rows)
    }

    pub(super) fn retain(&mut self, rows: &[FeedSession]) {
        for window in self.0.values_mut() {
            window.rows.retain(|row| rows.contains(row));
        }
    }

    pub(super) fn fold(&mut self, group: &group::Group) {
        if let Some(window) = self.0.get_mut(&Some(group.clone())) {
            window.rows.clear();
        }
    }

    fn show(&mut self, group: group::Group, shown: bool) {
        self.0.entry(Some(group)).or_default().shown = shown;
    }

    pub(super) fn update(&mut self, section: Option<group::Group>, rows: Vec<FeedSession>) {
        if section.is_none() {
            self.0.clear();
            self.0.insert(None, Window { shown: true, rows });
        } else {
            self.0.remove(&None);
            self.0.entry(section).or_default().rows = rows;
        }
    }
}

fn list() -> El {
    col()
        .w_full()
        .key("sidebar-list")
        .role("list")
        .label("Threads")
        .focus_group()
}

pub(super) fn flat(k: &Kit, items: Rc<Vec<Item>>, scoped: bool) -> El {
    let mut root = list();
    if !scoped && !matches!(items.first(), Some(Item::Header { .. })) {
        root = root.focus_follows();
    }
    window(root, k, &items, 0..items.len(), None, scoped)
}

pub(super) fn threads(
    l: &Live,
    k: &Kit,
    items: Rc<Vec<Item>>,
    order: &Rc<reorder::Projects>,
    current: Option<&str>,
) -> El {
    // A sticky header needs a parent as tall as its section. Window the
    // sessions inside each section, keeping one order for arrow navigation.
    let mut root = list().gap(4.);
    let mut i = 0;
    let mut project = 0;
    while let Some(Item::Header {
        group,
        count,
        resume,
    }) = items.get(i)
    {
        let collapsed = resume.is_some();
        let rows = items.clone();
        let owner = group.clone();
        let mut heading = group::header(l, group, *count, collapsed, current, k)
            .on_key_preview(move |s, ev, tx| group::on_key(s, ev, tx, &rows, i));
        let mut tail = None;
        if let group::Group::Project(path) = group {
            heading = order.heading(l, heading, project, collapsed, k);
            if let Some(drag) = &l.feed.project_drag
                && let Some((after, line)) = drag.marker(path, k)
            {
                // Sticky headings paint above the section and its overlays.
                if after && !collapsed {
                    tail = Some(line.sticky_bottom(0.));
                } else {
                    heading = heading.child(line);
                }
            }
            project += 1;
        }
        let mut section = col()
            .w_full()
            .key(format!("section-{}", group.key()))
            .child(
                col()
                    .w_full()
                    .fill(k.c.bg_deep)
                    .sticky_top(0.)
                    .on_visible(move |s: &mut Workspace, visible, tx| {
                        live_mut(s).feed.visible.show(owner.clone(), visible);
                        tx.live_only();
                    })
                    .child(heading),
            );
        i += 1;
        if !collapsed {
            let end = i + count;
            let children = window(
                // Each section has its own buffer. For these fixed-height rows
                // a quarter viewport is enough to prefetch the next arrow step.
                col().w_full().virtual_overscan(0.25, 0.1),
                k,
                &items,
                i..end,
                Some(group.clone()),
                false,
            );
            section = section.child(if let group::Group::Project(_) = group {
                let active = group.current(current);
                col()
                    .w_full()
                    .pl(20.)
                    .child(
                        el().w(1.)
                            .fill(if active {
                                k.c.border_strong
                            } else {
                                k.c.border_base
                            })
                            .pin(Some(14.), Some(2.), None, Some(5.))
                            .a11y_hidden(),
                    )
                    .child(children)
            } else {
                children
            });
            i = end;
        }
        root = root.child(section.children(tail));
    }
    root
}

fn window(
    root: El,
    k: &Kit,
    items: &Rc<Vec<Item>>,
    range: Range<usize>,
    section: Option<group::Group>,
    scoped: bool,
) -> El {
    let keys = items.clone();
    let builders = items.clone();
    let visible = items.clone();
    let start = range.start;
    let grouped = matches!(items.first(), Some(Item::Header { .. }));
    let projects = matches!(section, Some(group::Group::Project(_)));
    let kit = k.clone();
    root.growth(rune::GrowthSpec::default())
        .virtual_rows(
            range.len(),
            row::HEIGHT,
            move |_: &Workspace, i| group::key(&keys[start + i], scoped).into(),
            move |s: &Workspace, offset| {
                let i = start + offset;
                let item = match &builders[i] {
                    Item::Header {
                        group,
                        count,
                        resume,
                    } => group::header(live(s), group, *count, resume.is_some(), None, &kit),
                    Item::Thread(FeedSession::Local(index)) => {
                        session::view(s, &kit, *index, i, builders.len(), projects)
                    }
                    Item::Thread(FeedSession::Vm(link)) => {
                        vm::view(s, &kit, link, i, builders.len(), projects)
                    }
                };
                if grouped {
                    let rows = builders.clone();
                    return item
                        .on_key_preview(move |s, ev, tx| group::on_key(s, ev, tx, &rows, i));
                }
                if let Some(target) = builders[i].thread().filter(|_| scoped) {
                    let l = live(s);
                    let Some(filter) = &l.commands.sessions else {
                        return item;
                    };
                    if !filter.can_switch(l) || !target.can_open(&l.app) {
                        return item.disabled(true).focusable(false);
                    }
                    let chosen = filter.cursor.as_ref() == Some(target);
                    let item = if filter.cursor.is_some() {
                        item.fill(if chosen {
                            kit.c.hover
                        } else {
                            rune::Color::TRANSPARENT
                        })
                    } else {
                        item
                    };
                    let target = target.clone();
                    return item.focus_selected(chosen).on_press_tx(move |s, tx| {
                        crate::commands::sessions::choose(s, &target, tx)
                    });
                }
                let l = live(s);
                if l.panels.sessions.focused
                    && let Some(cursor) = &l.feed.search_cursor
                {
                    let chosen = builders[i].thread() == Some(cursor);
                    return item.focus_selected(chosen).fill(if chosen {
                        kit.c.hover
                    } else {
                        rune::Color::TRANSPARENT
                    });
                }
                item
            },
        )
        .virtual_rows_version(&items[range])
        .on_visible_rows(move |s: &mut Workspace, range| {
            let rows = range
                .filter_map(|i| visible.get(start + i).and_then(Item::thread).cloned())
                .collect();
            live_mut(s).feed.visible.update(section.clone(), rows);
            false
        })
}
