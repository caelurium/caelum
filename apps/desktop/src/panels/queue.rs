use caelum_core::application::{QueuedPrompt, Session, WaitingResume};
use rune::{Align, El, Key, TextEdit, col, row, text};
use rune_kit::{ButtonVariant, Kit, glyphs};
use std::{borrow::Cow, rc::Rc};

use crate::live::{Live, live, live_mut};
use crate::ui::Button;
use crate::{Workspace, quiet_button, ui};

use super::label;

pub fn poll_auto_resume(live: &mut Live, now: u64, tx: &mut rune::Tx) -> bool {
    live.panels.expanded_queues.retain(|&index| {
        live.app
            .sessions
            .get(index)
            .is_some_and(|s| !s.queue.is_empty() || !s.inbox.items.is_empty())
    });
    let mut changed = false;
    let poll = live.app.poll_auto_resume(now);
    if poll.resumed > 0 {
        live.schedule();
        changed = true;
    }
    if let Some(deadline_ms) = poll.next_deadline_ms {
        let remaining = deadline_ms.saturating_sub(now);
        let visible_waiting = crate::split::composer_target(live)
            .and_then(|i| live.app.sessions.get(i))
            .is_some_and(|s| s.waiting_resume().is_some())
            && live.panels.screen == crate::panels::Screen::Conversation;
        let wake_ms = if visible_waiting {
            remaining.clamp(250, 1_000)
        } else {
            remaining.max(250)
        };
        tx.wake_after(std::time::Duration::from_millis(wake_ms));
        let now_sec = now / 1_000;
        if visible_waiting && live.panels.auto_resume_tick != Some(now_sec) {
            live.panels.auto_resume_tick = Some(now_sec);
            changed = true;
        }
    } else {
        live.panels.auto_resume_tick = None;
    }
    changed
}

fn queue_status(session: &Session, k: &Kit) -> (Cow<'static, str>, rune::Color) {
    if let Some(waiting) = session.waiting_resume() {
        let now = caelum_core::application::presentation::now();
        let reason = if waiting.is_rate_limited() {
            "Rate-limited"
        } else {
            "Offline"
        };
        let remaining = format_countdown(waiting.remaining_ms(now));
        return (
            format!("{reason} · Retry {remaining}").into(),
            k.c.warning.fg,
        );
    }
    let mut pending = "";
    for item in &session.inbox.items {
        if item.error().is_some() {
            return ("Needs attention".into(), k.c.danger.fg);
        }
        if item.pending() {
            if item.removing() {
                pending = "Removing…";
            } else if pending.is_empty() {
                pending = "Saving…";
            }
        }
    }
    if !session.queue.is_empty() {
        if session.queue_paused() {
            return ("Paused".into(), k.c.warning.fg);
        }
        if session.error.is_some() {
            return ("Needs attention".into(), k.c.danger.fg);
        }
    }
    (pending.into(), k.c.text_muted)
}

