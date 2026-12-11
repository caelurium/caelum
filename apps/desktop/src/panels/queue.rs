use rune::{El, Key, TextEdit, col, icon, row, text};
use rune_kit::{ButtonVariant, Kit, glyphs};

use crate::live::{live, live_mut};
use crate::ui::Button;
use crate::{Workspace, quiet_button, ui};

use super::label;

pub fn poll_auto_resume(live: &mut crate::live::Live, now: u64, tx: &mut rune::Tx) -> bool {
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

pub fn queue_summary(s: &Workspace, k: &Kit, index: usize) -> El {
    let l = live(s);
    let session = &l.app.sessions[index];
    let count = session.queue.len() + session.inbox.items.len();
    if count == 0 {
        return rune::el();
    }
    let waiting = session.waiting_resume();
    let failed = session
        .inbox
        .items
        .iter()
        .any(|item| item.error().is_some())
        || (!session.queue.is_empty() && session.error.is_some());
    let paused = session.queue_paused() && !session.queue.is_empty();
    let now = caelum_core::application::presentation::now();
    let title = if let Some(waiting) = waiting {
        let remaining = format_countdown(waiting.remaining_ms(now));
        if waiting.is_rate_limited() {
            format!("Rate-limited · Resumes in {remaining}")
        } else {
            format!("Waiting for network · {count} queued")
        }
    } else {
        let status = if failed {
            " · Needs attention"
        } else if paused {
            " · Paused"
        } else if session.inbox.items.iter().any(|item| item.pending()) {
            " · Saving…"
        } else {
            ""
        };
        format!("{count} queued{status}")
    };
    let open = l.panels.expanded_queues.contains(&index);
    let (fill, border, fg, icon_fg) = if failed {
        (
            k.alpha(k.c.danger.fg, 0.12),
            k.alpha(k.c.danger.fg, 0.28),
            k.c.danger.fg,
            k.c.danger.fg,
        )
    } else if waiting.is_some() || paused {
        (
            k.alpha(k.c.warning.fg, 0.12),
            k.alpha(k.c.warning.fg, 0.28),
            k.c.warning.fg,
            k.c.warning.fg,
        )
    } else if open {
        (
            ui::tonal_fill(k),
            rune::Color::TRANSPARENT,
            k.c.text_base,
            k.c.text_base,
        )
    } else {
        (
            k.c.layer_01,
            k.c.border_base,
            k.c.text_muted,
            k.c.icon_muted,
        )
    };
    let pill = k
        .interactive(
            row()
                .center_y()
                .gap(5.0)
                .h(24.0)
                .px(8.0)
                .radius(12.0)
                .fill(fill)
                .border(1.0, border)
                .child(icon(&ui::QUEUE, 12.0).color(icon_fg).a11y_hidden())
                .child(
                    text(&title)
                        .font(k.ty.small_medium)
                        .color(fg)
                        .truncate()
                        .min_w(0.0),
                )
                .child(ui::disclosure(open, k)),
        )
        .key("toggle-queued-messages")
        .role("button")
        .label(&title)
        .help(if open {
            "Hide queued messages"
        } else {
            "Show queued messages"
        })
        .expanded(open)
        .focusable(true)
        .focus_ring(1.5, 0.0, k.c.border_focus)
        .on_press(move |s: &mut Workspace| {
            let expanded = &mut live_mut(s).panels.expanded_queues;
            if !expanded.remove(&index) {
                expanded.insert(index);
            }
        })
        .on_key(move |s: &mut Workspace, ev, _| {
            ev.key == Key::Escape && live_mut(s).panels.expanded_queues.remove(&index)
        });
    let pause_action = (open && waiting.is_none() && !session.queue.is_empty()).then(|| {
        if paused {
            Button::new("Resume")
                .variant(ButtonVariant::GhostMuted)
                .on_press(move |s: &mut Workspace| live_mut(s).app.resume_queue(index))
                .build(k)
                .h(24.0)
                .px(8.0)
                .label("Resume queued messages")
                .key("resume-queued-messages")
        } else {
            Button::new("Pause")
                .variant(ButtonVariant::GhostMuted)
                .on_press(move |s: &mut Workspace| {
                    live_mut(s).app.sessions[index].pause_queue();
                })
                .build(k)
                .h(24.0)
                .px(8.0)
                .label("Pause queue")
                .key("pause-queued-messages")
        }
    });
    if let Some(action) = pause_action {
        row().center_y().gap(4.0).child(action).child(pill)
    } else {
        pill
    }
}

pub fn queue_details(s: &Workspace, k: &Kit, index: usize) -> Option<El> {
    let l = live(s);
    let session = &l.app.sessions[index];
    (l.panels.expanded_queues.contains(&index)
        && !(session.queue.is_empty() && session.inbox.items.is_empty()))
    .then(|| {
        queued_messages(s, k, index)
            .key("queued-messages")
            .role("region")
            .label("Queued messages")
            .on_key(move |s: &mut Workspace, ev, tx| {
                if ev.key == Key::Escape {
                    live_mut(s).panels.expanded_queues.remove(&index);
                    tx.focus("toggle-queued-messages", true);
                    return true;
                }
                false
            })
    })
}

pub fn composer_context(s: &Workspace, k: &Kit, index: usize) -> El {
    let mut context = col().w_full().gap(4.0);
    if let Some(error) = live(s).app.persistence_error() {
        context = context.child(label(error, k));
    }
    context.child(crate::composer::attachments(s, k, index))
}

pub(crate) fn queued_preview(text: &str) -> &str {
    text.lines()
        .next()
        .filter(|line| !line.trim().is_empty())
        .unwrap_or("Attached context")
}

fn queued_messages(s: &Workspace, k: &Kit, index: usize) -> El {
    let session = &live(s).app.sessions[index];
    let total = session.queue.len() + session.inbox.items.len();
    let waiting = session.waiting_resume();

    let mut list = col().w_full().gap(4.0);
    if let Some(waiting) = waiting {
        list = list.child(auto_resume_banner(waiting, total, index, k));
    }
    for item in &session.inbox.items {
        let id = item.id.clone();
        let retry = id.clone();
        let mut entry = row()
            .w_full()
            .min_h(32.0)
            .gap(6.0)
            .px(6.0)
            .py(2.0)
            .center_y()
            .child(
                label(
                    format!(
                        "{}{}",
                        if item.pending() {
                            "Saving… "
                        } else {
                            "Queued: "
                        },
                        queued_preview(&item.text)
                    ),
                    k,
                )
                .help(queued_preview(&item.text))
                .truncate()
                .grow(1.0)
                .min_w(0.0),
            )
            .child(
                Button::new("Remove")
                    .variant(ButtonVariant::GhostMuted)
                    .disabled(item.pending())
                    .on_press(move |s: &mut Workspace| {
                        let l = live_mut(s);
                        l.app.remove_queued(index, &id);
                    })
                    .build(k)
                    .h(24.0)
                    .px(6.0)
                    .key(format!("remove-queued-{}", item.id)),
            );
        let mut item_view = col().w_full().gap(4.0);
        if let Some(error) = item.error() {
            entry = entry.child(
                Button::new("Retry")
                    .variant(ButtonVariant::GhostMuted)
                    .disabled(item.pending())
                    .on_press(move |s: &mut Workspace| live_mut(s).app.retry_queued(index, &retry))
                    .build(k)
                    .h(24.0)
                    .px(8.0)
                    .key(format!("retry-queued-{}", item.id)),
            );
            item_view = item_view.child(queue_notice("Couldn't queue message", error, k));
        }
        list = list.child(item_view.child(entry));
    }
    if !session.queue.is_empty()
        && let Some(error) = &session.error
    {
        list = list.child(queue_notice("Queue needs attention", error, k));
    }
    let count = session.queue.len();
    for (position, queued) in session.queue.iter().enumerate() {
        // A provider update can drain the front of the queue between layout and press.
        let snapshot = std::rc::Rc::new(queued.clone());
        let earlier = snapshot.clone();
        let later = snapshot.clone();
        let edit = snapshot.clone();
        list = list.child(
            row()
                .w_full()
                .min_h(32.0)
                .center_y()
                .gap(6.0)
                .px(6.0)
                .py(3.0)
                .radius(6.0)
                .child(
                    text(format!("{}", position + 1))
                        .font(k.ty.mono)
                        .color(k.c.text_faint)
                        .w(16.0),
                )
                .child(
                    text(queued_preview(&queued.text))
                        .font(k.ty.small)
                        .color(k.c.text_base)
                        .help(queued_preview(&queued.text))
                        .truncate()
                        .grow(1.0)
                        .min_w(0.0),
                )
                .child(
                    quiet_button(&glyphs::CHEVRON_UP, "Move queued message earlier")
                        .disabled(position == 0)
                        .on_press(move |s: &mut Workspace| {
                            let queue = &mut live_mut(s).app.sessions[index].queue;
                            if position > 0 && queue.get(position) == Some(&*earlier) {
                                queue.swap(position, position - 1);
                            }
                        })
                        .build(k)
                        .key(format!("move-queued-{index}-{position}")),
                )
                .child(
                    quiet_button(&glyphs::CHEVRON_DOWN, "Move queued message later")
                        .disabled(position + 1 >= count)
                        .on_press(move |s: &mut Workspace| {
                            let queue = &mut live_mut(s).app.sessions[index].queue;
                            if position + 1 < queue.len() && queue.get(position) == Some(&*later) {
                                queue.swap(position, position + 1);
                            }
                        })
                        .build(k)
                        .key(format!("move-queued-down-{index}-{position}")),
                )
                .child(
                    Button::new("Edit")
                        .variant(ButtonVariant::GhostMuted)
                        .disabled(
                            !live(s).drafts[index].text.is_empty()
                                || !session.attachments.is_empty()
                                || session.attaching > 0,
                        )
                        .on_press(move |s: &mut Workspace| {
                            let live = live_mut(s);
                            if live.app.sessions[index].queue.get(position) == Some(&*edit)
                                && live.drafts[index].text.is_empty()
                                && live.app.sessions[index].attachments.is_empty()
                                && live.app.sessions[index].attaching == 0
                            {
                                let queued = live.app.sessions[index].queue.remove(position);
                                let (text, attachments) =
                                    caelum_core::application::split_context(&queued.text);
                                live.drafts[index] = TextEdit::new(text);
                                live.app.sessions[index].attachments = attachments;
                                live.app.sessions[index].options = queued.options;
                                live.app.options_changed(index);
                                live.panels.expanded_queues.remove(&index);
                                live.drafts[index].focused = true;
                            }
                        })
                        .build(k)
                        .h(24.0)
                        .px(6.0)
                        .key(format!("edit-queued-{index}-{position}")),
                )
                .child(
                    Button::new("Remove")
                        .variant(ButtonVariant::GhostMuted)
                        .on_press(move |s: &mut Workspace| {
                            let live = live_mut(s);
                            let queue = &mut live.app.sessions[index].queue;
                            if queue.get(position) == Some(&*snapshot) {
                                queue.remove(position);
                            }
                        })
                        .build(k)
                        .h(24.0)
                        .px(6.0)
                        .key(format!("remove-local-queued-{index}-{position}")),
                ),
        );
    }

    list.child(ui::divider(k).opacity(0.6).mt(4.0))
}

fn auto_resume_banner(
    waiting: &caelum_core::application::WaitingResume,
    total: usize,
    index: usize,
    k: &Kit,
) -> El {
    let now = caelum_core::application::presentation::now();
    let remaining = format_countdown(waiting.remaining_ms(now));
    let heading = if waiting.is_rate_limited() {
        format!("Resumes in {remaining} — rate limit active")
    } else {
        let turns = if total == 1 {
            "1 queued turn".into()
        } else {
            format!("{total} queued turns")
        };
        format!("Waiting for network — {turns} (retry in {remaining})")
    };
    let mut actions = row().w_full().center_y().gap(6.0).child(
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
        .padding(8.0)
        .gap(6.0)
        .radius(6.0)
        .fill(k.alpha(k.c.warning.fg, 0.10))
        .border(1.0, k.alpha(k.c.warning.fg, 0.24))
        .child(
            text(heading)
                .font(k.ty.small_medium)
                .color(k.c.warning.fg)
                .wrap(),
        )
        .children(
            (!waiting.detail.trim().is_empty())
                .then(|| ui::caption(waiting.detail.trim(), k).wrap()),
        )
        .child(actions)
}

fn queue_notice(title: &str, detail: &str, k: &Kit) -> El {
    ui::notice(title, detail, k)
        .gap(2.0)
        .padding(8.0)
        .radius(8.0)
        .role("alert")
}

fn format_countdown(ms: u64) -> String {
    let secs = ms.div_ceil(1_000);
    if secs == 0 {
        "now".into()
    } else if secs < 60 {
        format!("{secs}s")
    } else if secs < 3_600 {
        let mins = secs / 60;
        let rem = secs % 60;
        if rem == 0 {
            format!("{mins}m")
        } else {
            format!("{mins}m {rem}s")
        }
    } else {
        let hrs = secs / 3_600;
        let mins = (secs % 3_600) / 60;
        format!("{hrs}h {mins}m")
    }
}
