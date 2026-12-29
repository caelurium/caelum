use crate::{
    Workspace, checkouts,
    live::{Live, live, live_mut},
    quiet_button, ui,
};
use caelum_core::{
    application::{ExternalSession, FeedSession, Provider, Scope, SessionKey},
    remote::VmLink,
};
use rune::{El, Key, KeyEvent, TextEdit, Tx, row};
use rune_kit::{Kit, glyphs, shell::SidebarHeader};

enum Source {
    History(Scope),
    Machine(String),
}

pub(crate) struct Filter {
    source: Source,
    pub search: TextEdit,
    pub cursor: Option<FeedSession>,
    sidebar_was_open: bool,
}

pub(crate) fn row_key(session: &FeedSession) -> String {
    match session {
        FeedSession::Vm(link) => format!("vm-thread-{}", link.thread),
        FeedSession::Local(index) => format!("provider-session-{index}"),
    }
}

impl Filter {
    fn exact(&self) -> Option<SessionKey> {
        let Source::History(scope) = &self.source else {
            return None;
        };
        scope.external_session(&self.search.text)
    }

    fn exact_target(&self, l: &Live) -> Option<SessionKey> {
        let key = self.exact()?;
        // Keep matching rows searchable while an ID is being typed.
        if !self.search.text.trim().starts_with("opencode://")
            && l.app.sessions.iter().any(|s| {
                s.scope == key.scope
                    && !s.forgotten()
                    && s.remote_id
                        .as_deref()
                        .is_some_and(|id| id != key.id && id.starts_with(&key.id))
            })
            && !l
                .app
                .sessions
                .iter()
                .any(|s| s.scope == key.scope && s.remote_id.as_ref() == Some(&key.id))
        {
            return None;
        }
        Some(key)
    }

    pub fn attach_action(&self, l: &Live, k: &Kit) -> Option<El> {
        self.exact_target(l).map(|key| {
            ui::Button::new("Attach to OpenCode session")
                .on_press_tx(move |s, tx| attach(s, key.clone(), tx))
                .build(k)
                .key("attach-external")
        })
    }

    pub fn rows(&self, l: &Live) -> Vec<FeedSession> {
        let query = self.search.text.trim().to_lowercase();
        self.matching_rows(l, &query).collect()
    }

