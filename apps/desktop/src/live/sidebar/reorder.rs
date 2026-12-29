//! Project headings are sticky, and an expanded section can be many viewports tall.
//! Hit-test the headings as drawn instead of estimating a row pitch.
use std::{cell::Cell, rc::Rc, time::Duration};

use caelum_core::application::ProjectMove;
use rune::{Cursor, Drag, El, Phase, ScrollPos, Tx, el};
use rune_kit::Kit;

use super::{Feed, Item, group::Group, grouped, live_mut, search_query};
use crate::{Workspace, live::Live};

pub(super) struct Projects {
    headings: Vec<(Rc<str>, rune::Live<[f32; 4]>)>,
    viewport: rune::Live<[f32; 4]>,
    scroll: Cell<ScrollPos>,
}

pub(super) struct ProjectDrag {
    pub(super) order: Vec<String>,
    source: Rc<str>,
    landing: Option<(Rc<str>, bool)>,
}

impl ProjectDrag {
    pub(super) fn marker(&self, path: &str, k: &Kit) -> Option<(bool, El)> {
        let (target, after) = self.landing.as_ref()?;
        if target.as_ref() != path {
            return None;
        }
        let line = el()
            .key("project-drop-line")
            .h(2.)
            .radius(1.)
            .fill(k.c.text_accent)
            .pin(
                Some(4.),
                (!after).then_some(0.),
                Some(4.),
                after.then_some(0.),
            )
            .a11y_hidden();
        Some((*after, line))
    }
}

impl Projects {
    pub(super) fn new(items: &[Item]) -> Rc<Self> {
        Rc::new(Self {
            headings: items
                .iter()
                .filter_map(Item::project)
                .map(|p| (p.clone(), rune::Live::new([0.; 4])))
                .collect(),
            viewport: rune::Live::new([0.; 4]),
            scroll: Cell::default(),
        })
    }

    pub(super) fn viewport(self: Rc<Self>, list: El) -> El {
        list.drawn_rect_into(&self.viewport)
            .on_scroll_offset(move |pos| self.scroll.set(pos))
    }

    fn paths(&self) -> Vec<String> {
        self.headings
            .iter()
            .map(|(path, _)| path.to_string())
            .collect()
    }

    pub(super) fn heading(
        self: &Rc<Self>,
        l: &Live,
        mut title: El,
        index: usize,
        collapsed: bool,
        k: &Kit,
    ) -> El {
        let (path, rect) = &self.headings[index];
        let count = self.headings.len();
        if count > 1 {
            let groups = self.clone();
            let held = l
                .feed
                .project_drag
                .as_ref()
                .is_some_and(|d| d.source == *path);
            if held {
                title = title.fill(k.c.pressed);
            }
            title = title
                .drawn_rect_into(rect)
                .cursor(if held { Cursor::Grabbing } else { Cursor::Grab })
                .on_drag(move |s, d, tx| groups.drag(live_mut(s), index, d, tx));
        } else if l.app.preferences.project_order.is_empty() && !l.app.can_close_project(path) {
            return title;
        }
        if !collapsed {
            // Return menu focus to an open heading without adding a Tab stop.
            title = title.focusable(true).tab_index(-1);
        }
        let path = path.clone();
        title.on_secondary_press(move |s: &mut Workspace, at, _| {
            let origin = Group::Project(path.clone()).key();
            crate::context::project_group(s, at, origin, path.to_string(), index, count, step);
        })
    }

    fn drag(&self, l: &mut Live, from: usize, d: &Drag, tx: &mut Tx) {
        if d.cancelled() || d.phase == Phase::Down {
            l.feed.project_drag = None;
            return;
        }
        if d.dy.abs() < 4. && l.feed.project_drag.is_none() {
            return;
        }
        let [x, y] = d.window_point();
        let [left, top, width, height] = self.viewport.get();
        let bottom = top + height;
        let inside = (left..=left + width).contains(&x) && (top..=bottom).contains(&y);
        // Anywhere on another heading means before it going up, after it
        // going down. The rows in between are a single insertion slot.
        let to = self
            .headings
            .iter()
            .enumerate()
            .filter(|(i, (_, rect))| {
                let [_, y0, _, h] = rect.get();
                (*i < from && y >= y0 + h) || (*i > from && y >= y0)
            })
            .count();
        if d.phase == Phase::Up {
            l.feed.project_drag = None;
            if inside && from != to {
                move_to(l, self.paths(), from, to);
                let key = Group::Project(self.headings[from].0.clone()).key();
                if to < from {
                    // The target can be stuck thousands of rows from the
                    // start of its section. Land on the line we actually drew.
                    tx.scroll_key_to(key, self.headings[to].1.get()[1] - top);
                } else {
                    tx.scroll_into_view(key);
                }
            }
            return;
        }
        if inside {
            let pos = self.scroll.get();
            let delta = (y - bottom + 14.).max(0.) - (top + 14. - y).max(0.);
            let next = (pos.offset[1] + delta).clamp(0., pos.max[1]);
            if next != pos.offset[1] {
                tx.scroll_to_y("sidebar-scroll", next);
                tx.drag_repeat_after(Duration::from_millis(16));
            }
        }
        let landing = (inside && from != to).then(|| (self.headings[to].0.clone(), to > from));
        if let Some(drag) = &mut l.feed.project_drag {
            if drag.landing == landing {
                tx.live_only();
            }
            drag.landing = landing;
        } else {
            l.feed.project_drag = Some(ProjectDrag {
                order: self.paths(),
                source: self.headings[from].0.clone(),
                landing,
            });
        }
    }
}

pub(super) fn step(s: &mut Workspace, path: &str, dir: ProjectMove) {
    // Resolve the clicked identity again: a menu may outlive a change in activity.
    let l = live_mut(s);
    let feed = Feed::for_view(l);
    if !feed.by_project(&l.app, l.panels.archived) || !search_query(&l.panels).is_empty() {
        return;
    }
    let items = grouped(l, feed.ordered_rows(l), true);
    let paths: Vec<_> = items
        .iter()
        .filter_map(Item::project)
        .map(ToString::to_string)
        .collect();
    let Some(from) = paths.iter().position(|p| p == path) else {
        return;
    };
    let to = match dir {
        ProjectMove::Up if from > 0 => from - 1,
        ProjectMove::Down if from + 1 < paths.len() => from + 1,
        _ => return,
    };
    move_to(l, paths, from, to);
}

fn move_to(l: &mut Live, mut paths: Vec<String>, from: usize, to: usize) {
    let path = paths.remove(from);
    paths.insert(to, path);
    l.app.order_project_groups(&paths);
}
