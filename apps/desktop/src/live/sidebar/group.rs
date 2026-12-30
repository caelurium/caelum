use super::{Feed, live, live_mut, row as thread_row};
use crate::{Workspace, live::Live, ui};
use caelum_core::application::{
    FeedSession, SessionBucket, SessionScope, Workspace as Application,
};
use chrono::{DateTime, Local, TimeZone};
use rune::{El, Key, KeyEvent, Tx, el, icon, row, text};
use rune_kit::Kit;
use std::{borrow::Cow, collections::HashMap};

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
        // Standalone SSH checkouts can be the second group even
        // when the switcher has just one local project.
        let local = app.projects.iter().map(|p| app.group_path(&p.path));
        let others = app.sessions.iter().filter_map(|session| {
            if session.pinned || session.archived() || session.forgotten() {
                return None;
            }
            let path = &session.scope.project;
            app.native_checkout(path)?.ssh_machine_id()?;
            Some(app.session_group(path))
        });
        let mut roots = local.chain(others);
        roots.next().is_some_and(|first| roots.any(|p| p != first))
    }
}

#[derive(Clone, Hash, PartialEq, Eq)]
pub(super) enum Item {
    Header {
        group: Group,
        count: usize,
        folded: Option<Folded>,
    },
    Thread(FeedSession),
}

#[derive(Clone, Hash, PartialEq, Eq)]
pub(super) struct Folded {
    resume: FeedSession,
    waiting: usize,
    running: usize,
    unread: usize,
}

impl Folded {
    fn new(
        app: &Application,
        sessions: &[FeedSession],
        selected: Option<&FeedSession>,
        archived: bool,
    ) -> Self {
        let mut folded = Self {
            resume: selected
                .filter(|id| sessions.contains(id))
                .unwrap_or(&sessions[0])
                .clone(),
            waiting: 0,
            running: 0,
            unread: 0,
        };
        if archived {
            return folded;
        }
        for id in sessions {
            match app.session_bucket(id) {
                SessionBucket::Waiting => folded.waiting += 1,
                SessionBucket::Running => folded.running += 1,
                SessionBucket::Settled => {
                    if let FeedSession::Local(i) = id
                        && app.sessions[*i].unread
                    {
                        folded.unread += 1;
                    }
                }
            }
        }
        folded
    }

    fn marker(&self, k: &Kit) -> Option<El> {
        if self.waiting > 0 {
            Some(ui::status_dot(k.c.warning.fg))
        } else if self.running > 0 {
            Some(thread_row::spinner(k).a11y_hidden())
        } else if self.unread > 0 {
            Some(ui::status_dot(k.c.text_accent))
        } else {
            None
        }
    }

    fn summary(&self) -> String {
        [
            (self.waiting, "waiting"),
            (self.running, "running"),
            (self.unread, "unread"),
        ]
        .into_iter()
        .filter(|(count, _)| *count > 0)
        .map(|(count, label)| format!("{count} {label}"))
        .collect::<Vec<_>>()
        .join(" · ")
    }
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
    state: &super::State,
    projects: bool,
) -> Group {
    // Activity timestamps don't tell us when a thread was archived. Give the
    // archive its own disclosure so folding Recent can't hide archived sessions.
    if archived {
        return Group::Time(Temporal::Archived);
    }
    let pinned = matches!(session, FeedSession::Local(index) if app.sessions.get(*index).is_some_and(|s| s.pinned));
    if pinned {
        Group::Time(Temporal::Pinned)
    } else if projects {
        Group::Project(session.project_group(app).unwrap_or_default().into())
    } else {
        let time = state
            .navigation
            .time(session)
            .unwrap_or_else(|| temporal(session.last_activity(app), state.displayed_at()));
        if time == Temporal::Recent && session.project_group(app).is_none() {
            return Group::Time(calendar_day(
                session.last_activity(app),
                state.displayed_at(),
                &Local,
            ));
        }
        Group::Time(time)
    }
}

pub(super) fn temporal(at: Option<u64>, now: u64) -> Temporal {
    let Some(at) = at else {
        return Temporal::Earlier;
    };
    if now.saturating_sub(at) <= RECENT_MS {
        return Temporal::Recent;
    }
    calendar_day(Some(at), now, &Local)
}

fn calendar_day(at: Option<u64>, now: u64, zone: &impl TimeZone) -> Temporal {
    let date = |ms: u64| {
        DateTime::from_timestamp_millis(ms.try_into().ok()?)
            .map(|time| time.with_timezone(zone).date_naive())
    };
    let (Some(day), Some(today)) = (at.and_then(date), date(now)) else {
        return Temporal::Earlier;
    };
    if day == today {
        Temporal::Today
    } else if today.pred_opt() == Some(day) {
        Temporal::Yesterday
    } else {
        Temporal::Earlier
    }
}