    fn matching_rows<'a>(
        &'a self,
        l: &'a Live,
        query: &'a str,
    ) -> impl Iterator<Item = FeedSession> + 'a {
        let machine = match &self.source {
            Source::Machine(id) => l.app.remote.saved.checkouts.get(id).map(|c| (id, c)),
            Source::History(_) => None,
        };
        let group = match &self.source {
            Source::History(scope) if scope.provider != Provider::OpenCode => {
                Some(l.app.group_path(&scope.project))
            }
            _ => None,
        };
        let mut local = l
            .app
            .sessions
            .iter()
            .enumerate()
            .filter(move |(_, s)| {
                !s.forgotten()
                    && match &self.source {
                        Source::History(scope) => {
                            s.remote_id.is_some()
                                && s.scope.provider == scope.provider
                                && match group {
                                    Some(path) => l.app.group_path(&s.scope.project) == path,
                                    None => s.scope == *scope,
                                }
                        }
                        Source::Machine(id) => {
                            machine.is_some()
                                && caelum_core::remote::native::checkout_id(&s.scope.project)
                                    == Some(id.as_str())
                        }
                    }
            })
            .peekable();
        let boat = machine.filter(|(_, c)| c.ssh_machine_id().is_none());
        let has_local = boat.is_some() && local.peek().is_some();
        let remote = boat.into_iter().flat_map(move |(id, c)| {
            std::iter::once(&c.thread)
                .chain(&c.other_threads)
                .filter(move |t| !(has_local && t.local_id.is_none() && t.is_blank()))
                .filter(move |t| {
                    ui::picker::matches_terms(
                        query,
                        &[
                            t.title(),
                            t.provider.name(),
                            c.title(),
                            &c.source.repository,
                            c.branch().unwrap_or(""),
                        ],
                    )
                })
                .map(move |t| {
                    FeedSession::Vm(VmLink {
                        checkout: id.clone(),
                        thread: t.editor_key(id).to_owned(),
                    })
                })
        });
        // OpenCode puts working sessions first. Partition before text matching so
        // finding the initial cursor can stop at the first openable result.
        let working_first =
            matches!(&self.source, Source::History(scope) if scope.provider == Provider::OpenCode);
        let working = working_first.then(|| local.clone().filter(|(_, s)| s.working()));
        let local = working
            .into_iter()
            .flatten()
            .chain(local.filter(move |(_, s)| !working_first || !s.working()))
            .filter(move |(_, session)| {
                l.app.session_matches(session, query)
                    || session.remote_id.as_deref().is_some_and(|id| {
                        if id.is_ascii() && !id.bytes().any(|b| b.is_ascii_uppercase()) {
                            id.contains(query)
                        } else {
                            id.to_lowercase().contains(query)
                        }
                    })
            })
            .map(|(i, _)| FeedSession::Local(i));
        remote.chain(local)
    }

    pub fn can_switch(&self, l: &Live) -> bool {
        match &self.source {
            Source::Machine(id) => {
                l.app
                    .remote
                    .saved
                    .checkouts
                    .get(id)
                    .is_some_and(|c| c.ssh_machine_id().is_some())
                    || l.app.can_switch_vm_thread(id)
            }
            Source::History(_) => true,
        }
    }

    pub fn notice<'a>(&self, l: &'a Live) -> Option<&'a str> {
        match &self.source {
            Source::History(scope) => l.app.notices.get(scope).map(String::as_str),
            Source::Machine(_) => (!self.can_switch(l))
                .then_some("Finish the current VM operation before switching conversations."),
        }
    }

    pub fn header(&self, l: &Live, count: usize, k: &Kit) -> El {
        let (label, action) = match &self.source {
            Source::History(scope) => (
                format!(
                    "{} · {}",
                    scope.provider.name(),
                    checkouts::project_name(&l.app, &scope.project)
                ),
                quiet_button(&ui::REFRESH, "Refresh provider history")
                    .on_press(refresh)
                    .build(k)
                    .key("refresh-provider-history"),
            ),
            Source::Machine(id) => {
                let checkout = l.app.remote.saved.checkouts.get(id);
                let action = if checkout.is_some_and(|c| c.ssh_machine_id().is_some()) {
                    quiet_button(&crate::PLUS, "New session")
                        .disabled(!l.app.can_open_vm_session(id))
                        .on_press(new_native_session)
                        .build(k)
                        .key("new-vm-session")
                } else {
                    quiet_button(&crate::PLUS, "New Boat conversation")
                        .disabled(!l.app.can_start_vm_session(id))
                        .on_press(new_conversation)
                        .build(k)
                        .key("new-vm-session")
                };
                (checkout.map_or("VM", |c| c.title()).to_owned(), action)
            }
        };
        SidebarHeader::new(label)
            .count(count)
            .action(
                row().child(action).child(
                    quiet_button(&glyphs::CLOSE, "Clear session filter")
                        .on_press(close)
                        .build(k)
                        .key("clear-session-filter"),
                ),
            )
            .build(k)
            .key("sessions-heading")
    }
}

pub fn open_history(s: &mut Workspace, index: usize, tx: &mut Tx) {
    let scope = live(s).app.sessions[index].scope.clone();
    open(s, Source::History(scope), tx);
    refresh(s);
}

pub fn open_machine(s: &mut Workspace, id: String, tx: &mut Tx) {
    open(s, Source::Machine(id), tx);
}

