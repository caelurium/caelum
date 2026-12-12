use super::{Feed, live, live_mut, row as thread_row};
use crate::{Workspace, live::Live, ui};
use caelum_core::application::{FeedSession, SessionScope, Workspace as Application};
use rune::{El, Key, KeyEvent, TextStyle, Tx, el, icon, row, text};
use rune_kit::Kit;
use std::collections::{HashMap, HashSet};

const DAY_MS: u64 = 86_400_000;
pub(super) const PROJECT_HEIGHT: f32 = 32.;
/// Sessions active within the last hour stay in Recent; older activity falls to
/// the calendar groups, so a session appears in exactly one group.
const RECENT_MS: u64 = 3_600_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Temporal {
    Pinned,
    Recent,
    Today,
    Yesterday,
    Earlier,
    Archived,
}

impl Temporal {
    pub(super) const ALL: [Self; 6] = [
        Self::Pinned,
        Self::Recent,
        Self::Today,
        Self::Yesterday,
        Self::Earlier,
        Self::Archived,
    ];

    pub(super) const fn index(self) -> usize {
        match self {
            Self::Pinned => 0,
            Self::Recent => 1,
            Self::Today => 2,
            Self::Yesterday => 3,
            Self::Earlier => 4,
            Self::Archived => 5,
        }
    }

    pub(super) const fn slug(self) -> &'static str {
        match self {
            Self::Pinned => "pinned",
            Self::Recent => "recent",
            Self::Today => "today",
            Self::Yesterday => "yesterday",
            Self::Earlier => "earlier",
            Self::Archived => "archived",
        }
    }

    const fn title(self) -> &'static str {
        match self {
            Self::Pinned => "Pinned",
            Self::Recent => "Recent",
            Self::Today => "Today",
            Self::Yesterday => "Yesterday",
            Self::Earlier => "Earlier",
            Self::Archived => "Archived",
        }
    }
}

#[derive(Clone, Debug, Hash, PartialEq, Eq)]
pub(super) enum Group {
    Time(Temporal),
    Project(String),
}

impl Group {
    pub(super) fn current(&self, project: Option<&str>) -> bool {
        matches!(self, Self::Project(path) if path == project.unwrap_or_default())
    }

    pub(super) fn key(&self) -> String {
        match self {
            Self::Time(time) => format!("thread-group-{}", time.slug()),
            Self::Project(path) => format!("thread-group-project-{path}"),
        }
    }
}

impl Feed {
    pub(super) fn by_project(&self, app: &Application, archived: bool) -> bool {
        if archived
            || !matches!(
                self,
                Self::Workspace {
                    scope: SessionScope::AllProjects,
                    ..
                }
            )
        {
            return false;
        }
        // General and standalone SSH checkouts can be the second group even
        // when the switcher has just one local project.
        let local = app.projects.iter().map(|p| app.group_path(&p.path));
        let others = app.sessions.iter().filter_map(|session| {
            if session.pinned || session.archived() || session.forgotten() {
                return None;
            }
            if session.unbound {
                return Some("");
            }
            let path = &session.scope.project;
            app.native_checkout(path)?.ssh_machine_id()?;
            Some(app.session_group(path))
        });
        let mut roots = local.chain(others);
        roots.next().is_some_and(|first| roots.any(|p| p != first))
    }
}

fn project<'a>(app: &'a Application, session: &FeedSession) -> &'a str {
    match session {
        FeedSession::Local(i) => app
            .sessions
            .get(*i)
            .filter(|s| !s.unbound)
            .map(|s| app.session_group(&s.scope.project)),
        FeedSession::Vm(link) => link
            .resolve(&app.remote.saved)
            .map(|(c, _)| app.group_path(&c.source.project)),
    }
    .unwrap_or_default()
}

#[derive(Clone, Hash, PartialEq, Eq)]
pub(super) enum Item {
    Header {
        group: Group,
        count: usize,
        resume: Option<FeedSession>,
    },
    Thread(FeedSession),
}

impl Item {
    pub(super) fn project(&self) -> Option<&str> {
        match self {
            Self::Header {
                group: Group::Project(path),
                ..
            } => Some(path),
            _ => None,
        }
    }

