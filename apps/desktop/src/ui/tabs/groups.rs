//! Project grouping state for the titlebar tab strip.
//!
//! When any project is pinned or has multiple open tabs, projects move to the
//! left rail and the tab strip shows the active project's tabs as a clean,
//! flat list. The rail and its switcher belong to Projects only.
use super::{Application, FeedSession, Open, TabItemStatus, TabReorder, status};
use std::{collections::HashMap, rc::Rc};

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
    projects: HashMap<Rc<str>, ProjectSlot>,
    order: Vec<Rc<str>>,
}

impl Open {
    // A VM tab already owns its link. Resolving the project shouldn't copy
    // the checkout and thread strings on every sort comparison.
    pub(super) fn project_group<'a>(&self, app: &'a Application) -> Option<&'a str> {
        match self {
            Self::Local { index, .. } => FeedSession::Local(*index).project_group(app),
            Self::Vm(link) => link
                .resolve(&app.remote.saved)
                .map(|(checkout, _)| app.group_path(&checkout.source.project)),
        }
    }
}

impl Groups {
    pub fn sync(&mut self, app: &Application, open: &mut [Open], active: Option<&FeedSession>) {
        let selected = active.and_then(|id| id.project_group(app));
        // Recheck the actual paths, not just the tab ids: a draft can attach
        // or move to another project without changing its slot.
        if self.matches_layout(app, open) {
            for (path, project) in &mut self.projects {
                project.active = selected == Some(path.as_ref());
            }
            return;
        }
        let pins = &app.preferences.pinned_projects;
        if !pins.is_empty() {
            open.sort_by_key(|tab| pin_rank(pins, tab.project_group(app)));
        }
        self.order.clear();
        self.projects.clear();
        for (index, tab) in open.iter().enumerate() {
            let Some(path) = tab.project_group(app) else {
                continue;
            };
            if let Some(project) = self.projects.get_mut(path) {
                project.len += 1;
                continue;
            }
            let active = selected == Some(path);
            let path = Rc::<str>::from(path);
            self.order.push(path.clone());
            self.projects.insert(
                path,
                ProjectSlot {
                    start: index,
                    len: 1,
                    active,
                },
            );
        }
        // Keep each project's tabs contiguous in `open` so shortcuts and
        // drag reordering stay grouped by project.
        let mut next = 0;
        while next < open.len() {
            let start = next;
            next += 1;
            let Some(path) = open[start].project_group(app) else {
                continue;
            };
            let group = self.projects.get_mut(path).unwrap();
            // Gathering an earlier group may also have moved a singleton.
            group.start = start;
            while next < start + group.len {
                let offset = open[next..]
                    .iter()
                    .position(|tab| tab.project_group(app) == Some(path))
                    .unwrap();
                open[next..=next + offset].rotate_right(1);
                next += 1;
            }
        }
    }

    fn matches_layout(&self, app: &Application, open: &[Open]) -> bool {
        let pins = &app.preferences.pinned_projects;
        let mut rank = 0;
        let mut matched = 0;
        for (i, tab) in open.iter().enumerate() {
            let Some(path) = tab.project_group(app) else {
                rank = usize::MAX;
                continue;
            };
            let Some(slot) = self.projects.get(path) else {
                return false;
            };
            if !(slot.start..slot.start + slot.len).contains(&i) {
                return false;
            }
            if !pins.is_empty() && slot.start == i {
                let next = pin_rank(pins, Some(path));
                if next < rank {
                    return false;
                }
                rank = next;
            }
            matched += 1;
        }
        // A removed tab or a slot converted to a chat leaves a hole.
        matched == self.projects.values().map(|p| p.len).sum::<usize>()
    }

    /// True when the titlebar should show the left project rail and scope the
    /// tab strip to the active project's threads.
    pub fn rail_active(&self, app: &Application) -> bool {
        !app.preferences.pinned_projects.is_empty()
            || self.projects.values().any(|p| p.len >= MIN_GROUP)
    }

    /// Ordered project paths to show on the left rail: pinned projects first,
    /// then any remaining projects with open tabs.
    pub fn rail_projects<'a>(&'a self, app: &'a Application) -> impl Iterator<Item = &'a str> {
        let pins = &app.preferences.pinned_projects;
        pins.iter().map(String::as_str).chain(
            self.order
                .iter()
                .map(AsRef::as_ref)
                .filter(|path| !pins.iter().any(|p| p == path)),
        )
    }

    // Clicking an inactive project jumps to its most recently visited tab.
    pub fn select(&self, path: &str, open: &[Open], recent: &[FeedSession]) -> Option<Open> {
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

    pub fn slots(
        &self,
        app: &Application,
        open: &[Open],
        visible: &[usize],
    ) -> impl IntoIterator<Item = Slot> {
        let rail = self.rail_active(app);
        visible.iter().filter_map(move |&index| {
            if rail
                && let Some(path) = open[index].project_group(app)
                && let Some(project) = self.projects.get(path)
            {
                return project.active.then_some(Slot {
                    index,
                    start: project.start,
                    len: project.len,
                    scoped: true,
                });
            }
            Some(Slot {
                index,
                start: index,
                len: 1,
                scoped: false,
            })
        })
    }

    pub fn project_slot(&self, path: &str) -> Option<(&Rc<str>, &ProjectSlot)> {
        self.projects.get_key_value(path)
    }
}

fn pin_rank(pins: &[String], path: Option<&str>) -> usize {
    path.and_then(|path| pins.iter().position(|p| p == path))
        .unwrap_or(usize::MAX)
}

#[derive(Clone, Copy)]
pub(super) struct ProjectSlot {
    pub start: usize,
    pub len: usize,
    pub active: bool,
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
    if from.start + from.len > open.len()
        || to.start + to.len > open.len()
        || open[from.index].id() != reorder.id
    {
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

#[test]
fn reuse_project_slots_only_while_membership_and_pin_order_match() {
    use caelum_core::application::{Provider, Scope};

    let mut app = Application::default();
    let mut tabs = ["/a", "/b", "/a"].map(|path| Open::Local {
        index: app.new_session(Scope {
            project: path.into(),
            provider: Provider::Codex,
        }),
        remote_id: None,
    });
    let mut groups = Groups::default();
    groups.sync(&app, &mut tabs, Some(&FeedSession::Local(0)));
    assert!(tabs[1].matches(&FeedSession::Local(2)));
    let first = groups.order[0].clone();
    groups.sync(&app, &mut tabs, Some(&FeedSession::Local(1)));
    assert!(Rc::ptr_eq(&first, &groups.order[0]));
    assert!(!groups.projects["/a"].active);
    assert!(groups.projects["/b"].active);

    app.preferences.pinned_projects = vec!["/empty".into(), "/b".into()];
    groups.sync(&app, &mut tabs, None);
    assert!(tabs[0].matches(&FeedSession::Local(1)));
    assert!(groups.rail_projects(&app).eq(["/empty", "/b", "/a"]));

    app.sessions[0].scope.project = "/b".into();
    groups.sync(&app, &mut tabs, None);
    assert_eq!(groups.projects["/b"].len, 2);
    app.sessions[0].unbound = true;
    groups.sync(&app, &mut tabs, None);
    assert_eq!(groups.projects["/b"].len, 1);
    groups.sync(&app, &mut tabs[..2], None);
    assert!(groups.project_slot("/a").is_none());
}