fn open(s: &mut Workspace, source: Source, tx: &mut Tx) {
    let sidebar_was_open = live(s)
        .commands
        .sessions
        .as_ref()
        .map_or_else(|| s.sidebar.is_open(), |f| f.sidebar_was_open);
    s.set_sidebar_visible(true);
    let l = live_mut(s);
    for editor in l
        .drafts
        .iter_mut()
        .chain(l.commands.side_editors.values_mut())
    {
        editor.focused = false;
    }
    let mut search = TextEdit::new("");
    search.focused = true;
    l.commands.sessions = Some(Filter {
        source,
        search,
        cursor: None,
        sidebar_was_open,
    });
    tx.focus_when_shown("scoped-session-search", true);
    tx.scroll_to_instant("scoped-sidebar-scroll", 0., 0.);
}

pub(crate) fn search_changed(s: &mut Workspace, tx: &mut Tx) {
    let l = live(s);
    let Some(filter) = &l.commands.sessions else {
        return;
    };
    let cursor = if filter.search.text.trim().is_empty() || !filter.can_switch(l) {
        None
    } else {
        let query = filter.search.text.trim().to_lowercase();
        filter.matching_rows(l, &query).find(|r| r.can_open(&l.app))
    };
    live_mut(s).commands.sessions.as_mut().unwrap().cursor = cursor;
    tx.scroll_to_instant("scoped-sidebar-scroll", 0., 0.);
}

fn refresh(s: &mut Workspace) {
    let l = live_mut(s);
    let Some(Filter {
        source: Source::History(scope),
        ..
    }) = &l.commands.sessions
    else {
        return;
    };
    let provider = scope.provider;
    if provider == Provider::OpenCode {
        l.app.discover_sessions(scope.clone());
        return;
    }
    let group = l.app.group_path(&scope.project);
    let mut paths: Vec<_> = l
        .app
        .projects
        .iter()
        .filter(|p| l.app.group_path(&p.path) == group)
        .map(|p| p.path.clone())
        .collect();
    paths.push(scope.project.clone());
    paths.sort();
    paths.dedup();
    l.app
        .discover_session_lists(paths.into_iter().map(|project| Scope { project, provider }));
}

fn close(s: &mut Workspace) {
    if let Some(filter) = live_mut(s).commands.sessions.take() {
        s.compact_sidebar.end_peek();
        s.sidebar.set_open(filter.sidebar_was_open);
        live_mut(s).focus();
    }
}

fn new_conversation(s: &mut Workspace) {
    let Some(Filter {
        source: Source::Machine(id),
        ..
    }) = &live(s).commands.sessions
    else {
        return;
    };
    let id = id.clone();
    if crate::remote::new_boat_conversation(s, &id) {
        close(s);
    }
}

fn new_native_session(s: &mut Workspace) {
    let Some(Filter {
        source: Source::Machine(id),
        ..
    }) = &live(s).commands.sessions
    else {
        return;
    };
    let id = id.clone();
    crate::remote::new_session(s, &id);
    close(s);
}

fn attach(s: &mut Workspace, key: SessionKey, tx: &mut Tx) {
    let l = live_mut(s);
    if l.commands
        .sessions
        .as_ref()
        .and_then(Filter::exact)
        .as_ref()
        != Some(&key)
    {
        return;
    }
    if let Some(index) = l.app.attach_external(key.clone()) {
        l.sync_editors();
        choose(s, &FeedSession::Local(index), tx);
    } else {
        l.app
            .notices
            .insert(key.scope, "Choose an active top-level session.".into());
    }
}

