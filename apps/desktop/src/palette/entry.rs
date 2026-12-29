use std::borrow::Cow;

use super::{Action, BadgeTone, Section, search};

pub(super) struct Entry {
    pub(super) section: Section,
    pub(super) title: Cow<'static, str>,
    pub(super) detail: Cow<'static, str>,
    pub(super) shortcut: Option<&'static str>,
    pub(super) badge: Option<(&'static str, BadgeTone)>,
    keywords: &'static str,
    pub(super) action: Action,
}

impl Entry {
    pub(super) fn new(
        section: Section,
        title: impl Into<Cow<'static, str>>,
        detail: impl Into<Cow<'static, str>>,
        shortcut: Option<&'static str>,
        badge: Option<(&'static str, BadgeTone)>,
        keywords: &'static str,
        action: Action,
    ) -> Self {
        Self {
            section,
            title: title.into(),
            detail: detail.into(),
            shortcut,
            badge,
            keywords,
            action,
        }
    }

    pub(super) fn matches(&self, query: &str) -> bool {
        // Core already matched session history, including fields absent from the row.
        self.section == Section::Sessions
            || search::matches_terms(query, &[&self.title, &self.detail, self.keywords])
    }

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
