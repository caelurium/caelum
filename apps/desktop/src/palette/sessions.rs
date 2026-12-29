use super::{Action, BadgeTone, Entry, Section, title_rank};
use crate::{checkouts, live::Live};
use caelum_core::{application::FeedSession, remote::Turn};
use std::{cmp::Reverse, collections::BinaryHeap};

/// Returns the number of additional matches outside the short list.
pub(super) fn append(l: &Live, query: &str, split: bool, entries: &mut Vec<Entry>) -> usize {
    // Keep only the best rows while ranking the entire history. The worst
    // retained match sits at the root, including recency and identity ties.
    let app = &l.app;
    let limit = if query.is_empty() { 8 } else { 24 };
    let mut matches = BinaryHeap::with_capacity(limit);
    let mut more = 0;
    for (id, title, at) in app
        .switcher_sessions(query)
        .filter(|(id, _, _)| !split || super::splits::session_allowed(l, id))
    {
        let candidate = (title_rank(title, query), Reverse(at), Reverse(id), title);
        if matches.len() < limit {
            matches.push(candidate);
        } else {
            more += 1;
            if let Some(mut worst) = matches.peek_mut()
                && candidate < *worst
            {
                *worst = candidate;
            }
        }
    }
    let selected = crate::split::composer_target(l)
        .map(FeedSession::Local)
        .or_else(|| app.selected_feed_session());
    for (_, _, Reverse(id), title) in matches.into_sorted_vec() {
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
            title.to_owned(),
            format!("{location} · {provider}"),
            None,
            badge,
            "",
            Action::SelectSession(id),
        ));
    }
    more
}