    pub(super) fn thread(&self) -> Option<&FeedSession> {
        match self {
            Self::Thread(id) => Some(id),
            Self::Header { .. } => None,
        }
    }
}

pub(super) fn group_of(
    app: &Application,
    session: &FeedSession,
    archived: bool,
    now: u64,
    projects: bool,
) -> Group {
    // Activity timestamps don't tell us when a thread was archived. Give the
    // archive its own disclosure so folding Recent can't hide archived sessions.
    if archived {
        return Group::Time(Temporal::Archived);
    }
    let pinned = matches!(session, FeedSession::Local(index) if app.sessions.get(*index).is_some_and(|s| s.pinned));
    if projects && !pinned {
        Group::Project(project(app, session).into())
    } else {
        Group::Time(temporal(pinned, session.last_activity(app), now))
    }
}

fn temporal(pinned: bool, at: Option<u64>, now: u64) -> Temporal {
    if pinned {
        return Temporal::Pinned;
    }
    let Some(at) = at else {
        return Temporal::Earlier;
    };
    if now.saturating_sub(at) <= RECENT_MS {
        return Temporal::Recent;
    }
    let today = now / DAY_MS;
    let day = at / DAY_MS;
    if day == today {
        Temporal::Today
    } else if today.saturating_sub(day) == 1 {
        Temporal::Yesterday
    } else {
        Temporal::Earlier
    }
}

pub(super) fn build(
    app: &Application,
    rows: Vec<FeedSession>,
    archived: bool,
    now: u64,
    project_order: Option<&[String]>,
    collapsed: &HashSet<Group>,
    selected: Option<&FeedSession>,
) -> Vec<Item> {
    // Pinned work stays first. Seed manual slots before adding new families
    // in activity order. Empty buckets don't produce headings.
    let mut buckets: Vec<_> = Temporal::ALL
        .into_iter()
        .map(|time| (Group::Time(time), Vec::new()))
        .collect();
    let mut indices = HashMap::new();
    if let Some(order) = project_order {
        for path in order {
            indices.insert(path.clone(), buckets.len());
            buckets.push((Group::Project(path.clone()), Vec::new()));
        }
    }
    for session in rows {
        let i = match group_of(app, &session, archived, now, project_order.is_some()) {
            Group::Time(time) => time.index(),
            Group::Project(path) => *indices.entry(path.clone()).or_insert_with(|| {
                buckets.push((Group::Project(path), Vec::new()));
                buckets.len() - 1
            }),
        };
        buckets[i].1.push(session);
    }
    let mut items = Vec::new();
    for (group, sessions) in buckets {
        if sessions.is_empty() {
            continue;
        }
        let open = !collapsed.contains(&group);
        let resume = (!open).then(|| {
            selected
                .filter(|id| sessions.contains(id))
                .unwrap_or(&sessions[0])
                .clone()
        });
        items.push(Item::Header {
            group,
            count: sessions.len(),
            resume,
        });
        if open {
            items.extend(sessions.into_iter().map(Item::Thread));
        }
    }
    items
}

