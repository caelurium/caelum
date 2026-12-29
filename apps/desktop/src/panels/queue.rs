use rune::{Align, El, Key, TextEdit, col, row, text};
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
        let visible_waiting = crate::split::composer_target(live)
            .and_then(|i| live.app.sessions.get(i))
            .is_some_and(|s| s.waiting_resume().is_some())
            && live.panels.screen == crate::panels::Screen::Conversation;
        let now_sec = now / 1_000;
        let wake_at_ms = if visible_waiting {
            let next_second = now_sec.saturating_add(1).saturating_mul(1_000);
            deadline_ms.min(next_second)
        } else {
            deadline_ms
        };
        tx.wake_at_unix_key(
            crate::state::wake::AUTO_RESUME,
            i64::try_from(wake_at_ms).unwrap_or(i64::MAX),
        );
        live.panels.auto_resume_armed = true;
        if visible_waiting && live.panels.auto_resume_tick != Some(now_sec) {
            live.panels.auto_resume_tick = Some(now_sec);
            changed = true;
        }
    } else {
        if live.panels.auto_resume_armed {
            tx.cancel_wake(crate::state::wake::AUTO_RESUME);
            live.panels.auto_resume_armed = false;
        }
        live.panels.auto_resume_tick = None;
    }
    changed
}

fn queue_summary(s: &Workspace, k: &Kit, index: usize, open: bool, activity: Option<El>) -> El {
    let session = &live(s).app.sessions[index];
    let inbox = &session.inbox.items;
    let count = format!("{} queued", session.queue.len() + inbox.len());
    let waiting = session.waiting_resume();
    let paused = session.queue_paused() && !session.queue.is_empty();
    let (status, ink) = if let Some(waiting) = waiting {
        let now = caelum_core::application::presentation::now();
        let reason = if waiting.is_rate_limited() {
            "Rate-limited"
        } else {
            "Offline"
        };
        let remaining = format_countdown(waiting.remaining_ms(now));
        (format!("{reason} · Retry {remaining}"), k.c.warning.fg)
    } else if inbox.iter().any(|item| item.error().is_some()) {
        ("Needs attention".into(), k.c.danger.fg)
    } else if paused {
        ("Paused".into(), k.c.warning.fg)
    } else if !session.queue.is_empty() && session.error.is_some() {
        ("Needs attention".into(), k.c.danger.fg)
    } else if inbox.iter().any(|item| item.pending() && item.removing()) {
        ("Removing…".into(), k.c.text_muted)
    } else if inbox.iter().any(|item| item.pending()) {
        ("Saving…".into(), k.c.text_muted)
    } else {
        (String::new(), k.c.text_muted)
    };
    let title = if status.is_empty() {
        count.clone()
    } else {
        format!("{count} · {status}")
    };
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
                text(&status)
                    .font(k.ty.small_medium)
                    .color(ink)
                    .truncate()
                    .help_when_truncated(&status)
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
                text(if inline { &title } else { &count })
                    .font(k.ty.small_medium)
                    .color(fg)
                    .group_color(if inline { ink } else { k.c.text_base })
                    .help_when_truncated(&title)
                    .help_above()
                    .truncate()
                    .min_w(0.0),
            )
            .child(ui::disclosure(open, k)),
        k,
    )
    .key("toggle-queued-messages")
    .label(&title)
    .expanded(open)
    .focus_ring(1.5, -1.5, k.c.border_focus)
    .on_press(move |s: &mut Workspace| {
        let expanded = &mut live_mut(s).panels.expanded_queues;
        if !expanded.remove(&index) {
            expanded.insert(index);
        }
    });
    if !open || waiting.is_some() || session.queue.is_empty() {
        return header.child(toggle);
    }
    let action = if paused {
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
    let open = live(s).panels.expanded_queues.contains(&index);
    let status = queue_summary(s, k, index, open, activity);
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
            live(s).app.sessions[index]
                .waiting_resume()
                .map(|waiting| auto_resume_banner(waiting, index, k)),
        )
        .child(queued_messages(s, k, index));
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
    let content = text.trim_start();
    let first = content.lines().next().unwrap_or_default().trim_end();
    if first.is_empty()
        || (first.starts_with("<caelum-")
            && text[..text.len() - content.len()].ends_with("\n\n")
            && attachment_only(content))
    {
        return "Attached context";
    }
    first
}

