use crate::{
    Workspace,
    live::{Live, live, live_mut},
    panels::{self, Screen},
    ui::{self, Button},
};
use caelum_core::application::{
    EntryKind, Event, ForkBoundary, HistoryAction, Reply, Scope, SessionKey, presentation,
};
use rune::{El, Key, KeyEvent, ScrollSpec, TextEdit, Tx, col};
use rune_kit::{ButtonVariant, Kit, ScrollBar, glyphs};

mod entries;
mod view;
use entries::matching_turns;

pub(crate) struct Browser {
    pub(crate) index: usize,
    scope: Scope,
    action: Option<(HistoryAction, u64)>,
    search: TextEdit,
    selected: Option<String>,
    reveal_current: bool,
    pub(crate) current: Option<String>,
    bookmarks: bool,
}

impl Browser {
    fn query(&self) -> Option<regex::Regex> {
        let text = self.search.text.trim();
        if self.action.is_some() || !text.contains(' ') {
            return presentation::search_pattern(text);
        }
        // The single-line search field and excerpts fold whitespace. Match the
        // same phrase across line breaks in the original prompt or reply.
        regex::RegexBuilder::new(&regex::escape(text).replace(' ', r"\s+"))
            .case_insensitive(true)
            .build()
            .ok()
    }

    fn picker<'a>(&self, l: &'a Live) -> Option<&'a caelum_core::application::ForkPicker> {
        let (_, token) = self.action?;
        l.app.fork_picker().filter(|p| p.token() == token)
    }

    fn rows(&self, l: &Live, query: Option<&regex::Regex>) -> Vec<Turn> {
        if query.is_none() && !self.search.text.trim().is_empty() {
            return Vec::new();
        }
        if self.action.is_some() {
            return self
                .picker(l)
                .into_iter()
                .flat_map(|p| &p.points)
                .filter(|p| query.is_none_or(|pattern| pattern.is_match(&p.label)))
                .map(|p| Turn {
                    key: match &p.boundary {
                        ForkBoundary::CodexTurn(id) => format!("fork-turn-{id}"),
                        ForkBoundary::CodexBefore(id) => format!("before-turn-{id}"),
                        ForkBoundary::OpenCodeBefore(id) => format!("fork-before-{id}"),
                        ForkBoundary::OpenCodeTip(id) => format!("fork-tip-{id}"),
                    },
                    status: None,
                    at: None,
                    bookmarked: false,
                    current: false,
                    destination: Destination::Boundary {
                        boundary: p.boundary.clone(),
                        label: p.label.clone(),
                        newer_turns: p.newer_turns,
                    },
                })
                .collect();
        }
        let session = &l.app.sessions[self.index];
        matching_turns(session, query, self.bookmarks)
            .into_iter()
            .map(|t| {
                let target = &session.conversation.entries[t.target_position];
                let anchor = &session.conversation.entries[t.position];
                let id = session.transcript_id(target).into_owned();
                let context = if target.kind() == EntryKind::Assistant {
                    (anchor.kind() == EntryKind::User).then_some(t.position)
                } else {
                    t.reply
                };
                let status = if t.failed {
                    Some(TurnStatus::Failed)
                } else if t.running {
                    Some(TurnStatus::Running)
                } else if t.compacted {
                    Some(TurnStatus::Compacted)
                } else {
                    None
                };
                Turn {
                    key: format!("timeline-{id}"),
                    current: self.current.as_deref()
                        == Some(session.transcript_id(anchor).as_ref()),
                    at: t.at,
                    bookmarked: t.bookmarked,
                    status,
                    destination: Destination::Entry {
                        id,
                        position: t.target_position,
                        context,
                    },
                }
            })
            .collect()
    }
}

#[derive(Clone, Copy)]
enum TurnStatus {
    Failed,
    Running,
    Compacted,
}

impl TurnStatus {
    fn label(self) -> &'static str {
        match self {
            Self::Failed => "Error",
            Self::Running => "Running",
            Self::Compacted => "Compacted",
        }
    }

    fn color(self, k: &Kit) -> rune::Color {
        match self {
            Self::Failed => k.c.danger.fg,
            Self::Running => k.c.text_accent,
            Self::Compacted => k.c.text_muted,
        }
    }
}

enum Destination {
    Entry {
        id: String,
        position: usize,
        context: Option<usize>,
    },
    Boundary {
        boundary: ForkBoundary,
        label: String,
        newer_turns: usize,
    },
}

struct Turn {
    key: String,
    status: Option<TurnStatus>,
    at: Option<u64>,
    bookmarked: bool,
    current: bool,
    destination: Destination,
}

pub(crate) fn open(s: &mut Workspace) {
    let l = live_mut(s);
    if let Some(index) = crate::split::composer_target(l).or(l.app.selected) {
        browse(l, index, None);
    }
}

