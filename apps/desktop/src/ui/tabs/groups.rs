//! Project grouping state for the titlebar tab strip.
//!
//! When any project is pinned or has multiple open tabs, projects move to the
//! left rail and the tab strip shows the active project's tabs as a clean,
//! flat list. Shortcuts, closing and saved tabs always address `tabs.open` in
//! order.
use super::{Application, FeedSession, Open, TabItemStatus, TabReorder, status};
use std::collections::HashMap;

const MIN_GROUP: usize = 2;

pub(super) fn strip_kit(k: &rune_kit::Kit, single: bool, translucent: bool) -> rune_kit::Kit {
    let mut strip = k.clone();
    // Rune paints the strip background under every close/status mark. Let
    // the individual tab surfaces show through when window chrome is translucent.
    if translucent {
        let ground = k.c.surface_weak;
        strip.c.bg_deep = rune::Color::TRANSPARENT;
        strip.c.hover = rune_kit::over(k.c.hover, ground);
        strip.c.pressed = rune_kit::over(k.c.pressed, ground);
    }
    // Keep the tab selected for keyboard navigation without a resting selection pill.
    if single {
        strip.c.pressed = rune::Color::TRANSPARENT;
    }
    strip
}
#[derive(Default)]
pub(super) struct Groups {
    projects: HashMap<String, Project>,
    order: Vec<String>,
    selected: Option<FeedSession>,
}

struct Project {
    start: usize,
    len: usize,
    active: bool,
    pinned: bool,
}

impl Groups {
    pub fn sync(&mut self, app: &Application, open: &mut [Open], active: Option<&FeedSession>) {
        let pins = &app.preferences.pinned_projects;
        if !pins.is_empty() {
            open.sort_by_key(|tab| {
                tab.feed()
                    .project_group(app)
                    .and_then(|path| pins.iter().position(|p| p == path))
                    .unwrap_or(usize::MAX)
            });
        }
        let selected = active.and_then(|id| id.project_group(app));
        let mut projects = HashMap::new();
        let mut order = Vec::new();
        for (index, tab) in open.iter().enumerate() {
            let Some(path) = tab.feed().project_group(app) else {
                continue;
            };
            let project = projects.entry(path).or_insert_with(|| {
                order.push(path.to_owned());
                Project {
                    start: index,
                    len: 0,
                    active: selected == Some(path),
                    pinned: pins.iter().any(|p| p == path),
                }
            });
            project.len += 1;
        }
        // Keep each project's tabs contiguous in `open` so shortcuts and
        // drag reordering stay grouped by project.
        let mut next = 0;
        while next < open.len() {
            let start = next;
            next += 1;
            let Some(path) = open[start].feed().project_group(app) else {
                continue;
            };
            let group = projects.get_mut(path).unwrap();
            if group.len < MIN_GROUP {
                continue;
            }
            group.start = start;
            while next < start + group.len {
                let offset = open[next..]
                    .iter()
                    .position(|tab| tab.feed().project_group(app) == Some(path))
                    .unwrap();
                open[next..=next + offset].rotate_right(1);
                next += 1;
            }
        }
        self.selected = active.cloned();
        self.order = order;
        self.projects = projects
            .into_iter()
            .map(|(path, p)| (path.to_owned(), p))
            .collect();
    }

    /// True when the titlebar should show the left project rail and scope the
    /// tab strip to the active project's threads.
    pub fn rail_active(&self, app: &Application) -> bool {
        !app.preferences.pinned_projects.is_empty()
            || self.projects.values().any(|p| p.len >= MIN_GROUP)
    }

    /// Ordered project paths to show on the left rail: pinned projects first,
    /// then any remaining projects with open tabs.
    pub fn rail_projects(&self, app: &Application) -> Vec<String> {
        let mut list = app.preferences.pinned_projects.clone();
        for path in &self.order {
            if !list.iter().any(|p| p == path) {
                list.push(path.clone());
            }
        }
        list
    }

    // Clicking an inactive project jumps to its most recently visited tab.
    pub fn select(&mut self, path: &str, open: &[Open], recent: &[FeedSession]) -> Option<Open> {
        let project = self.projects.get(path)?;
        if project.active {
            return None;
        }
        let tabs = open.get(project.start..project.start + project.len)?;
        recent
            .iter()
            .rev()
            .find_map(|id| tabs.iter().find(|tab| tab.matches(id)))
            .or_else(|| tabs.first())
            .cloned()
    }

    pub fn slots(&self, app: &Application, open: &[Open], chats: bool) -> Vec<Slot> {
        let rail = self.rail_active(app);
        let mut slots = Vec::new();
        for (index, tab) in open.iter().enumerate() {
            let group = tab.feed().project_group(app);
            if group.is_none() && !chats {
                continue;
            }
            if rail
                && let Some(path) = group
                && let Some(project) = self.projects.get(path)
            {
                if !project.active {
                    continue;
                }
                slots.push(Slot {
                    index,
                    start: project.start,
                    len: project.len,
                    scoped: true,
                });
                continue;
            }
            slots.push(Slot {
                index,
                start: index,
                len: 1,
                scoped: false,
            });
        }
        slots
    }

    pub fn project_slot(&self, path: &str) -> Option<ProjectSlot> {
        let p = self.projects.get(path)?;
        Some(ProjectSlot {
            start: p.start,
            len: p.len,
            active: p.active,
            pinned: p.pinned,
        })
    }
}

#[derive(Clone, Copy)]
pub(super) struct ProjectSlot {
    pub start: usize,
    pub len: usize,
    pub active: bool,
    #[allow(dead_code)]
    pub pinned: bool,
}

#[derive(Clone, Copy)]
pub(super) struct Slot {
    pub index: usize,
    start: usize,
    pub len: usize,
    /// True when this tab belongs to the active project shown on the rail.
    pub scoped: bool,
}

impl Slot {
    pub fn represents(self, index: usize) -> bool {
        self.index == index
    }
}

pub(super) fn summary(l: &crate::live::Live, slot: ProjectSlot) -> Option<TabItemStatus> {
    l.tabs.open[slot.start..slot.start + slot.len]
        .iter()
        .filter_map(|tab| status(&l.app, tab, false))
        .max_by_key(|s| match s {
            TabItemStatus::Attention => 4,
            TabItemStatus::Failed => 3,
            TabItemStatus::Busy => 2,
            TabItemStatus::Unread => 1,
            TabItemStatus::Saved => 0,
        })
}

pub(super) fn reorder(open: &mut [Open], slots: &[Slot], reorder: TabReorder) {
    let (Some(from), Some(to)) = (slots.get(reorder.from), slots.get(reorder.to)) else {
        return;
    };
    if from.start + from.len > open.len() || to.start + to.len > open.len() {
        return;
    }
    if from.start == to.start {
        let (a, b) = (from.index, to.index);
        if a < b {
            open[a..=b].rotate_left(1)
        } else {
            open[b..=a].rotate_right(1)
        }
    } else if from.start < to.start {
        open[from.start..to.start + to.len].rotate_left(from.len);
    } else {
        open[to.start..from.start + from.len].rotate_right(from.len);
    }
}