pub(super) fn build(
    app: &Application,
    rows: Vec<FeedSession>,
    archived: bool,
    project_order: Option<&[String]>,
    state: &super::State,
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
        let i = match group_of(app, &session, archived, state, project_order.is_some()) {
            Group::Time(time) => time.index(),
            Group::Project(path) => *indices.entry(path.clone()).or_insert_with(|| {
                buckets.push((Group::Project(path), Vec::new()));
                buckets.len() - 1
            }),
        };
        buckets[i].1.push(session);
    }
    let mut items = Vec::new();
    for (group, mut sessions) in buckets {
        if sessions.is_empty() {
            continue;
        }
        let open = !state.collapsed.contains(&group);
        // A newer check can sort immediately above its parent. Keep adjacent
        // pairs together in reading order without moving any unrelated row.
        if open && !matches!(group, Group::Time(Temporal::Pinned | Temporal::Archived)) {
            for i in (1..sessions.len()).rev() {
                if let (FeedSession::Local(child), FeedSession::Local(parent)) =
                    (&sessions[i - 1], &sessions[i])
                    && app.origin_parent_session(*child) == Some(*parent)
                {
                    sessions.swap(i - 1, i);
                }
            }
        }
        items.push(Item::Header {
            group,
            count: sessions.len(),
            folded: (!open).then(|| Folded::new(app, &sessions, state.selected.as_ref(), archived)),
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
        // Reveal against the final order before virtualization drops the focused row.
        tx.instant();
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
                folded: Some(folded),
                ..
            },
        ) => {
            live_mut(s).feed.set_group(group.clone(), false);
            tx.scroll_into_view(thread_row::key(&folded.resume));
            tx.focus_when_shown(thread_row::key(&folded.resume), true);
        }
        (Key::Up | Key::Down, _) => {
            let available = |item: &&Item| match item {
                Item::Header { folded, .. } => folded.is_some(),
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
            if let Item::Thread(entry) = next {
                super::select_feed(s, entry);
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
    folded: Option<&Folded>,
    current: Option<&str>,
    k: &Kit,
) -> El {
    let active = group.current(current);
    let collapsed = folded.is_some();
    // Keep the activity marker by the name: the trailing count is the total.
    let marker = folded.and_then(|f| f.marker(k));
    let chats = matches!(group, Group::Time(_)) && l.showing_chats();
    let count_label = (chats || collapsed || matches!(group, Group::Time(Temporal::Archived)))
        .then(|| ui::metadata(count.to_string(), k));
    let disclosure = ui::disclosure(!collapsed, k);
    let title = row().w_full().center_y().radius(6.);
    let (name, title) = match group {
        Group::Time(time) => (
            Cow::Borrowed(time.title()),
            title
                .h(28.)
                .px(9.)
                .gap(9.)
                .child(disclosure)
                .child(
                    text(time.title())
                        .font(k.ty.small_medium)
                        .color(k.c.text_muted)
                        .group_color(k.c.text_base),
                )
                .children(marker)
                .child(if chats {
                    ui::divider(k).w(0.).grow(1.)
                } else {
                    el().grow(1.)
                })
                .children(count_label),
        ),
        Group::Project(path) => {
            let project = (!path.is_empty()).then_some(path.as_str());
            let name = project.map_or(Cow::Borrowed("General"), |p| {
                crate::checkouts::project_heading(l, p)
            });
            let title = title
                .h(PROJECT_HEIGHT)
                .px(8.)
                .gap(7.)
                .child(l.feed.badges.sidebar_marker(&l.app, project, &name, k))
                .child(
                    text(name.as_ref())
                        .font(k.ty.ui_medium)
                        .color(k.c.text_base)
                        .truncate_middle()
                        .min_w(0.)
                        .shrink(),
                )
                .children(active.then(|| {
                    icon(k.glyph.check_small, 14.)
                        .key("current-project-check")
                        .color(k.c.icon_muted)
                        .a11y_hidden()
                }))
                .children(marker)
                .child(el().grow(1.))
                .children(
                    l.app
                        .can_close_project(path)
                        .then(|| crate::checkouts::close_project_button(l, k, path, &group.key())),
                )
                .children(count_label)
                .child(disclosure);
            (name, title)
        }
    };
    let mut description = format!(
        "{}{count} {}",
        if active { "Current project, " } else { "" },
        if count == 1 { "thread" } else { "threads" }
    );
    let mut help = match group {
        Group::Project(path) if !path.is_empty() => {
            crate::checkouts::project_location(&l.app, path)
        }
        _ if collapsed => "Expand group · →".into(),
        _ => "Collapse group · ←".into(),
    };
    if let Some(summary) = folded.map(Folded::summary).filter(|s| !s.is_empty()) {
        description.push_str(", ");
        description.push_str(&summary);
        help.push('\n');
        help.push_str(&summary);
    }
    if matches!(group, Group::Project(_)) {
        help.push_str(if cfg!(target_os = "macos") {
            "\n⌥-click to focus project or expand all"
        } else {
            "\nAlt-click to focus project or expand all"
        });
    }
    let key = group.key();
    let group = group.clone();
    ui::inline_action(title, k)
        .label(format!("{name} threads"))
        .description(description)
        .help(help)
        .help_side(rune::Side::Right)
        .expanded(!collapsed)
        .focusable(collapsed)
        .focus_ring(1.5, -1.5, k.c.border_focus)
        .on_press(move |s: &mut Workspace, tx: &mut rune::Tx| {
            let l = live_mut(s);
            let solo = tx.mods().alt && matches!(group, Group::Project(_));
            if solo {
                focus_project(l, &group);
            } else {
                l.feed.set_group(group.clone(), !collapsed);
            }
            if (solo || !collapsed) && matches!(group, Group::Project(_)) {
                tx.scroll_into_view(group.key());
            }
        })
        .key(key)
}

fn focus_project(l: &mut Live, target: &Group) {
    let groups: std::collections::HashSet<_> = Feed::for_view(l)
        .rows(&l.app, "", false)
        .iter()
        .map(|id| group_of(&l.app, id, false, &l.feed, true))
        .filter(|g| matches!(g, Group::Project(_)))
        .collect();
    let expand = groups
        .iter()
        .filter(|g| !l.feed.collapsed.contains(g))
        .eq([target]);
    for group in groups {
        let fold = !expand && &group != target;
        l.feed.set_group(group, fold);
    }
}

pub(super) fn key(item: &Item, scoped: bool) -> String {
    match item {
        Item::Header { group, .. } => group.key(),
        Item::Thread(id) if scoped => crate::commands::sessions::row_key(id),
        Item::Thread(id) => thread_row::key(id),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use caelum_core::application::{Provider, Scope};

    const DAY_MS: u64 = 86_400_000;

    fn local_noon() -> u64 {
        Local
            .with_ymd_and_hms(2025, 1, 15, 12, 0, 0)
            .unwrap()
            .timestamp_millis() as u64
    }

    #[test]
    fn calendar_groups_change_at_local_midnight_across_utc_offsets() {
        let hour = 3_600_000;
        let east = chrono::FixedOffset::east_opt(10 * 3600).unwrap();
        let west = chrono::FixedOffset::west_opt(8 * 3600).unwrap();
        let midnight = 200 * DAY_MS;
        assert_eq!(
            calendar_day(Some(midnight + 13 * hour), midnight + 15 * hour, &east),
            Temporal::Yesterday
        );
        assert_eq!(
            calendar_day(Some(midnight - hour), midnight + hour, &west),
            Temporal::Today
        );
    }

    #[test]
    fn temporal_groups_are_exclusive_at_day_and_recent_boundaries() {
        let now = local_noon();
        assert_eq!(temporal(Some(now - RECENT_MS), now), Temporal::Recent);
        assert_eq!(temporal(Some(now - RECENT_MS - 1), now), Temporal::Today);
        assert_eq!(temporal(Some(now - DAY_MS), now), Temporal::Yesterday);
        assert_eq!(temporal(Some(now - 2 * DAY_MS), now), Temporal::Earlier);
        assert_eq!(temporal(None, now), Temporal::Earlier);
        assert_eq!(temporal(Some(now + 60_000), now), Temporal::Recent);
    }

    #[test]
    fn standalone_ssh_worktrees_count_as_one_project_across_provider_lanes() {
        let mut app = Application::default();
        let machine = app
            .save_ssh_machine(None, "aegis", "dev@aegis", None)
            .unwrap();
        for n in 1..=5 {
            let id = app
                .register_ssh_checkout(&machine, &format!("/work/caelum-{n}"), Provider::OpenCode)
                .unwrap();
            let project = caelum_core::remote::native::project_key(&id);
            for (provider, suffix) in [(Provider::Codex, ""), (Provider::OpenCode, "/opencode")] {
                app.new_session(Scope {
                    project: format!("{project}{suffix}"),
                    provider,
                });
            }
        }
        let feed = Feed::for_screen(&app, crate::panels::Screen::Conversation, app.selected);
        assert!(
            !feed.by_project(&app, false),
            "one machine uses the single-project layout"
        );
        app.projects.push(caelum_protocol::ProjectInfo {
            path: "/local".into(),
            name: "local".into(),
        });
        assert!(feed.by_project(&app, false));
        let rows = feed.rows(&app, "", false);
        let items = build(&app, rows.clone(), false, Some(&[]), &Default::default());
        assert!(
            matches!(&items[0], Item::Header { group: Group::Project(key), count: 10, .. } if key == &machine)
        );
        assert_eq!(items.len(), 11);
        assert!(items.iter().filter_map(Item::thread).eq(&rows));
    }

    #[test]
    fn grouped_rows_keep_one_group_per_thread_and_respect_collapse() {
        let now = local_noon();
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

        let mut state = super::super::State::default();
        state.set_display_clock(now);
        let items = build(&app, rows.clone(), false, None, &state);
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

        state.set_group(Group::Time(Temporal::Today), true);
        let collapsed = build(&app, rows, false, None, &state);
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
        let archived = build(&app, vec![FeedSession::Local(pinned)], true, None, &state);
        assert!(!archived.iter().any(|item| matches!(
            item,
            Item::Header {
                group: Group::Time(Temporal::Pinned),
                ..
            }
        )));
    }
}