fn queue_summary(session: &Session, k: &Kit, index: usize, open: bool, activity: Option<El>) -> El {
    let count = format!("{} queued", session.queue.len() + session.inbox.items.len());
    let (status, ink) = queue_status(session, k);
    let title = (!status.is_empty()).then(|| format!("{count} · {status}"));
    let title = title.as_deref().unwrap_or(&count);
    // Keep the count anchored at the right. Use the activity slot for
    // queue status only when there isn't a running turn to show there.
    let inline = activity.is_some() && !status.is_empty();
    let leading = activity.unwrap_or_else(|| {
        if status.is_empty() {
            return rune::el();
        }
        row()
            .center_y()
            .px(6.)
            .gap(6.)
            .a11y_hidden()
            .child(rune::el().size(6., 6.).radius(3.).fill(ink))
            .child(
                text(status.as_ref())
                    .font(k.ty.small_medium)
                    .color(ink)
                    .truncate()
                    .help_when_truncated(status.as_ref())
                    .help_above(),
            )
    });
    let header = row()
        .w_full()
        .center_y()
        .gap(6.)
        .child(leading.grow(1.).min_w(0.));
    let fg = if inline {
        ink
    } else if open {
        k.c.text_base
    } else {
        k.c.text_muted
    };
    let toggle = ui::inline_action(
        row()
            .center_y()
            .gap(4.0)
            .h(24.0)
            .px(8.0)
            .radius(k.radius.md)
            .child(
                text(if inline { title } else { &count })
                    .font(k.ty.small_medium)
                    .color(fg)
                    .group_color(if inline { ink } else { k.c.text_base })
                    .help_when_truncated(title)
                    .help_above()
                    .truncate()
                    .min_w(0.0),
            )
            .child(ui::disclosure(open, k)),
        k,
    )
    .key("toggle-queued-messages")
    .label(title)
    .expanded(open)
    .focus_ring(1.5, -1.5, k.c.border_focus)
    .on_press(move |s: &mut Workspace| {
        let expanded = &mut live_mut(s).panels.expanded_queues;
        if !expanded.remove(&index) {
            expanded.insert(index);
        }
    });
    if !open || session.waiting_resume().is_some() || session.queue.is_empty() {
        return header.child(toggle);
    }
    let action = if session.queue_paused() {
        Button::new("Resume")
            .variant(ButtonVariant::GhostMuted)
            .on_press(move |s: &mut Workspace| live_mut(s).app.resume_queue(index))
            .build(k)
            .label("Resume queued messages")
            .key("resume-queued-messages")
    } else {
        Button::new("Pause")
            .variant(ButtonVariant::GhostMuted)
            .on_press(move |s: &mut Workspace| live_mut(s).app.sessions[index].pause_queue())
            .build(k)
            .label("Pause queue")
            .key("pause-queued-messages")
    };
    header
        .child(action.h(24.).px(8.).focus_ring(1.5, -1.5, k.c.border_focus))
        .child(toggle)
}

pub fn queue_section(s: &Workspace, k: &Kit, index: usize, activity: Option<El>) -> El {
    let l = live(s);
    let session = &l.app.sessions[index];
    let open = l.panels.expanded_queues.contains(&index);
    let status = queue_summary(session, k, index, open, activity);
    // Keep the toggle on the same focus path when its rows appear.
    let section = col().w_full().key("composer-queue");
    if !open {
        return section.child(status);
    }
    let rows = col()
        .w_full()
        .key("queued-messages")
        .role("region")
        .label("Queued messages")
        .children(
            session
                .waiting_resume()
                .map(|waiting| auto_resume_banner(waiting, index, k)),
        )
        .child(queued_messages(l, k, index));
    let list = ui::composer_list(s, section, status.pb(4.), rows, k);
    list.on_key(move |s: &mut Workspace, ev, tx| {
        if ev.key != Key::Escape {
            return false;
        }
        live_mut(s).panels.expanded_queues.remove(&index);
        tx.focus("toggle-queued-messages", true);
        true
    })
}

pub fn composer_context(s: &Workspace, k: &Kit, index: usize) -> El {
    let mut context = col().w_full().gap(4.0);
    if let Some(error) = live(s).app.persistence_error() {
        context = context.child(label(error, k).color(k.c.danger.fg).role("alert"));
    }
    context.child(crate::composer::attachments(s, k, index))
}

pub(crate) fn queued_preview(text: &str) -> &str {
    text.lines()
        .next()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .unwrap_or("Attached context")
}

fn message_row(prompt: &str, number: usize, total: usize, k: &Kit) -> El {
    let preview = queued_preview(prompt);
    row()
        .w_full()
        .h(28.)
        .pr(6.)
        .gap(6.)
        .center_y()
        .role("listitem")
        .position_in_set(number, total)
        .hover_group()
        .hover_motion(k.motion.control, k.motion.control)
        .child(
            ui::metadata(number.to_string(), k)
                .w(18.)
                .align(Align::Center)
                .color(k.c.text_faint)
                .a11y_hidden(),
        )
        .child(
            text(preview)
                .font(k.ty.ui)
                .color(k.c.text_base)
                .truncate()
                .help_when_truncated(preview)
                .help_above()
                .grow(1.)
                .min_w(0.),
        )
}

