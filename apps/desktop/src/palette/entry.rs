use super::{Action, Entry, Section};

pub(super) fn title_rank(title: &str, query: &str) -> u8 {
    let title = title.to_lowercase();
    if query.is_empty() || title == query {
        0
    } else if title.starts_with(query) {
        1
    } else if title.contains(query) {
        2
    } else {
        3
    }
}

impl Entry {
    pub(super) fn pull_requests() -> Self {
        Self::cmd(
            "Pull requests",
            "Browse and review pull requests",
            None,
            "prs github review",
            Action::PullRequests,
        )
    }

    pub(super) fn clone_repository() -> Self {
        Self::cmd(
            "Clone repository…",
            "Open a Git repository locally",
            None,
            "github url ssh https",
            Action::Clone,
        )
    }

    pub(super) fn automations() -> Self {
        Self::cmd(
            "Automations",
            "Settings · Manage automations and review results",
            None,
            "settings scheduled cron event prompt background inbox",
            Action::Automations,
        )
    }

    pub(super) fn cmd(
        title: &'static str,
        detail: &'static str,
        shortcut: Option<&'static str>,
        keywords: &'static str,
        action: Action,
    ) -> Self {
        Self::new(
            Section::Commands,
            title,
            detail,
            shortcut,
            None,
            keywords,
            action,
        )
    }
}