// Rune's focus_follows would press folded headings while arrowing past them,
// then pull focus back to the selected session. Only activate session rows.
pub(super) fn on_key(
    s: &mut Workspace,
    ev: &KeyEvent,
    tx: &mut Tx,
    rows: &[Item],
    i: usize,
) -> bool {
    let l = live(s);
    if tx.focused() != Some(&key(&rows[i], false)) {
        return false;
    }
    if ev.mods.alt
        && !ev.mods.cmd
        && !ev.mods.ctrl
        && !ev.mods.shift
        && matches!(ev.key, Key::Up | Key::Down)
        && let Some(path) = rows[..=i].iter().rev().find_map(Item::project)
    {
        use caelum_core::application::ProjectMove;
        let direction = if ev.key == Key::Up {
            ProjectMove::Up
        } else {
            ProjectMove::Down
        };
        super::reorder::step(s, path, direction);
        tx.scroll_into_view(key(&rows[i], false));
        return true;
    }
    if ev.mods != Default::default() {
        return false;
    }
    match (&ev.key, &rows[i]) {
        (Key::Left, Item::Thread(_)) => {
            let group = rows[..i].iter().rev().find_map(|item| match item {
                Item::Header { group, .. } => Some(group),
                _ => None,
            });
            let Some(group) = group else { return false };
            tx.scroll_into_view(group.key());
            tx.focus_when_shown(group.key(), true);
            live_mut(s).feed.set_group(group.clone(), true);
        }
        (
            Key::Right | Key::Enter,
            Item::Header {
                group,
                resume: Some(target),
                ..
            },
        ) => {
            live_mut(s).feed.set_group(group.clone(), false);
            tx.scroll_into_view(thread_row::key(target));
            tx.focus_when_shown(thread_row::key(target), true);
        }
        (Key::Up | Key::Down, _) => {
            let available = |item: &&Item| match item {
                Item::Header { resume, .. } => resume.is_some(),
                Item::Thread(id) => id.can_open(&l.app),
            };
            let next = if ev.key == Key::Down {
                rows[i + 1..].iter().find(available)
            } else {
                rows[..i].iter().rev().find(available)
            };
            let Some(next) = next else { return true };
            tx.scroll_into_view(key(next, false));
            tx.focus_when_shown(key(next, false), true);
            match next {
                Item::Thread(FeedSession::Local(index)) => super::select(s, *index),
                Item::Thread(FeedSession::Vm(link)) => {
                    crate::remote::open_session_row(s, link);
                    s.finish_sidebar_navigation();
                }
                Item::Header { .. } => {}
            }
        }
        _ => return false,
    }
    true
}

pub(super) fn header(
    l: &Live,
    group: &Group,
    count: usize,
    collapsed: bool,
    current: Option<&str>,
    k: &Kit,
) -> El {
    let active = group.current(current);
    let count_label = (collapsed || matches!(group, Group::Time(Temporal::Archived)))
        .then(|| ui::metadata(count.to_string(), k));
    let disclosure = ui::disclosure(!collapsed, k);
    let title = row().w_full().center_y().radius(6.);
    let (name, title) = match group {
        Group::Time(time) => (
            time.title(),
            title
                .h(28.)
                .px(8.)
                .gap(5.)
                .child(disclosure)
                .child(
                    text(time.title())
                        .font(k.ty.small_medium)
                        .color(k.c.text_muted)
                        .grow(1.),
                )
                .children(count_label),
        ),
        Group::Project(path) => {
            let project = (!path.is_empty()).then_some(path.as_str());
            let name = project.map_or("General", |p| crate::checkouts::project_name(&l.app, p));
            let title = title
                .h(PROJECT_HEIGHT)
                .px(6.)
                .gap(7.)
                .child(l.feed.project_badge(&l.app, project, k))
                .child(
                    text(name)
                        .font(if active {
                            TextStyle {
                                weight: 600.,
                                ..k.ty.ui_medium
                            }
                        } else {
                            k.ty.ui_medium
                        })
                        .color(if active {
                            k.c.text_base
                        } else {
                            k.c.text_muted
                        })
                        .truncate_middle()
                        .min_w(0.)
                        .shrink(),
                )
                .children(active.then(|| {
                    icon(k.glyph.check_small, 14.)
                        .key("current-project-check")
                        .color(k.c.icon_base)
                        .a11y_hidden()
                }))
                .child(el().grow(1.))
                .children(count_label)
                .child(disclosure);
            (name, title)
        }
    };
    let key = group.key();
    let group = group.clone();
    k.interactive(title)
        .role("button")
        .label(format!("{name} threads"))
        .description(if active {
            format!("Current project, {count} threads")
        } else {
            format!("{count} threads")
        })
        .help(match &group {
            Group::Project(path) if !path.is_empty() => {
                l.app.native_checkout(path).map_or(path.as_str(), |c| {
                    c.root.as_deref().unwrap_or(&c.source.repository)
                })
            }
            _ => "Click to toggle · Left/Right toggles the selected thread's group",
        })
        .expanded(!collapsed)
        .focusable(collapsed)
        .focus_ring(1.5, -1.5, k.c.border_focus)
        .on_press_tx(move |s: &mut Workspace, tx| {
            live_mut(s).feed.set_group(group.clone(), !collapsed);
            if !collapsed && matches!(group, Group::Project(_)) {
                tx.scroll_into_view(group.key());
            }
        })
        .key(key)
}