pub fn choose(s: &mut Workspace, target: &FeedSession, tx: &mut Tx) {
    let l = live(s);
    if !target.can_open(&l.app)
        || l.commands
            .sessions
            .as_ref()
            .is_none_or(|f| !f.can_switch(l))
    {
        return;
    }
    if let FeedSession::Local(index) = target {
        let session = &l.app.sessions[*index];
        if (session.external() == Some(ExternalSession::Detached)
            || (session.external().is_none() && session.working() && !session.loaded()))
            && session.scope.provider == Provider::OpenCode
            && let Some(key) = session.key()
        {
            live_mut(s).app.attach_external(key);
        }
    }
    live_mut(s).panels.clear_routes();
    crate::live::select_feed(s, target);
    if let FeedSession::Local(index) = target {
        live(s).restore_reading(*index, tx);
    }
    live_mut(s).current_prompt = None;
    close(s);
}

/// Both sidebar searches keep the highlighted identity across provider
/// refreshes. Only an arrow key may move on from a vanished result.
pub(crate) fn search_result(
    l: &Live,
    rows: &[FeedSession],
    cursor: Option<&FeedSession>,
    ev: &KeyEvent,
    tx: &Tx,
) -> Option<usize> {
    let current = cursor.and_then(|cursor| rows.iter().position(|row| row == cursor));
    let enabled = |&i: &usize| rows[i].can_open(&l.app);
    match ev.key {
        Key::Enter if tx.key_repeat() => None,
        Key::Enter if cursor.is_some() => current.filter(enabled),
        Key::Enter | Key::Down => {
            let start = current.map_or(0, |i| i + 1);
            (start..rows.len()).chain(0..start).find(enabled)
        }
        Key::Up => {
            let end = current.unwrap_or(rows.len());
            (end..rows.len()).chain(0..end).rev().find(enabled)
        }
        _ => None,
    }
}

pub fn key(s: &mut Workspace, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let l = live(s);
    let Some(filter) = &l.commands.sessions else {
        return false;
    };
    if ev.key == Key::Escape
        && (l.panels.route_id().is_none()
            || tx.focus_within("scoped-session-search")
            || tx.focus_within("scoped-sidebar-scroll"))
    {
        close(s);
        return true;
    }
    if tx.focused() != Some("scoped-session-search")
        || ev.mods != Default::default()
        || !matches!(ev.key, Key::Enter | Key::Up | Key::Down)
    {
        return false;
    }
    if !filter.can_switch(l) {
        return true;
    }
    if ev.key == Key::Enter
        && !tx.key_repeat()
        && let Some(key) = filter.exact_target(l)
    {
        attach(s, key, tx);
        return true;
    }
    let rows = filter.rows(l);
    if let Some(at) = search_result(l, &rows, filter.cursor.as_ref(), ev, tx) {
        let target = &rows[at];
        if ev.key == Key::Enter {
            choose(s, target, tx);
        } else {
            live_mut(s).commands.sessions.as_mut().unwrap().cursor = Some(target.clone());
            tx.scroll_center_in_instant("scoped-sidebar-scroll", row_key(target));
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_cursor_follows_working_first_order_and_case_insensitive_ids() {
        let mut s = Workspace::live(None);
        let scope = Scope {
            project: "/history".into(),
            provider: Provider::OpenCode,
        };
        let l = live_mut(&mut s);
        for (id, working) in [("ses_Ab1", false), ("ses_ab2", true), ("ses_AB3", true)] {
            let index = l.app.new_session(scope.clone());
            let session = &mut l.app.sessions[index];
            session.remote_id = Some(id.into());
            session.conversation.set_working(working);
        }
        let mut tx = Tx::default();
        open(&mut s, Source::History(scope), &mut tx);
        let filter = live_mut(&mut s).commands.sessions.as_mut().unwrap();
        filter.search.replace_text(" ses_ab ");
        search_changed(&mut s, &mut tx);
        let l = live(&s);
        let filter = l.commands.sessions.as_ref().unwrap();
        assert_eq!(filter.cursor, Some(FeedSession::Local(1)));
        assert_eq!(filter.rows(l), [1, 2, 0].map(FeedSession::Local));
        assert!(filter.exact_target(l).is_none());
    }
}