pub(crate) fn browse(l: &mut Live, index: usize, action: Option<HistoryAction>) {
    show(l, index, action, "");
}

pub(crate) fn search(l: &mut Live, index: usize, query: &str) {
    show(l, index, None, query);
}

fn show(l: &mut Live, index: usize, action: Option<HistoryAction>, query: &str) {
    let action = action.and_then(|a| l.app.fork_picker().map(|p| (a, p.token())));
    if action.is_none() {
        l.app.dismiss_fork();
    }
    let current = if l.app.selected == Some(index) {
        l.current_prompt.clone()
    } else {
        l.secondary_prompt
            .as_ref()
            .filter(|(i, _)| *i == index)
            .map(|(_, id)| id.clone())
    };
    let mut search = TextEdit::new(query);
    search.focused = true;
    let reveal_current = current.is_some() && query.is_empty();
    l.commands.turns = Some(Browser {
        index,
        scope: l.app.sessions[index].scope.clone(),
        action,
        selected: current
            .as_ref()
            .filter(|_| query.is_empty())
            .map(|id| format!("timeline-{id}")),
        reveal_current,
        current,
        search,
        bookmarks: false,
    });
    panels::open_detail(l, Screen::Timeline);
    l.panels.focus_route("timeline-search");
}

pub(crate) fn title(l: &Live) -> &'static str {
    match l
        .commands
        .turns
        .as_ref()
        .and_then(|b| b.action)
        .map(|(a, _)| a)
    {
        Some(HistoryAction::Edit) => "Edit in a branch",
        Some(HistoryAction::Fork) => "Fork conversation",
        Some(HistoryAction::Rewind) => "Rewind conversation",
        None => "Timeline",
    }
}

pub(crate) fn before_history_result(l: &mut Live, event: &Event) -> Option<SessionKey> {
    let b = l.commands.turns.as_ref()?;
    b.action?;
    let owner = b.index;
    if !matches!(l.panels.overlay(), Some(Screen::Timeline | Screen::Fork)) {
        l.app.dismiss_fork();
        return None;
    }
    if l.app.fork_picker().is_some_and(|p| p.creating())
        && crate::split::composer_target(l) != Some(owner)
    {
        l.app.dismiss_fork();
    }
    let Event::Completed(id, Ok(Reply::EditableBranch { child, .. } | Reply::Forked { child, .. })) =
        event
    else {
        return None;
    };
    (l.app.selected != Some(owner) && l.app.fork_picker()?.creating_request(*id))
        .then(|| child.key.clone())
}

pub(crate) fn after_history_result(l: &mut Live, child: Option<SessionKey>) {
    if l.commands.turns.as_ref().and_then(|b| b.action).is_none()
        || !matches!(l.panels.overlay(), Some(Screen::Fork | Screen::Timeline))
        || l.app.fork_picker().is_some()
    {
        return;
    }
    if l.panels.modal() == Some(Screen::Fork) {
        l.panels.set_overlay(None);
    }
    if l.panels.overlay() == Some(Screen::Timeline) {
        l.panels.set_overlay(None);
    }
    l.commands.turns = None;
    if let Some(key) = child
        && let Some(index) = l
            .app
            .sessions
            .iter()
            .position(|s| s.key().as_ref() == Some(&key) && !s.archived() && !s.forgotten())
    {
        l.split.push_pane(
            crate::split::SecondaryPane::Session(index),
            l.split.orientation,
        );
        l.focus();
    }
}

fn select(s: &mut Workspace, turn: &Turn, route: Option<u64>, tx: &mut Tx) {
    let l = live_mut(s);
    if l.panels.overlay() != Some(Screen::Timeline) || l.panels.route_id() != route {
        return;
    }
    let Some(b) = &l.commands.turns else { return };
    match &turn.destination {
        Destination::Entry { id, .. } => {
            let session = &l.app.sessions[b.index];
            if session.scope == b.scope
                && !session.forgotten()
                && session
                    .conversation
                    .entries
                    .iter()
                    .any(|e| session.transcript_id(e) == id.as_str())
            {
                l.reveal_entry(b.index, id, tx);
            }
        }
        Destination::Boundary { boundary, .. } if b.picker(l).is_some() => {
            l.app.fork_at(boundary);
            if l.app
                .fork_picker()
                .is_some_and(|p| p.confirmation().is_some())
            {
                l.panels.set_overlay(Some(Screen::Fork));
            }
        }
        _ => {}
    }
}

fn reveal_current(s: &mut Workspace, tx: &mut Tx) {
    let l = live_mut(s);
    let Some(b) = &mut l.commands.turns else {
        return;
    };
    if !std::mem::take(&mut b.reveal_current) {
        return;
    }
    if let Some(selected) = b.selected.clone() {
        tx.scroll_center_in_instant("timeline-scroll", selected);
    }
}