fn row_action(
    k: &Kit,
    icon: &'static rune::Icon,
    label: &str,
    disabled: bool,
    press: impl Fn(&mut Workspace) + 'static,
) -> El {
    quiet_button(icon, label)
        .disabled(disabled)
        .on_press(press)
        .build(k)
        .focus_ring(1.5, -1.5, k.c.border_focus)
}

fn queued_messages(l: &Live, k: &Kit, index: usize) -> El {
    let session = &l.app.sessions[index];
    let inbox = &session.inbox.items;
    let total = session.queue.len() + inbox.len();
    let mut list = col().w_full().role("list");
    for (position, item) in inbox.iter().enumerate() {
        let mut entry = message_row(&item.text, position + 1, total, k)
            .key(format!("queued-inbox-{}", item.id));
        if item.pending() {
            entry = entry.child(ui::busy_icon(&ui::MATRIX, 12., k).mx(6.));
        }
        if item.error().is_some() {
            let retry = item.id.clone();
            entry = entry.child(
                Button::new("Retry")
                    .variant(ButtonVariant::GhostMuted)
                    .on_press(move |s: &mut Workspace| live_mut(s).app.retry_queued(index, &retry))
                    .build(k)
                    .h(24.0)
                    .px(8.0)
                    .focus_ring(1.5, -1.5, k.c.border_focus)
                    .key(format!("retry-queued-{}", item.id)),
            );
        }
        if !item.removing() {
            let id = item.id.clone();
            entry = entry.child(
                row_action(
                    k,
                    &glyphs::CLOSE,
                    "Remove queued message",
                    item.pending(),
                    move |s| {
                        live_mut(s).app.remove_queued(index, &id);
                    },
                )
                .group_opacity(0., 1.)
                .key(format!("remove-queued-{}", item.id)),
            );
        }
        list = list.child(entry);
        if let Some(error) = item.error() {
            let action = if item.removing() { "remove" } else { "queue" };
            list = list.child(
                ui::caption(format!("Couldn’t {action} message: {error}"), k)
                    .color(k.c.danger.fg)
                    .selectable(true)
                    .pl(24.)
                    .pb(4.)
                    .role("alert"),
            );
        }
    }
    if session.queue.is_empty() {
        return list;
    }
    let actions = LocalActions {
        index,
        count: session.queue.len(),
        send_disabled: !crate::remote::native::ready(l) || !session.can_send_now(),
        send_help: crate::composer::turn::send_now_help(session),
        editable: can_edit(l, index),
    };
    for (position, queued) in session.queue.iter().enumerate() {
        list = list.child(
            message_row(&queued.text, inbox.len() + position + 1, total, k)
                .child(actions.row(k, position, queued)),
        );
    }
    list
}

fn can_edit(l: &Live, index: usize) -> bool {
    let session = &l.app.sessions[index];
    l.drafts[index].text.is_empty() && session.attachments.is_empty() && session.attaching == 0
}

struct LocalActions {
    index: usize,
    count: usize,
    send_disabled: bool,
    send_help: &'static str,
    editable: bool,
}

