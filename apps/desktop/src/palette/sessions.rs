use super::{Action, BadgeTone, Entry, Section, title_rank};
use crate::{checkouts, live::Live};
use caelum_core::{application::FeedSession, remote::Turn};
use std::cmp::Reverse;

/// Returns the number of additional matches outside the short list.
pub(super) fn append(l: &Live, query: &str, split: bool, entries: &mut Vec<Entry>) -> usize {
    // Rank across the entire history before building any of the displayed rows.
    let app = &l.app;
    let limit = if query.is_empty() { 8 } else { 24 };
    let mut matches: Vec<_> = app
        .switcher_sessions(query)
        .filter(|(id, _, _)| !split || super::splits::session_allowed(l, id))
        .map(|(id, title, at)| (title_rank(title, query), Reverse(at), Reverse(id), title))
        .collect();
    let more = matches.len().saturating_sub(limit);
    if matches.len() > limit {
        matches.select_nth_unstable(limit);
        matches.truncate(limit);
    }
    matches.sort_unstable();
    let selected = crate::split::composer_target(l)
        .map(FeedSession::Local)
        .or_else(|| app.selected_feed_session());
    for (_, _, Reverse(id), title) in matches {
        let (location, provider, working, archived) = match &id {
            FeedSession::Local(i) => {
                let session = &app.sessions[*i];
                (
                    checkouts::session_context(l, session),
                    session.scope.provider.name(),
                    session.working(),
                    session.archived(),
                )
            }
            FeedSession::Vm(link) => {
                let Some((checkout, thread)) = link.resolve(&app.remote.saved) else {
                    continue;
                };
                (
                    checkouts::vm_context(app, checkout),
                    thread.provider.name(),
                    thread.turn() != &Turn::Idle,
                    false,
                )
            }
        };
        let badge = if working {
            Some(("Working", BadgeTone::Accent))
        } else if archived {
            Some(("Archived", BadgeTone::Muted))
        } else if selected.as_ref() == Some(&id) {
            Some(("Current", BadgeTone::Muted))
        } else {
            None
        };
        entries.push(Entry::new(
            Section::Sessions,
            title,
            format!("{location} · {provider}"),
            None,
            badge,
            "",
            Action::SelectSession(id),
        ));
    }
    more
}