// with_context appends one compact JSON line per kind, with images last.
// Check the framing without deserializing or walking the base64 payload.
fn attachment_only(mut content: &str) -> bool {
    loop {
        let Some((tag, body)) = content.split_once('\n') else {
            return false;
        };
        let (key, close) = match tag {
            "<caelum-file-context>" => ("\"files\":[{", "</caelum-file-context>"),
            "<caelum-pull-request-context>" => {
                ("\"pullRequests\":[{", "</caelum-pull-request-context>")
            }
            "<caelum-paste-context>" => ("\"items\":[{", "</caelum-paste-context>"),
            "<caelum-image-context>" => ("\"images\":[{", "</caelum-image-context>"),
            _ => return false,
        };
        let parts = if tag == "<caelum-image-context>" {
            body.rsplit_once('\n')
        } else {
            body.split_once('\n')
        };
        let Some((json, tail)) = parts else {
            return false;
        };
        let payload = json
            .strip_prefix("{\"version\":1,")
            .and_then(|s| s.strip_suffix("}]}"))
            .or_else(|| json.strip_prefix('{')?.strip_suffix("}],\"version\":1}"));
        if !payload.is_some_and(|s| s.starts_with(key)) {
            return false;
        }
        match tail.strip_prefix(close) {
            Some("") => return true,
            Some(rest) if rest.starts_with("\n\n") => content = &rest[2..],
            _ => return false,
        }
    }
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

fn queued_messages(s: &Workspace, k: &Kit, index: usize) -> El {
    let session = &live(s).app.sessions[index];
    let inbox = &session.inbox.items;
    let total = session.queue.len() + inbox.len();
    let mut list = col().w_full().role("list");
    for (position, item) in inbox.iter().enumerate() {
        let id = item.id.clone();
        let mut entry =
            message_row(&item.text, position + 1, total, k).key(format!("queued-inbox-{id}"));
        if item.pending() {
            entry = entry.child(ui::busy_icon(&ui::MATRIX, 12., k).mx(6.));
        }
        if item.error().is_some() {
            let retry = id.clone();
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
    for (position, queued) in session.queue.iter().enumerate() {
        list = list.child(
            message_row(&queued.text, inbox.len() + position + 1, total, k)
                .child(local_actions(s, k, index, position)),
        );
    }
    list
}

fn local_actions(s: &Workspace, k: &Kit, index: usize, position: usize) -> El {
    let l = live(s);
    let session = &l.app.sessions[index];
    let queue = &session.queue;
    // A provider update can drain the front of the queue between layout and press.
    let snapshot = std::rc::Rc::new(queue[position].clone());
    let send_now = snapshot.clone();
    let send_disabled = !crate::remote::native::ready(l) || !session.can_send_now();
    let mut actions = row().center_y().group_opacity(0., 1.).child(
        row_action(k, &crate::SEND, "Send now", send_disabled, move |s| {
            let l = live_mut(s);
            if l.app.sessions[index].queue.get(position) != Some(&*send_now) {
                return;
            }
            l.schedule();
            if l.app.send_queued_now(index, position)
                && l.app.sessions[index].queue.is_empty()
                && l.app.sessions[index].inbox.items.is_empty()
            {
                l.panels.expanded_queues.remove(&index);
            }
        })
        .help(crate::composer::turn::send_now_help(session))
        .key(format!("send-now-queued-{index}-{position}")),
    );
    if queue.len() > 1 {
        let reorder = |icon, label: &str, target: Option<usize>| {
            let expected = snapshot.clone();
            row_action(k, icon, label, target.is_none(), move |s| {
                let queue = &mut live_mut(s).app.sessions[index].queue;
                if let Some(target) = target
                    && target < queue.len()
                    && queue.get(position) == Some(&*expected)
                {
                    queue.swap(position, target);
                }
            })
        };
        actions = actions
            .child(
                reorder(
                    &glyphs::CHEVRON_UP,
                    "Move queued message earlier",
                    position.checked_sub(1),
                )
                .key(format!("move-queued-{index}-{position}")),
            )
            .child(
                reorder(
                    &glyphs::CHEVRON_DOWN,
                    "Move queued message later",
                    (position + 1 < queue.len()).then_some(position + 1),
                )
                .key(format!("move-queued-down-{index}-{position}")),
            );
    }
    let can_edit = move |s: &Workspace| {
        let l = live(s);
        let session = &l.app.sessions[index];
        l.drafts[index].text.is_empty() && session.attachments.is_empty() && session.attaching == 0
    };
    let edit = snapshot.clone();
    actions
        .child({
            let editable = can_edit(s);
            let button = row_action(k, &ui::EDIT, "Edit queued message", !editable, move |s| {
                if !can_edit(s) || live(s).app.sessions[index].queue.get(position) != Some(&*edit) {
                    return;
                }
                let l = live_mut(s);
                let queued = l.app.sessions[index].queue.remove(position);
                let (text, attachments) = caelum_core::application::split_context(&queued.text);
                l.drafts[index] = TextEdit::new(text);
                l.app.sessions[index].attachments = attachments.into();
                l.app.sessions[index].options = queued.options;
                l.app.options_changed(index);
                l.panels.expanded_queues.remove(&index);
                l.drafts[index].focused = true;
            })
            .key(format!("edit-queued-{index}-{position}"));
            if editable {
                button
            } else {
                button.help("Clear the current draft to edit this queued message")
            }
        })
        .child(
            row_action(
                k,
                &glyphs::CLOSE,
                "Remove queued message",
                false,
                move |s| {
                    let queue = &mut live_mut(s).app.sessions[index].queue;
                    if queue.get(position) == Some(&*snapshot) {
                        queue.remove(position);
                    }
                },
            )
            .key(format!("remove-local-queued-{index}-{position}")),
        )
}

fn auto_resume_banner(
    waiting: &caelum_core::application::WaitingResume,
    index: usize,
    k: &Kit,
) -> El {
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