impl LocalActions {
    fn row(&self, k: &Kit, position: usize, prompt: &QueuedPrompt) -> El {
        let index = self.index;
        // A provider update can drain the front of the queue between layout and press.
        let snapshot = Rc::new(prompt.clone());
        let checked = |action: fn(&mut Live, usize, usize)| {
            let expected = snapshot.clone();
            move |s: &mut Workspace| {
                let l = live_mut(s);
                if l.app
                    .sessions
                    .get(index)
                    .and_then(|s| s.queue.get(position))
                    == Some(expected.as_ref())
                {
                    action(l, index, position);
                }
            }
        };
        let mut actions = row().center_y().group_opacity(0., 1.).child(
            row_action(
                k,
                &crate::SEND,
                "Send now",
                self.send_disabled,
                checked(|l, index, position| {
                    l.schedule();
                    if l.app.send_queued_now(index, position)
                        && l.app.sessions[index].queue.is_empty()
                        && l.app.sessions[index].inbox.items.is_empty()
                    {
                        l.panels.expanded_queues.remove(&index);
                    }
                }),
            )
            .help(self.send_help)
            .key(format!("send-now-queued-{index}-{position}")),
        );
        if self.count > 1 {
            actions = actions
                .child(
                    row_action(
                        k,
                        &glyphs::CHEVRON_UP,
                        "Move queued message earlier",
                        position == 0,
                        checked(|l, index, position| {
                            if position > 0 {
                                l.app.sessions[index].queue.swap(position, position - 1);
                            }
                        }),
                    )
                    .key(format!("move-queued-{index}-{position}")),
                )
                .child(
                    row_action(
                        k,
                        &glyphs::CHEVRON_DOWN,
                        "Move queued message later",
                        position + 1 == self.count,
                        checked(|l, index, position| {
                            let queue = &mut l.app.sessions[index].queue;
                            if position + 1 < queue.len() {
                                queue.swap(position, position + 1);
                            }
                        }),
                    )
                    .key(format!("move-queued-down-{index}-{position}")),
                );
        }
        let mut edit = row_action(
            k,
            &ui::EDIT,
            "Edit queued message",
            !self.editable,
            checked(edit_queued),
        )
        .key(format!("edit-queued-{index}-{position}"));
        if !self.editable {
            edit = edit.help("Clear the current draft to edit this queued message");
        }
        actions.child(edit).child(
            row_action(
                k,
                &glyphs::CLOSE,
                "Remove queued message",
                false,
                checked(|l, index, position| {
                    l.app.sessions[index].queue.remove(position);
                }),
            )
            .key(format!("remove-local-queued-{index}-{position}")),
        )
    }
}

fn edit_queued(l: &mut Live, index: usize, position: usize) {
    if !can_edit(l, index) {
        return;
    }
    let queued = l.app.sessions[index].queue.remove(position);
    let (text, attachments) = caelum_core::application::split_context(&queued.text);
    l.drafts[index] = TextEdit::new(text);
    l.app.sessions[index].attachments = attachments.into();
    l.app.sessions[index].options = queued.options;
    l.app.options_changed(index);
    l.panels.expanded_queues.remove(&index);
    l.drafts[index].focused = true;
}

fn auto_resume_banner(waiting: &WaitingResume, index: usize, k: &Kit) -> El {
    let mut actions = row().w_full().flex_wrap().center_y().gap(6.0).child(
        Button::new("Retry now")
            .variant(ButtonVariant::Neutral)
            .on_press(move |s: &mut Workspace| {
                let l = live_mut(s);
                l.schedule();
                l.app.retry_auto_resume(index);
            })
            .build(k)
            .h(24.0)
            .px(8.0)
            .key("retry-auto-resume"),
    );
    if waiting.is_rate_limited() {
        actions = actions.child(
            Button::new("Switch model")
                .variant(ButtonVariant::GhostMuted)
                .on_press(move |s: &mut Workspace| {
                    if crate::split::composer_target(live(s)) == Some(index) {
                        crate::models::open(s, None);
                    }
                })
                .build(k)
                .h(24.0)
                .px(8.0)
                .key("switch-model-auto-resume"),
        );
    }
    actions = actions.child(
        Button::new("Cancel")
            .variant(ButtonVariant::GhostMuted)
            .on_press(move |s: &mut Workspace| {
                live_mut(s).app.cancel_auto_resume(index);
            })
            .build(k)
            .h(24.0)
            .px(8.0)
            .key("cancel-auto-resume"),
    );

    col()
        .key("auto-resume-banner")
        .w_full()
        .px(6.)
        .pb(4.)
        .gap(4.)
        .children(
            (!waiting.detail.trim().is_empty()).then(|| ui::caption(waiting.detail.trim(), k)),
        )
        .child(actions)
}

fn format_countdown(ms: u64) -> String {
    let secs = ms.div_ceil(1_000);
    if secs == 0 {
        "now".into()
    } else if secs < 60 {
        format!("in {secs}s")
    } else if secs < 3_600 {
        let mins = secs / 60;
        let rem = secs % 60;
        if rem == 0 {
            format!("in {mins}m")
        } else {
            format!("in {mins}m {rem}s")
        }
    } else {
        let hrs = secs / 3_600;
        let mins = (secs % 3_600) / 60;
        format!("in {hrs}h {mins}m")
    }
}
