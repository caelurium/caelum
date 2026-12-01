use super::{ActionTone, Tab, Workspace, action_button, live, live_mut};
use crate::{context::EditMenu, ui};
use caelum_core::application::swarm::{
    MailState, Message, MessageId, MessageKind, MessageStatus, Peer, Run,
};
use rune::{El, GrowthSpec, ScrollSpec, TextEdit, col, el, row, text};
use rune_kit::{Kit, ScrollBar};
use std::{
    cell::RefCell,
    cmp::Reverse,
    collections::BTreeMap,
    rc::Rc,
    sync::{Arc, Weak},
};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Scope {
    #[default]
    All,
    Worker(usize, Direction),
    Thread(u64),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Direction {
    Both,
    From,
    To,
}

impl Scope {
    fn includes(self, m: &Message) -> bool {
        match self {
            Self::All => true,
            Self::Worker(slot, direction) => {
                direction != Direction::To && m.from.slot == slot
                    || direction != Direction::From && m.to.is_some_and(|p| p.slot == slot)
            }
            Self::Thread(r) => m.id == MessageId::Note(r) || m.reply_to == Some(r),
        }
    }
}

#[derive(Default)]
pub(super) struct State {
    pub(super) search: TextEdit,
    scope: Scope,
    expanded: Option<MessageId>,
    cache: RefCell<Cache>,
}

#[derive(Default)]
struct Cache {
    run: Weak<Run>,
    scope: Scope,
    query: String,
    rows: Rc<Rows>,
}

#[derive(Default)]
struct Rows {
    version: u64,
    messages: Vec<Message>,
    replies: BTreeMap<u64, usize>,
}

impl State {
    fn rows(&self, run: &Arc<Run>) -> Rc<Rows> {
        let mut c = self.cache.borrow_mut();
        let snapshot = Arc::downgrade(run);
        let query = self.search.text.trim();
        if !snapshot.ptr_eq(&c.run) || self.scope != c.scope || query != c.query {
            let needle = query.to_lowercase();
            let mut rows = Rows {
                version: c.rows.version.wrapping_add(1),
                ..Default::default()
            };
            for m in run.messages() {
                if let Some(r) = m.reply_to {
                    *rows.replies.entry(r).or_default() += 1;
                }
                if self.scope.includes(&m)
                    && (needle.is_empty() || m.text.to_lowercase().contains(&needle))
                {
                    rows.messages.push(m);
                }
            }
            if let Scope::Thread(r) = self.scope {
                rows.messages
                    .sort_unstable_by_key(|m| (m.id != MessageId::Note(r), m.id));
            } else {
                rows.messages
                    .sort_unstable_by_key(|m| Reverse((m.at, m.id)));
            }
            *c = Cache {
                run: snapshot,
                scope: self.scope,
                query: query.to_owned(),
                rows: Rc::new(rows),
            };
        }
        c.rows.clone()
    }
}

fn set_scope(s: &mut Workspace, scope: Scope) {
    let st = &mut live_mut(s).swarm.messages;
    st.scope = scope;
    st.expanded = None;
    st.search.clear();
}

pub(super) fn for_worker(s: &mut Workspace, slot: usize) {
    let st = &mut live_mut(s).swarm;
    st.tab = Tab::Messages;
    st.inspecting = None;
    set_scope(s, Scope::Worker(slot, Direction::Both));
}

fn toolbar(st: &State, k: &Kit) -> El {
    let search = ui::field(
        &st.search,
        "Search swarm messages",
        "Search message text…",
        k,
    )
    .edit_menu("swarm-message-search", |s| {
        Some(&mut live_mut(s).swarm.messages.search)
    });
    let mut bar = col().w_full().gap(4.).child(search);
    if st.scope == Scope::All {
        return bar;
    }
    let mut filters = row().w_full().center_y().gap(4.).flex_wrap();
    match st.scope {
        Scope::Worker(slot, direction) => {
            filters = filters.child(ui::caption(format!("Worker #{}", slot + 1), k));
            for (d, label) in [
                (Direction::Both, "Both"),
                (Direction::From, "From"),
                (Direction::To, "To"),
            ] {
                filters = filters.child(
                    action_button(
                        label,
                        None,
                        if d == direction {
                            ActionTone::Accent
                        } else {
                            ActionTone::Neutral
                        },
                        false,
                        k,
                    )
                    .focus_selected(d == direction)
                    .on_press(move |s: &mut Workspace| {
                        live_mut(s).swarm.messages.scope = Scope::Worker(slot, d)
                    })
                    .key(format!("swarm-messages-{label}")),
                );
            }
        }
        Scope::Thread(r) => {
            filters = filters.child(ui::caption(format!("Question @{r} and linked replies"), k))
        }
        Scope::All => unreachable!(),
    }
    bar = bar.child(
        filters.child(el().grow(1.)).child(
            action_button("All messages", None, ActionTone::Neutral, false, k)
                .on_press(|s: &mut Workspace| set_scope(s, Scope::All))
                .key("swarm-messages-all"),
        ),
    );
    bar
}

fn key(id: MessageId) -> String {
    match id {
        MessageId::Note(r) => format!("swarm-message-note-{r}"),
        MessageId::Handoff(f, t) => format!("swarm-message-handoff-{f}-{t}"),
        MessageId::Prerequisite { from, to, attempt } => {
            format!("swarm-message-evidence-{from}-{to}-{attempt}")
        }
    }
}

fn participant(s: &Workspace, lead: usize, run: &Run, p: Peer, compact: bool, k: &Kit) -> El {
    let slot = p.slot;
    let Some(w) = run.workers.get(slot) else {
        return ui::caption("Unknown worker", k);
    };
    let attempt = p.attempt.map_or_else(String::new, |a| format!(".{a}"));
    let name = format!("{} #{}{attempt}", w.role.label(), slot + 1);
    let host = run.setup.placement(slot).map(|r| r.name.as_str());
    let title = if let Some(host) = host.filter(|_| !compact) {
        format!("{name} · {host}")
    } else {
        name.clone()
    };
    let body = text(title)
        .font(k.ty.small_medium)
        .color(k.c.text_accent)
        .truncate();
    if live(s).app.swarm_child(lead, slot).is_none() {
        return body.color(k.c.text_muted);
    }
    k.interactive(body)
        .role("button")
        .focusable(true)
        .focus_ring(1.5, 0., k.c.border_focus)
        .label(format!("Open {name} transcript"))
        .help(format!("{} · {}", w.title, host.unwrap_or("Lead checkout")))
        .on_press(move |s: &mut Workspace| super::inspect::open(s, lead, slot))
        .key(format!("swarm-message-worker-{slot}"))
}

fn message_row(
    s: &Workspace,
    lead: usize,
    m: &Message,
    replies: &BTreeMap<u64, usize>,
    compact: bool,
    k: &Kit,
) -> El {
    let l = live(s);
    let Some(run) = l.app.sessions.get(lead).and_then(|s| s.swarm.run.as_ref()) else {
        return el();
    };
    let time = m.at.map_or_else(
        || "—".into(),
        |at| {
            let sec = at.saturating_sub(run.started) / 1000;
            format!("{:02}:{:02}", sec / 60, sec % 60)
        },
    );
    let (label, tone) = match m.status {
        MessageStatus::Posted => ("Posted to notebook", k.c.text_muted),
        MessageStatus::Pending => ("Pending", k.c.text_muted),
        MessageStatus::Sending => ("Sending", k.c.text_accent),
        MessageStatus::ServiceAccepted => ("Accepted by service", k.c.success.fg),
        MessageStatus::Unconfirmed => ("Delivery unconfirmed", k.c.warning.fg),
        MessageStatus::NotDelivered => ("Not delivered", k.c.text_muted),
        MessageStatus::InAssignment => ("In assignment", k.c.success.fg),
    };
    let kind = match m.kind {
        MessageKind::Claim => "Claim",
        MessageKind::Finding => "Finding",
        MessageKind::Question => "Question",
        MessageKind::Answer => "Answer",
        MessageKind::Handoff => "Handoff",
        MessageKind::Prerequisite => "Prerequisite evidence",
    };
    let thread = match (m.kind, m.id) {
        (MessageKind::Question, MessageId::Note(r)) => {
            let count = replies.get(&r).copied().unwrap_or(0);
            Some((
                r,
                format!(
                    "Question @{r} · {count} linked {}",
                    if count == 1 { "reply" } else { "replies" }
                ),
            ))
        }
        _ => m.reply_to.map(|r| (r, format!("Answer to @{r}"))),
    };
    let mut meta = row()
        .w_full()
        .center_y()
        .gap(7.)
        .child(
            ui::caption(time, k)
                .help("Time since launch; a dash means the posting time was not recorded"),
        )
        .child(if let Some((r, title)) = thread {
            k.interactive(text(title).font(k.ty.small_medium).color(k.c.text_accent))
                .role("button")
                .focusable(true)
                .label(format!("Open thread @{r}"))
                .on_press(move |s: &mut Workspace| set_scope(s, Scope::Thread(r)))
                .key(format!("swarm-thread-{r}"))
        } else {
            text(kind).font(k.ty.small_medium).color(k.c.text_muted)
        });
    if m.earlier_attempt {
        meta = meta.child(ui::caption("Earlier attempt", k));
    }
    meta = meta
        .child(el().grow(1.))
        .child(ui::caption(label, k).color(tone));
    let route = row()
        .w_full()
        .center_y()
        .gap(6.)
        .child(participant(s, lead, run, m.from, compact, k))
        .child(ui::caption("→", k))
        .child(m.to.map_or_else(
            || {
                ui::caption(
                    if m.kind == MessageKind::Question {
                        "Any available explorer"
                    } else {
                        "Shared notebook"
                    },
                    k,
                )
            },
            |p| participant(s, lead, run, p, compact, k),
        ));
    let mut body = col().w_full().gap(4.).py(8.).child(meta).child(route);
    let expanded = l.swarm.messages.expanded == Some(m.id);
    if m.text.chars().nth(220).is_some() || m.text.lines().count() > 3 {
        let id = m.id;
        let snippet = if expanded {
            m.text.to_string()
        } else {
            format!(
                "{}…",
                m.text
                    .lines()
                    .take(3)
                    .flat_map(|s| s.chars().chain([' ']))
                    .take(220)
                    .collect::<String>()
                    .trim_end()
            )
        };
        body = body
            .child(text(snippet).font(k.ty.ui).color(k.c.text_base).wrap())
            .child(
                action_button(
                    if expanded {
                        "Show less"
                    } else {
                        "Show full message"
                    },
                    None,
                    ActionTone::Neutral,
                    false,
                    k,
                )
                .self_start()
                .on_press(move |s: &mut Workspace| {
                    live_mut(s).swarm.messages.expanded = (!expanded).then_some(id)
                }),
            );
    } else {
        body = body.child(
            text(m.text.as_ref())
                .font(k.ty.ui)
                .color(k.c.text_base)
                .wrap(),
        );
    }
    if let Some((to, a)) = m.to.zip(m.also_in_assignment) {
        body = body.child(ui::caption(
            format!("Also included in #{}.{a}’s assignment", to.slot + 1),
            k,
        ));
    }
    if let Some(work) = m.work {
        let state = match work {
            MailState::Queued => "Queued for follow-up",
            MailState::Claimed => "Handling follow-up",
            MailState::Handled => "Follow-up complete",
            MailState::NoReply => "No confirmed answer",
            MailState::Unconfirmed => "Follow-up unconfirmed",
            MailState::Unavailable => "No available recipient",
        };
        body = body.child(ui::caption(state, k));
        if let Some(reply) = &m.followup_reply {
            body = body.child(ui::caption(format!("Reply: {reply}"), k).wrap());
        }
    }
    col().w_full().child(body).child(ui::divider(k))
}

pub(super) fn view(s: &Workspace, lead: usize, compact: bool, k: &Kit) -> El {
    let l = live(s);
    let run = l.app.sessions[lead].swarm.run.as_ref().unwrap();
    let st = &l.swarm.messages;
    let list = st.rows(run);
    let bar = toolbar(st, k);
    let pane = col().w_full().grow(1.).min_h(0.).gap(5.).child(bar);
    let count = list.messages.len();
    if count == 0 {
        return pane.child(if st.scope == Scope::All && st.search.text.trim().is_empty() {
            ui::empty("No shared messages yet", "Notebook posts, directed findings and accepted prerequisite evidence appear here.", k)
        } else {
            ui::empty("No matching messages", "Try another search or worker filter.", k)
        });
    }
    let keys = list.clone();
    let version = list.version;
    let kit = k.clone();
    let clearance = crate::composer::clearance();
    let rows = col()
        .w_full()
        .growth(GrowthSpec::default())
        .virtual_rows(
            count + 1,
            78.,
            move |_: &Workspace, n| {
                keys.messages
                    .get(n)
                    .map_or_else(|| "swarm-messages-tail".into(), |m| key(m.id).into())
            },
            move |s: &Workspace, n| {
                list.messages.get(n).map_or_else(
                    || el().w_full().h(clearance),
                    |m| message_row(s, lead, m, &list.replies, compact, &kit),
                )
            },
        )
        .virtual_rows_version((&run.id, version));
    pane.child(
        col()
            .key("swarm-messages")
            .w_full()
            .grow(1.)
            .min_h(0.)
            .scroll(ScrollSpec {
                stick_bottom: false,
            })
            .child(rows)
            .scroll_bar(k),
    )
}
