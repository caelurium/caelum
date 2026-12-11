use super::{live_mut, row as thread_row};
use crate::Workspace;
use caelum_core::application::{FeedSession, Workspace as Application};
use rune::{El, icon, row, text};
use rune_kit::{Kit, glyphs};

const DAY_MS: u64 = 86_400_000;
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
}

impl Temporal {
    pub(super) const ALL: [Self; 5] = [
        Self::Pinned,
        Self::Recent,
        Self::Today,
        Self::Yesterday,
        Self::Earlier,
    ];

    pub(super) const fn index(self) -> usize {
        match self {
            Self::Pinned => 0,
            Self::Recent => 1,
            Self::Today => 2,
            Self::Yesterday => 3,
            Self::Earlier => 4,
        }
    }

    pub(super) const fn slug(self) -> &'static str {
        match self {
            Self::Pinned => "pinned",
            Self::Recent => "recent",
            Self::Today => "today",
            Self::Yesterday => "yesterday",
            Self::Earlier => "earlier",
        }
    }

    const fn title(self) -> &'static str {
        match self {
            Self::Pinned => "Pinned",
            Self::Recent => "Recent",
            Self::Today => "Today",
            Self::Yesterday => "Yesterday",
            Self::Earlier => "Earlier",
        }
    }
}

#[derive(Clone, Hash, PartialEq, Eq)]
pub(super) enum Item {
    Header { group: Temporal, count: usize },
    Thread(FeedSession),
}

impl Item {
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
) -> Temporal {
    let pinned = !archived
        && matches!(session, FeedSession::Local(index) if app.sessions.get(*index).is_some_and(|s| s.pinned));
    temporal(pinned, session.last_activity(app), now)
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
    collapsed: &[bool; 5],
) -> Vec<Item> {
    let mut buckets: [Vec<FeedSession>; 5] = Default::default();
    for session in rows {
        buckets[group_of(app, &session, archived, now).index()].push(session);
    }
    let mut items = Vec::new();
    for (group, sessions) in Temporal::ALL.into_iter().zip(buckets) {
        if sessions.is_empty() {
            continue;
        }
        items.push(Item::Header {
            group,
            count: sessions.len(),
        });
        if !collapsed[group.index()] {
            items.extend(sessions.into_iter().map(Item::Thread));
        }
    }
    items
}

pub(super) fn header(group: Temporal, count: usize, collapsed: bool, k: &Kit) -> El {
    let chevron = if collapsed {
        &glyphs::CARET_RIGHT
    } else {
        &glyphs::CHEVRON_DOWN
    };
    let title = row()
        .w_full()
        .h(28.0)
        .px(8.0)
        .gap(5.0)
        .center_y()
        .radius(6.0)
        .child(icon(chevron, 11.0).color(k.c.icon_faint).a11y_hidden())
        .child(
            text(group.title())
                .font(k.ty.small_medium)
                .color(k.c.text_muted),
        )
        .child(
            text(count.to_string())
                .font(k.ty.small)
                .color(k.c.text_faint),
        );
    k.interactive(title)
        .role("button")
        .label(format!("{} threads", group.title()))
        .description(format!("{count} threads"))
        .help("Click to toggle · Left/Right toggles the selected thread's group")
        .expanded(!collapsed)
        .focusable(collapsed)
        .focus_ring(1.5, 0.0, k.c.border_focus)
        .on_press(move |s: &mut Workspace| {
            live_mut(s).feed.toggle_group(group);
        })
        .key(format!("thread-group-{}", group.slug()))
}

pub(super) fn key(item: &Item, scoped: bool) -> String {
    match item {
        Item::Header { group, .. } => format!("thread-group-{}", group.slug()),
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

        let items = build(&app, rows.clone(), false, now, &[false; 5]);
        let groups: Vec<_> = items
            .iter()
            .filter_map(|item| match item {
                Item::Header { group, count } => Some((*group, *count)),
                Item::Thread(_) => None,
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

        let collapsed = build(&app, rows, false, now, &[false, false, true, false, false]);
        assert!(collapsed.iter().any(|item| matches!(
            item,
            Item::Header {
                group: Temporal::Today,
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
            &[false; 5],
        );
        assert!(!archived.iter().any(|item| matches!(
            item,
            Item::Header {
                group: Temporal::Pinned,
                ..
            }
        )));
    }
}
