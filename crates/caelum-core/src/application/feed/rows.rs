use super::Workspace;
use crate::remote::{Thread, Turn, VmLink};
use std::cmp::Reverse;

/// Feed identity never depends on a row position, title, or provider conversation ID.
#[derive(
    Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "camelCase")]
pub enum FeedSession {
    Local(usize),
    Vm(VmLink),
}

#[derive(PartialEq, Eq)]
pub struct StreamProgress {
    revision: u64,
    tail: usize,
    pub active: bool,
}

enum Feed<'a> {
    Sidebar {
        project: Option<&'a str>,
        archived: bool,
    },
    General {
        archived: bool,
    },
    Overview,
    Dashboard {
        archived: bool,
    },
}

type FeedRow = (Reverse<(bool, bool, Option<u64>)>, FeedSession);

fn vm_link(checkout: &str, thread: &Thread) -> VmLink {
    VmLink {
        checkout: checkout.to_owned(),
        thread: thread.editor_key(checkout).to_owned(),
    }
}

impl FeedSession {
    pub fn stream_progress(&self, app: &Workspace) -> Option<StreamProgress> {
        match self {
            Self::Local(i) => {
                let session = app.sessions.get(*i)?;
                Some(StreamProgress {
                    revision: session.conversation.activity,
                    tail: 0,
                    active: session.working(),
                })
            }
            Self::Vm(link) if self.current_thread(app) => {
                let lines = &app.remote.saved.checkouts[&link.checkout].thread.lines;
                Some(StreamProgress {
                    revision: lines.len() as u64,
                    tail: lines.last().map_or(0, |line| line.text.len()),
                    active: lines.iter().any(|line| line.partial),
                })
            }
            _ => None,
        }
    }

    /// A checkout may have several saved chats. Only its current thread owns
    /// the transport, so stale UI events must never target a sibling thread.
    fn current_thread(&self, app: &Workspace) -> bool {
        matches!(self, Self::Vm(link) if app.remote.saved.selected.as_ref() == Some(&link.checkout)
            && app.selected.is_none()
            && app.remote.saved.checkouts.get(&link.checkout)
                .is_some_and(|c| c.thread.editor_key(&link.checkout) == link.thread))
    }

    pub fn working(&self, app: &Workspace) -> bool {
        match self {
            Self::Local(i) => app.sessions.get(*i).is_some_and(|s| s.working()),
            Self::Vm(link) => self.current_thread(app) && app.remote_turn_active(&link.checkout),
        }
    }

    pub fn cancel(&self, app: &mut Workspace) {
        match self {
            Self::Local(i) if *i < app.sessions.len() => app.cancel(*i),
            Self::Vm(link) if self.current_thread(app) => app.interrupt_remote(&link.checkout),
            _ => {}
        }
    }

    pub fn submit(&self, app: &mut Workspace, text: &str) -> Result<bool, String> {
        match self {
            Self::Local(i) if *i < app.sessions.len() => Ok(app.send(*i, text.into())),
            Self::Vm(link) if self.current_thread(app) => {
                app.send_remote_draft(&link.checkout, text)
            }
            _ => Ok(false),
        }
    }

    /// The project family shown in navigation, or None for unbound chats.
    pub fn project_group<'a>(&self, app: &'a Workspace) -> Option<&'a str> {
        match self {
            Self::Local(i) => app
                .sessions
                .get(*i)
                .filter(|s| !s.unbound)
                .map(|s| app.session_group(&s.scope.project)),
            Self::Vm(link) => link
                .resolve(&app.remote.saved)
                .map(|(c, _)| app.group_path(&c.source.project)),
        }
    }

    pub fn can_open(&self, app: &Workspace) -> bool {
        match self {
            Self::Local(i) => app
                .sessions
                .get(*i)
                .is_some_and(|s| !s.forgotten() && !s.archiving() && !s.deleting()),
            Self::Vm(link) => app.can_open_vm_thread(link),
        }
    }

    pub fn last_activity(&self, app: &Workspace) -> Option<u64> {
        match self {
            Self::Local(i) => app.sessions.get(*i)?.last_activity,
            Self::Vm(link) => link.resolve(&app.remote.saved)?.1.last_activity,
        }
    }
}

