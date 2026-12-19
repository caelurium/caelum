use crate::{
    Workspace, checkouts,
    live::{Live, live, live_mut},
    quiet_button, ui,
};
use caelum_core::{
    application::{FeedSession, Scope},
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
    pub fn rows(&self, l: &Live) -> Vec<FeedSession> {
        let query = self.search.text.trim().to_lowercase();
        let local = l.app.sessions.iter().enumerate().filter(|(_, s)| {
            !s.forgotten()
                && match &self.source {
                    Source::History(scope) => {
                        s.remote_id.is_some()
                            && s.scope.provider == scope.provider
                            && l.app.group_path(&s.scope.project)
                                == l.app.group_path(&scope.project)
                    }
                    Source::Machine(id) => {
                        caelum_core::remote::native::checkout_id(&s.scope.project)
                            == Some(id.as_str())
                    }
                }
        });
        let has_local = local.clone().next().is_some();
        let local = local
            .filter(|(_, session)| {
                l.app.session_matches(session, &query)
                    || session
                        .remote_id
                        .as_deref()
                        .is_some_and(|id| id.to_lowercase().contains(&query))
            })
            .map(|(i, _)| FeedSession::Local(i));
        let Source::Machine(id) = &self.source else {
            return local.collect();
        };
        let Some(c) = l.app.remote.saved.checkouts.get(id) else {
            return vec![];
        };
        if c.ssh_machine_id().is_some() {
            return local.collect();
        }
        std::iter::once(&c.thread)
            .chain(&c.other_threads)
            .filter(|t| !(has_local && t.local_id.is_none() && t.is_blank()))
            .filter(|t| {
                ui::picker::matches_terms(
                    &query,
                    &[
                        t.title(),
                        t.provider.name(),
                        c.title(),
                        &c.source.repository,
                        c.branch().unwrap_or(""),
                    ],
                )
            })
            .map(|t| {
                FeedSession::Vm(VmLink {
                    checkout: id.clone(),
                    thread: t.editor_key(id).to_owned(),
                })
            })
            .chain(local)
            .collect()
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
            Source::Machine(id) => {
                let personal = l
                    .app
                    .remote
                    .saved
                    .checkouts
                    .get(id)
                    .is_some_and(|c| c.ssh_machine_id().is_some());
                (!personal && !l.app.can_switch_vm_thread(id))
                    .then_some("Finish the current VM operation before switching conversations.")
            }
        }
    }

    pub fn header(&self, l: &Live, count: usize, k: &Kit) -> El {
        let (label, action) = match &self.source {
            Source::History(scope) => (
                format!(
                    "{} · {}",
                    scope.provider.name(),
                    checkouts::project_name(&l.app, l.app.group_path(&scope.project))
                ),
                quiet_button(&ui::REFRESH, "Refresh provider history")
                    .on_press(refresh)
                    .build(k)
                    .key("refresh-provider-history"),
            ),
            Source::Machine(id) => {
                let personal = l
                    .app
                    .remote
                    .saved
                    .checkouts
                    .get(id)
                    .is_some_and(|c| c.ssh_machine_id().is_some());
                let action = if personal {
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
                (
                    l.app
                        .remote
                        .saved
                        .checkouts
                        .get(id)
                        .map_or("VM", |c| c.title())
                        .to_owned(),
                    action,
                )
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
        filter.rows(l).into_iter().find(|r| r.can_open(&l.app))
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
    for project in paths {
        l.app.discover_sessions(Scope { project, provider });
    }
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
    match target {
        FeedSession::Local(index) => {
            let index = *index;
            live_mut(s).panels.clear_routes();
            crate::live::select_session(s, index);
            live(s).restore_reading(index, tx);
            live_mut(s).current_prompt = None;
        }
        FeedSession::Vm(link) => {
            live_mut(s).panels.clear_routes();
            crate::remote::open_session_row(s, link);
        }
    }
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
    let current = rows.iter().position(|row| Some(row) == cursor);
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