pub(super) fn key(item: &Item, scoped: bool) -> String {
    match item {
        Item::Header { group, .. } => group.key(),
        Item::Thread(id) if scoped => match id {
            FeedSession::Vm(link) => format!("vm-thread-{}", link.thread),
            FeedSession::Local(index) => format!("provider-session-{index}"),
        },
        Item::Thread(id) => thread_row::key(id),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use caelum_core::application::{Provider, Scope};

    #[test]
    fn temporal_groups_are_exclusive_at_day_and_recent_boundaries() {
        let now = 200 * DAY_MS + 12 * 3_600_000;
        assert_eq!(
            temporal(true, Some(now - 5 * DAY_MS), now),
            Temporal::Pinned
        );
        assert_eq!(
            temporal(false, Some(now - RECENT_MS), now),
            Temporal::Recent
        );
        assert_eq!(
            temporal(false, Some(now - RECENT_MS - 1), now),
            Temporal::Today
        );
        assert_eq!(
            temporal(false, Some(now - DAY_MS), now),
            Temporal::Yesterday
        );
        assert_eq!(
            temporal(false, Some(now - 2 * DAY_MS), now),
            Temporal::Earlier
        );
        assert_eq!(temporal(false, None, now), Temporal::Earlier);
        assert_eq!(temporal(false, Some(now + 60_000), now), Temporal::Recent);
    }

    #[test]
    fn grouped_rows_keep_one_group_per_thread_and_respect_collapse() {
        let now = 200 * DAY_MS + 12 * 3_600_000;
        let mut app = Application::default();
        let index = |app: &mut Application, at: u64| {
            let index = app.new_session(Scope {
                project: "/project".into(),
                provider: Provider::Codex,
            });
            app.sessions[index].last_activity = Some(at);
            index
        };
        let recent = index(&mut app, now - 5 * 60_000);
        let today = index(&mut app, now - 4 * 3_600_000);
        let yesterday = index(&mut app, now - DAY_MS - 60_000);
        let earlier = index(&mut app, now - 4 * DAY_MS);
        let pinned = index(&mut app, now - 4 * DAY_MS);
        app.sessions[pinned].pinned = true;
        let rows = [pinned, recent, today, yesterday, earlier]
            .map(FeedSession::Local)
            .to_vec();

        let items = build(&app, rows.clone(), false, now, None, &HashSet::new(), None);
        let groups: Vec<_> = items
            .iter()
            .filter_map(|item| match item {
                Item::Header {
                    group: Group::Time(group),
                    count,
                    ..
                } => Some((*group, *count)),
                _ => None,
            })
            .collect();
        assert_eq!(
            groups,
            [
                (Temporal::Pinned, 1),
                (Temporal::Recent, 1),
                (Temporal::Today, 1),
                (Temporal::Yesterday, 1),
                (Temporal::Earlier, 1),
            ]
        );
        assert_eq!(
            items
                .iter()
                .filter_map(Item::thread)
                .cloned()
                .collect::<Vec<_>>(),
            rows
        );

        let collapsed = build(
            &app,
            rows,
            false,
            now,
            None,
            &HashSet::from([Group::Time(Temporal::Today)]),
            None,
        );
        assert!(collapsed.iter().any(|item| matches!(
            item,
            Item::Header {
                group: Group::Time(Temporal::Today),
                ..
            }
        )));
        assert!(
            !collapsed
                .iter()
                .any(|item| matches!(item, Item::Thread(FeedSession::Local(i)) if *i == today))
        );
        let archived = build(
            &app,
            vec![FeedSession::Local(pinned)],
            true,
            now,
            None,
            &HashSet::new(),
            None,
        );
        assert!(!archived.iter().any(|item| matches!(
            item,
            Item::Header {
                group: Group::Time(Temporal::Pinned),
                ..
            }
        )));
    }
}