impl Workspace {
    pub fn selected_feed_session(&self) -> Option<FeedSession> {
        if let Some(i) = self.selected {
            return Some(FeedSession::Local(i));
        }
        let checkout = self.remote.saved.selected.as_ref()?;
        let c = self.remote.saved.checkouts.get(checkout)?;
        Some(FeedSession::Vm(vm_link(checkout, &c.thread)))
    }

    /// Active conversations come first across local and VM sessions, newest activity first within each group.
    pub fn sidebar_sessions(
        &self,
        project: Option<&str>,
        query: &str,
        archived: bool,
    ) -> Vec<FeedSession> {
        let mut rows = self.feed_rows(Feed::Sidebar { project, archived }, query);
        rows.sort_unstable();
        rows.into_iter().map(|(_, row)| row).collect()
    }

    /// Unbound General chats ordered like the sidebar (pinned, then active, then newest).
    pub fn general_sidebar_sessions(&self, query: &str, archived: bool) -> Vec<FeedSession> {
        let mut rows = self.feed_rows(Feed::General { archived }, query);
        rows.sort_unstable();
        rows.into_iter().map(|(_, row)| row).collect()
    }

    /// Conversations with live work or a pending request, in stable identity order across open projects.
    pub fn overview_sessions(&self, query: &str) -> Vec<FeedSession> {
        let mut rows = self.feed_rows(Feed::Overview, query);
        rows.sort_unstable_by(|(_, a), (_, b)| a.cmp(b));
        rows.into_iter().map(|(_, row)| row).collect()
    }

    /// All non-forgotten conversations across open projects, ordered by recency.
    pub fn dashboard_sessions(&self, query: &str, archived: bool) -> Vec<FeedSession> {
        let mut rows = self.feed_rows(Feed::Dashboard { archived }, query);
        rows.sort_unstable();
        rows.into_iter().map(|(_, row)| row).collect()
    }