pub(crate) fn timeline(s: &Workspace, k: &Kit) -> El {
    let l = live(s);
    let Some(b) = &l.commands.turns else {
        return col();
    };
    let session = &l.app.sessions[b.index];
    if session.scope != b.scope || session.forgotten() {
        return ui::caption("Session unavailable", k);
    }
    let index = b.index;
    let route = l.panels.route_id();
    let query = b.query();
    let rows = b.rows(l, query.as_ref());
    let count = rows.len();
    let picker = b.picker(l);
    let loading = picker.map_or(session.loading(), |p| p.loading());
    let creating = picker.is_some_and(|p| p.creating());
    let list = view::list(l, b, rows, query, loading || creating, k);
    let mut scroll = col()
        .w_full()
        .grow(1.)
        .min_h(0.)
        .key("timeline-scroll")
        .scroll(ScrollSpec {
            stick_bottom: false,
        });
    let picker_error = picker.and_then(|p| p.error.as_ref());
    if let Some(error) = picker_error.or(session.error.as_ref()) {
        scroll = scroll.child(ui::caption(error, k).color(k.c.danger.fg).wrap());
    }
    if count == 0 && !loading && !creating && picker_error.is_none() {
        let empty = match (b.bookmarks, b.search.text.trim().is_empty()) {
            (true, true) => "No bookmarks yet",
            (true, false) => "No matching bookmarks",
            (false, true) => "No turns yet",
            (false, false) => "No matching turns",
        };
        scroll = scroll.child(ui::caption(empty, k).padding(8.));
    }
    let older = picker.map_or(session.next_cursor().is_some(), |p| p.has_older());
    let history = b.action.is_some();
    let page = (older || picker.is_some_and(|p| p.error.is_some())).then(|| {
        Button::new(if older {
            "Earlier turns"
        } else {
            "Reload turns"
        })
        .icon(if !older {
            &ui::REFRESH
        } else if history {
            &glyphs::CHEVRON_DOWN
        } else {
            &glyphs::CHEVRON_UP
        })
        .variant(ButtonVariant::GhostMuted)
        .disabled(loading || creating)
        .on_press_tx(move |s: &mut Workspace, tx| {
            let l = live_mut(s);
            if l.panels.route_id() != route {
                return;
            }
            tx.focus_when_shown("timeline-search", true);
            if !history {
                l.app.older(index);
            } else if older {
                l.app.older_fork_points();
            } else {
                l.app.reload_history_action(index);
                if let Some(p) = l.app.fork_picker() {
                    l.commands.turns.as_mut().unwrap().action = Some((p.action, p.token()));
                }
            }
        })
        .build(k)
        .h(26.)
        .px(6.)
        .key("timeline-earlier")
    });
    // History pickers list newest first. Keep pagination at the oldest end.
    let scroll = if history {
        scroll.child(list).children(page)
    } else {
        scroll.children(page).child(list)
    };
    col()
        .w_full()
        .h_full()
        .min_h(0.)
        .gap(8.)
        .child(view::search(b, count, loading, creating, k))
        .child(scroll.scroll_bar(k).on_mount(reveal_current))
}

pub fn timeline_key(s: &mut Workspace, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if ev.key == Key::Escape {
        return crate::on_key(s, ev, tx);
    }
    let l = live(s);
    let Some(b) = &l.commands.turns else {
        return false;
    };
    if l.panels.overlay() != Some(Screen::Timeline) {
        return false;
    }
    if ev.mods != Default::default() || !matches!(ev.key, Key::Up | Key::Down | Key::Enter) {
        return false;
    }
    if ev.key == Key::Enter && tx.key_repeat() {
        return true;
    }
    let query = b.query();
    let rows = b.rows(l, query.as_ref());
    let focused = tx.focused().and_then(|key| key.strip_prefix("choose-"));
    let at = rows
        .iter()
        .position(|t| Some(t.key.as_str()) == focused.or(b.selected.as_deref()));
    let next = match ev.key {
        Key::Down => at.map_or(0, |i| (i + 1).min(rows.len().saturating_sub(1))),
        Key::Up => at.map_or(0, |i| i.saturating_sub(1)),
        Key::Enter => {
            if let Some(turn) = rows.get(at.unwrap_or(0)) {
                select(s, turn, l.panels.route_id(), tx);
            }
            return true;
        }
        _ => return false,
    };
    if let Some(turn) = rows.get(next) {
        live_mut(s).commands.turns.as_mut().unwrap().selected = Some(turn.key.clone());
        if focused.is_some() {
            tx.focus_when_shown(format!("choose-{}", turn.key), true);
        }
        tx.scroll_center_in_instant("timeline-scroll", turn.key.clone());
    }
    true
}
