use std::{collections::HashMap, ops::Range, rc::Rc};

use caelum_core::application::FeedSession;
use rune::{El, col};
use rune_kit::Kit;

use super::{Item, group, live, live_mut, reorder, row, session, vm};
use crate::{Workspace, live::Live, ui};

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

    pub(super) fn update<'a>(
        &mut self,
        section: Option<group::Group>,
        rows: impl Iterator<Item = &'a FeedSession> + Clone,
    ) {
        let flat = section.is_none();
        if !flat {
            self.0.remove(&None);
        } else if self.0.len() > 1 || !self.0.contains_key(&None) {
            self.0.clear();
        }
        let window = self.0.entry(section).or_default();
        window.shown |= flat;
        if !window.rows.iter().eq(rows.clone()) {
            window.rows.clear();
            window.rows.extend(rows.cloned());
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

pub(super) fn flat(k: &Kit, items: Rc<Vec<Item>>, scoped: bool, switcher: Option<&str>) -> El {
    let mut root = list();
    if !scoped && !matches!(items.first(), Some(Item::Header { .. })) {
        root = root.focus_follows();
    }
    window(root, k, &items, 0..items.len(), None, scoped, switcher)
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
        folded,
    }) = items.get(i)
    {
        let collapsed = folded.is_some();
        let rows = items.clone();
        let owner = group.clone();
        let mut heading = group::header(l, group, *count, folded.as_deref(), current, k)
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
                    .fill(k.c.surface_weak)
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
            let indent = if matches!(group, group::Group::Project(_)) {
                16.
            } else {
                0.
            };
            section = section.child(window(
                col().w_full().pl(indent),
                k,
                &items,
                i..end,
                Some(group.clone()),
                false,
                None,
            ));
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
    switcher: Option<&str>,
) -> El {
    let keys = items.clone();
    let builders = items.clone();
    let visible = items.clone();
    let start = range.start;
    let grouped = matches!(items.first(), Some(Item::Header { .. }));
    let projects = matches!(section, Some(group::Group::Project(_)));
    let switcher = switcher.map(str::to_owned);
    let kit = k.clone();
    // Virtual rows retain measured heights, but not margins, when unmounted.
    // Keep spacing on the stack so scrolling past wrapped rows stays stable.
    root.gap(row::GAP)
        .pb(row::GAP)
        .growth(rune::GrowthSpec::default())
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
                        folded,
                    } => group::header(live(s), group, *count, folded.as_deref(), None, &kit),
                    Item::Thread(FeedSession::Local(index)) => {
                        session::view(s, &kit, *index, i, &builders, projects, switcher.as_deref())
                    }
                    Item::Thread(FeedSession::Vm(link)) => vm::view(
                        s,
                        &kit,
                        link,
                        i,
                        builders.len(),
                        projects,
                        switcher.as_deref(),
                    ),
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
                            ui::tonal_fill(&kit)
                        } else {
                            rune::Color::TRANSPARENT
                        })
                    } else {
                        item
                    };
                    let target = target.clone();
                    return item.focus_selected(chosen).on_press(
                        move |s: &mut Workspace, tx: &mut rune::Tx| {
                            crate::commands::sessions::choose(s, &target, tx)
                        },
                    );
                }
                let l = live(s);
                if l.panels.sessions.focused
                    && let Some(cursor) = &l.feed.search_cursor
                {
                    let chosen = builders[i].thread() == Some(cursor);
                    return item.focus_selected(chosen).fill(if chosen {
                        ui::tonal_fill(&kit)
                    } else {
                        rune::Color::TRANSPARENT
                    });
                }
                item
            },
        )
        // Keep the next arrow step mounted in both flat and grouped feeds.
        .virtual_overscan(0.2, 0.1)
        .virtual_rows_version(&items[range])
        .on_visible_rows(move |s: &mut Workspace, range| {
            let rows = range.filter_map(|i| visible.get(start + i).and_then(Item::thread));
            live_mut(s).feed.visible.update(section.clone(), rows);
            false
        })
}

#[test]
fn unchanged_visible_ranges_reuse_vm_ids_and_switching_lists_drops_old_rows() {
    let mut visible = Visible::default();
    let vm = FeedSession::Vm(caelum_core::remote::VmLink {
        checkout: "remote".into(),
        thread: "thread".into(),
    });
    let rows = [vm, FeedSession::Local(1)];
    let thread_ptr = |visible: &Visible| match visible.rows().next().unwrap() {
        FeedSession::Vm(link) => link.thread.as_ptr(),
        _ => panic!("expected VM row"),
    };
    visible.update(None, rows.iter());
    let original = thread_ptr(&visible);
    visible.update(None, rows.iter());
    assert_eq!(original, thread_ptr(&visible));
    let section = group::Group::Project("/project".into());
    visible.show(section.clone(), true);
    visible.update(Some(section.clone()), rows[1..].iter());
    assert!(visible.rows().eq(&rows[1..]));
    visible.fold(&section);
    assert!(visible.rows().next().is_none());
    visible.update(None, rows.iter());
    assert!(visible.rows().eq(&rows));
}