    /// The global switcher also reaches history outside the selected project.
    /// Only offer managed threads that can actually be selected, and keep a
    /// thread that has moved into a native slot under that slot's identity.
    pub fn switcher_sessions<'a>(
        &'a self,
        lowercase_query: &'a str,
    ) -> impl Iterator<Item = (FeedSession, &'a str, Option<u64>)> + 'a {
        let local = self
            .sessions
            .iter()
            .enumerate()
            .filter(move |&(i, s)| {
                FeedSession::Local(i).can_open(self)
                    && !s.disposable_draft()
                    && (!s.archived() || !lowercase_query.is_empty())
                    && self.session_matches(s, lowercase_query)
            })
            .map(|(i, s)| (FeedSession::Local(i), s.display_title(), s.last_activity));
        let managed = self
            .matching_vm_threads(lowercase_query, |path| self.project_is_open(path))
            .filter(|(link, _)| {
                self.local_for_vm_thread(link).is_none() && self.can_open_vm_thread(link)
            })
            .map(|(link, thread)| (FeedSession::Vm(link), thread.title(), thread.last_activity));
        local.chain(managed)
    }

    /// Count requests separately so the hidden sidebar destination can signal attention.
    pub fn waiting_by_section(&self) -> (usize, usize) {
        let includes = |path: &str| self.project_is_open(path);
        let mut chats = 0;
        let mut projects = 0;
        for (i, session) in self.matching_local_sessions(&includes, true, "", false) {
            if self.session_bucket(&FeedSession::Local(i)) == super::SessionBucket::Waiting {
                if session.unbound {
                    chats += 1;
                } else {
                    projects += 1;
                }
            }
        }
        let vm = self
            .matching_vm_threads("", includes)
            .map(|(link, _)| FeedSession::Vm(link))
            .filter(|row| self.session_bucket(row) == super::SessionBucket::Waiting)
            .count();
        (chats, projects + vm)
    }

    pub fn waiting_session_count(&self) -> usize {
        let (chats, projects) = self.waiting_by_section();
        chats + projects
    }

    fn feed_rows(&self, feed: Feed<'_>, query: &str) -> Vec<FeedRow> {
        let includes = |path: &str| match feed {
            Feed::Sidebar { project, .. } => self.feed_includes_project(path, project),
            Feed::General { .. } => false,
            Feed::Overview | Feed::Dashboard { .. } => self.project_is_open(path),
        };
        let include_unbound = !matches!(feed, Feed::Sidebar { .. });
        let archived = matches!(
            feed,
            Feed::Sidebar { archived: true, .. }
                | Feed::General { archived: true }
                | Feed::Dashboard { archived: true }
        );
        let active_only = matches!(feed, Feed::Overview);
        let sidebar = matches!(feed, Feed::Sidebar { .. } | Feed::General { .. });
        let query = query.trim().to_lowercase();
        let mut rows: Vec<_> = self
            .matching_local_sessions(&includes, include_unbound, &query, archived)
            .filter_map(|(i, s)| {
                let active = !archived && self.overview_activity(s).is_some();
                let pinned_order = !archived && s.pinned;
                if sidebar && !active && s.composer_draft() {
                    return None;
                }
                let activity_order = sidebar && active;
                (!active_only || active).then_some((
                    Reverse((pinned_order, activity_order, s.last_activity)),
                    FeedSession::Local(i),
                ))
            })
            .collect();
        if !archived {
            for (link, t) in self.matching_vm_threads(&query, includes) {
                let active = t.turn() != &Turn::Idle;
                if (active_only && !active) || (sidebar && (t.is_unsent() || t.draft_only)) {
                    continue;
                }
                let activity_order = matches!(feed, Feed::Sidebar { .. }) && active;
                rows.push((
                    Reverse((false, activity_order, t.last_activity)),
                    FeedSession::Vm(link),
                ));
            }
        }
        rows
    }

    fn matching_vm_threads<'a>(
        &'a self,
        query: &'a str,
        includes: impl Fn(&str) -> bool + 'a,
    ) -> impl Iterator<Item = (VmLink, &'a Thread)> + 'a {
        self.remote
            .saved
            .checkouts
            .iter()
            .filter(move |(id, c)| !c.is_personal(id) && includes(&c.source.project))
            .flat_map(move |(id, c)| {
                let machine = (!query.is_empty()).then(|| {
                    let root = self.group_path(&c.source.project);
                    let project = self
                        .projects
                        .iter()
                        .find(|p| p.path == root)
                        .map_or("", |p| p.name.as_str());
                    format!(
                        "VM {} {} {} {} {} {project}",
                        c.title(),
                        c.source.repository,
                        c.source.project,
                        c.root.as_deref().unwrap_or_default(),
                        c.branch().unwrap_or("")
                    )
                    .to_lowercase()
                });
                c.threads().filter_map(move |t| {
                    if t.is_blank()
                        && t.local_id.is_none()
                        && self.sessions.iter().any(|s| {
                            !s.forgotten()
                                && crate::remote::native::checkout_id(&s.scope.project)
                                    == Some(id.as_str())
                        })
                    {
                        return None;
                    }
                    machine
                        .as_ref()
                        .is_none_or(|machine| {
                            let title = t.title().to_lowercase();
                            query.split_whitespace().all(|term| {
                                machine.contains(term)
                                    || title.contains(term)
                                    || t.provider.as_str().contains(term)
                            })
                        })
                        .then(|| (vm_link(id, t), t))
                })
            })
    }
}
