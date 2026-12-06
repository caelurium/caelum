use crate::{
    Workspace,
    context::EditMenu,
    live::{Live, live, live_mut},
    panels::{self, Screen},
    ui::{self, Button},
};
use caelum_core::application::{
    EntryKind, Event, ForkBoundary, HistoryAction, Reply, Scope, SessionKey, presentation,
};
use rune::{El, Key, KeyEvent, ScrollSpec, TextEdit, Tx, col, icon, row, text};
use rune_kit::{ButtonVariant, Kit, ScrollBar};
use std::rc::Rc;

mod entries;
use entries::{DAY_MS, day_bucket, matching_turns};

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
    fn picker<'a>(&self, l: &'a Live) -> Option<&'a caelum_core::application::ForkPicker> {
        let (_, token) = self.action?;
        l.app.fork_picker().filter(|p| p.token() == token)
    }

    fn rows(&self, l: &Live) -> Vec<Turn> {
        let query = self.search.text.to_lowercase();
        if self.action.is_some() {
            return self
                .picker(l)
                .into_iter()
                .flat_map(|p| &p.points)
                .filter(|p| p.label.to_lowercase().contains(&query))
                .map(|p| Turn {
                    key: match &p.boundary {
                        ForkBoundary::CodexTurn(id) => format!("fork-turn-{id}"),
                        ForkBoundary::CodexBefore(id) => format!("before-turn-{id}"),
                        ForkBoundary::OpenCodeBefore(id) => format!("fork-before-{id}"),
                        ForkBoundary::OpenCodeTip(id) => format!("fork-tip-{id}"),
                    },
                    label: p.label.clone(),
                    detail: match p.newer_turns {
                        0 => "Latest turn".into(),
                        1 => "1 turn earlier".into(),
                        n => format!("{n} turns earlier"),
                    },
                    group: None,
                    bookmarked: false,
                    current: false,
                    destination: Destination::Boundary(p.boundary.clone()),
                })
                .collect();
        }
        let session = &l.app.sessions[self.index];
        matching_turns(session, &query, self.bookmarks)
            .into_iter()
            .map(|t| {
                let entry = &session.conversation.entries[t.target_position];
                let id = session.transcript_id(entry).into_owned();
                let shown = presentation::entry_text(entry);
                let mut lines = shown.lines().map(str::trim).filter(|s| !s.is_empty());
                let label = lines.next().unwrap_or("Attached context").to_owned();
                let second = lines.next().unwrap_or("");
                let mut meta = vec![if entry.kind() == EntryKind::Assistant {
                    format!("Reply · {}", t.ordinal)
                } else {
                    format!("Turn {}", t.ordinal)
                }];
                if t.tools > 0 {
                    meta.push(format!(
                        "{} tool{}",
                        t.tools,
                        if t.tools == 1 { "" } else { "s" }
                    ));
                }
                if t.attachments > 0 {
                    meta.push(format!(
                        "{} attachment{}",
                        t.attachments,
                        if t.attachments == 1 { "" } else { "s" }
                    ));
                }
                if t.failed {
                    meta.push("Error".into());
                } else if t.running {
                    meta.push("Running".into());
                }
                if t.compacted {
                    meta.push("Compacted".into());
                }
                if !second.is_empty() {
                    meta.push(second.to_owned());
                }
                Turn {
                    key: format!("timeline-{id}"),
                    current: self.current.as_deref() == Some(&id),
                    group: Some(day_bucket(entry)),
                    bookmarked: session.is_bookmarked(&entry.id),
                    label,
                    detail: meta.join(" · "),
                    destination: Destination::Entry(id),
                }
            })
            .collect()
    }
}

enum Destination {
    Entry(String),
    Boundary(ForkBoundary),
}

struct Turn {
    key: String,
    label: String,
    detail: String,
    group: Option<Option<u64>>,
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
    let mut search = TextEdit::new("");
    search.focused = true;
    let reveal_current = current.is_some();
    l.commands.turns = Some(Browser {
        index,
        scope: l.app.sessions[index].scope.clone(),
        action,
        selected: current.as_ref().map(|id| format!("timeline-{id}")),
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
        Destination::Entry(id) => {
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
        Destination::Boundary(boundary) if b.picker(l).is_some() => {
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

pub(super) fn timeline(s: &Workspace, k: &Kit) -> El {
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
    let rows = Rc::new(b.rows(l));
    let count = rows.len();
    let active = rows
        .iter()
        .position(|t| Some(&t.key) == b.selected.as_ref());
    let field = ui::field(&b.search, "Find a turn", "Find a turn…", k)
        .fill(if b.search.focused {
            k.c.bg_base
        } else {
            ui::tonal_fill(k)
        })
        .border(
            1.0,
            if b.search.focused {
                k.c.border_focus
            } else {
                rune::Color::TRANSPARENT
            },
        )
        .w_full()
        .single_line()
        .edit_menu_changed(
            "timeline-search",
            |s| Some(&mut live_mut(s).commands.turns.as_mut()?.search),
            |s, tx| {
                if let Some(b) = &mut live_mut(s).commands.turns {
                    b.selected = None;
                }
                tx.scroll_to_y("timeline-scroll", 0.0);
            },
        )
        .on_input_key(timeline_key);
    let mut body = col().w_full().h_full().min_h(0.0).gap(8.0).child(field);
    if b.action.is_none() {
        let mut filters = ui::segmented_track().label("Prompt filter");
        for (on, label, key) in [
            (false, "All prompts", "timeline-filter-all"),
            (true, "Bookmarked", "timeline-filter-bookmarked"),
        ] {
            filters = filters.child(
                ui::segment(label, b.bookmarks == on, k)
                    .key(key)
                    .on_press_tx(move |s: &mut Workspace, tx| {
                        if let Some(b) = &mut live_mut(s).commands.turns {
                            b.bookmarks = on;
                            b.selected = None;
                        }
                        tx.scroll_to_y("timeline-scroll", 0.);
                    }),
            );
        }
        body = body.child(filters);
    }
    let picker = b.picker(l);
    let loading = picker.map_or(session.loading(), |p| p.loading());
    let creating = picker.is_some_and(|p| p.creating());
    if count == 0 && !loading {
        body = body.child(ui::caption(
            if b.bookmarks {
                "No matching bookmarks"
            } else {
                "No matching turns"
            },
            k,
        ));
    }
    let keys = rows.clone();
    let kit = k.clone();
    let query = b.search.text.clone();
    let today = presentation::now() / DAY_MS;
    let list = col()
        .w_full()
        .growth(rune::GrowthSpec::default())
        .role("list")
        .label("Conversation turns")
        .virtual_rows(
            count,
            58.,
            move |_: &Workspace, i| keys[i].key.clone().into(),
            move |_: &Workspace, i| {
                let turn = &rows[i];
                let mut item = col().w_full();
                if let Some(day) = turn.group
                    && (i == 0 || rows[i - 1].group != turn.group)
                {
                    let heading = day.map_or_else(
                        || "This session".into(),
                        |d| match today.saturating_sub(d) {
                            0 => "Today".into(),
                            1 => "Yesterday".into(),
                            n => format!("{n} days ago"),
                        },
                    );
                    item = item.child(ui::caption(heading, &kit).px(6.).py(5.));
                }
                let spans = |label: &str| {
                    presentation::search_ranges(label, &query)
                        .into_iter()
                        .map(|r| {
                            rune::Span::new(r.start, r.end)
                                .color(kit.c.text_accent)
                                .weight(600.)
                        })
                        .collect::<Vec<_>>()
                };
                let target = rows.clone();
                item.child(
                    kit.interactive(
                        col()
                            .w_full()
                            .px(8.)
                            .py(8.)
                            .gap(4.)
                            .radius(6.)
                            .fill(if Some(i) == active {
                                kit.c.pressed
                            } else {
                                rune::Color::TRANSPARENT
                            })
                            .child(
                                row()
                                    .w_full()
                                    .center_y()
                                    .gap(5.)
                                    .children(turn.current.then(|| {
                                        rune::el()
                                            .size(6., 6.)
                                            .radius(3.)
                                            .fill(kit.c.text_accent)
                                            .role("img")
                                            .label("Current prompt")
                                    }))
                                    .child(
                                        text(&turn.label)
                                            .spans(spans(&turn.label))
                                            .font(kit.ty.ui_medium)
                                            .color(kit.c.text_base)
                                            .truncate()
                                            .grow(1.)
                                            .min_w(0.),
                                    )
                                    .children(turn.bookmarked.then(|| {
                                        icon(&ui::BOOKMARK, 12.)
                                            .color(kit.c.text_accent)
                                            .label("Bookmarked")
                                    })),
                            )
                            .child(
                                ui::caption(&turn.detail, &kit)
                                    .spans(spans(&turn.detail))
                                    .truncate(),
                            ),
                    )
                    .key(format!("choose-{}", turn.key))
                    .role("button")
                    .label(&turn.label)
                    .focusable(true)
                    .focus_ring(1.5, 0., kit.c.border_focus)
                    .disabled(loading || creating)
                    .on_press_tx(move |s: &mut Workspace, tx| select(s, &target[i], route, tx)),
                )
            },
        );
    body = body.child(
        col()
            .w_full()
            .grow(1.)
            .min_h(0.)
            .key("timeline-scroll")
            .scroll(ScrollSpec {
                stick_bottom: false,
            })
            .child(list)
            .scroll_bar(k)
            .on_mount(reveal_current),
    );
    if let Some(error) = picker
        .and_then(|p| p.error.as_ref())
        .or(session.error.as_ref())
    {
        body = body.child(ui::caption(error, k).color(k.c.danger.fg).wrap());
    }
    let status = if creating {
        if picker.is_some_and(|p| p.action == HistoryAction::Rewind) {
            "Rewinding…".into()
        } else {
            "Creating branch…".into()
        }
    } else if loading {
        "Loading turns…".into()
    } else {
        format!("{count} turn{}", if count == 1 { "" } else { "s" })
    };
    let mut footer = row()
        .w_full()
        .center_y()
        .gap(4.)
        .child(ui::caption(status, k).grow(1.));
    let older = picker.map_or(session.next_cursor().is_some(), |p| p.has_older());
    if older || picker.is_some_and(|p| p.error.is_some()) {
        let history = b.action.is_some();
        footer = footer.child(
            Button::new(if older {
                "Earlier turns"
            } else {
                "Reload turns"
            })
            .variant(ButtonVariant::GhostMuted)
            .disabled(loading || creating)
            .on_press(move |s: &mut Workspace| {
                let l = live_mut(s);
                if l.panels.route_id() != route {
                    return;
                }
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
            .key("timeline-earlier"),
        );
    }
    body.child(ui::divider(k)).child(footer)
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
    let rows = b.rows(l);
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
