use caelum_core::application::{
    ExternalSession,
    presentation::{ActivityKind, activity},
};
use rune::{El, col, row};
use rune_kit::{ButtonVariant, Kit};

use crate::composer::chrome::{self, Draft};
use crate::context::EditMenu;
use crate::ui::Button;
use crate::{
    Workspace,
    composer::turn::{self, Stop, Submit},
    ui,
};

use super::{live, live_mut};

pub(super) fn quote(s: &mut Workspace, tx: &mut rune::Tx, text: &str) {
    let l = live_mut(s);
    let Some(owner) = Draft::current(l) else {
        return;
    };
    let (key, editor) = match &owner {
        Draft::Session(i) => (
            l.composer_key(*i),
            l.commands
                .side_editors
                .get_mut(i)
                .or_else(|| l.drafts.get_mut(*i)),
        ),
        Draft::Boat(_, thread) => (format!("remote-draft-{thread}"), owner.text_mut(l)),
        Draft::Home(_) => return,
    };
    let Some(editor) = editor else { return };
    let mut quote = String::new();
    if !editor.text.is_empty() && !editor.text.ends_with("\n\n") {
        quote.push_str(if editor.text.ends_with('\n') {
            "\n"
        } else {
            "\n\n"
        });
    }
    for line in text.lines() {
        quote.push_str("> ");
        quote.push_str(line);
        quote.push('\n');
    }
    quote.push('\n');
    editor.set_caret(editor.text.len());
    editor.insert(&quote);
    l.focus();
    tx.focus_when_shown(key, false);
    crate::completion::changed(s, tx);
}

pub fn composer(s: &Workspace, k: &Kit, padding: f32, wide: bool, layers: &mut Vec<El>) -> El {
    let l = live(s);
    let Some(owner) = Draft::current(l) else {
        return col();
    };
    let index = match &owner {
        Draft::Session(index) => Some(*index),
        Draft::Boat(..) => None,
        Draft::Home(_) => return col(),
    };
    let external = index.and_then(|i| external_bar(s, i, k));
    if let Some(index) = index {
        if let Some(prompt) = crate::questions::active(l, index) {
            return crate::questions::view(s, k, index, prompt, padding, external);
        }
        if l.commands.side_editors.contains_key(&index) {
            return crate::commands::side_view(s, k, index, padding);
        }
    } else if let Some(setup) = crate::remote::setup_dock(s, k, padding) {
        return setup;
    }
    let Some(draft) = owner.text(l) else {
        return col();
    };
    let Some(scroll) = owner.scroll_state(l) else {
        return col();
    };
    crate::completion::overlay(s, k, layers);
    let queued = index.is_some_and(|i| l.app.will_queue(i));
    let (key, context_key) = match &owner {
        Draft::Session(i) => (format!("live-draft-{i}"), format!("composer-context-{i}")),
        Draft::Boat(_, thread) => (
            format!("remote-draft-{thread}"),
            format!("composer-context-remote-{thread}"),
        ),
        Draft::Home(_) => unreachable!(),
    };
    let edit_owner = owner.clone();
    let mut input = crate::composer::message(
        k,
        draft,
        if queued {
            "Queue a follow-up…"
        } else {
            "Ask anything…"
        },
        if index.is_none() {
            "Enter to send · Shift+Enter for a new line"
        } else if owner.provider(l).supports_skills() {
            "Use / for commands, @ for files, # for PRs, $ for skills."
        } else {
            "Use / for commands, @ for files, # for PRs."
        },
    )
    .edit_menu_changed(
        key,
        move |s| edit_owner.text_mut(live_mut(s)),
        crate::completion::changed,
    )
    .transition(rune::Transition::none());
    let strip_gap = 4.0;
    let strip = index.and_then(|i| crate::subagents::composer_strip(s, k, i));
    let strip_space = strip
        .as_ref()
        .and_then(|_| rune::memo::window_layout("subagents-composer-strip"))
        .map_or(0.0, |r| r[3] + strip_gap);
    let context = col()
        .key(context_key.clone())
        .transition(rune::Transition::none())
        .w_full()
        .max_h((280.0 - strip_space).clamp(0.0, 180.0))
        .gap(6.0)
        .children(crate::split::composer_target_bar(s, k))
        .children(external);
    let (context, actions, usage) = if let Some(index) = index {
        input = attachments(input, index);
        session_context(s, k, index, wide, context, strip.is_some())
    } else {
        let Some((context, actions)) = crate::remote::turn_context(s, k, context) else {
            return col();
        };
        (context, actions, None)
    };
    let card = ui::composer_card(
        s,
        col()
            .w_full()
            .gap(strip_gap)
            .children(strip)
            .child(crate::composer::editor(
                s,
                &context_key,
                input,
                strip_space,
                scroll,
                l.composer.selected.as_ref() == Some(&owner),
            )),
        chrome::toolbar(s, k, actions, usage),
        context,
        k,
    );
    chrome::dock(s, k, card, Some(padding), layers)
}

fn attachments(input: El, index: usize) -> El {
    input
        .on_input_paste(move |s: &mut Workspace, content, _| {
            if let Some(image) = content.image() {
                live_mut(s).app.attach_image(
                    index,
                    "Pasted image.png".into(),
                    image.png().to_vec(),
                );
                return true;
            }
            let l = live_mut(s);
            let draft = &l.drafts[index];
            let (start, end) = draft.range();
            l.app.sessions[index].sync_draft_text(&draft.text);
            if l.app
                .paste_text(index, start..end, content.text())
                .is_some()
            {
                l.schedule();
            }
            false
        })
        .on_drop_files(move |s: &mut Workspace, paths, _| {
            let project = live_mut(s).app.sessions[index].scope.project.clone();
            for path in paths {
                match path.strip_prefix(&project) {
                    Ok(path) => live_mut(s)
                        .app
                        .attach_file(index, path.to_string_lossy().into_owned()),
                    Err(_) => live_mut(s).app.sessions[index].attachment_error(
                        path.to_string_lossy().into_owned(),
                        "Drop files from this session’s project".into(),
                    ),
                }
            }
        })
}

fn session_context(
    s: &Workspace,
    k: &Kit,
    index: usize,
    wide: bool,
    context: El,
    has_strip: bool,
) -> (El, El, Option<El>) {
    let live = live(s);
    let session = &live.app.sessions[index];
    let draft = &live.drafts[index];
    let queued = live.app.will_queue(index);
    let can_submit = crate::remote::native::ready(live)
        && !crate::composer::voice::busy(live)
        && session.can_submit()
        && (queued || session.can_send())
        && (!draft.text.trim().is_empty() || !session.attachments.is_empty());
    let send_now = (queued && can_submit && session.can_send_now()).then(|| turn::SendNow {
        index,
        help: turn::send_now_help(session),
    });
    let actions = turn::controls(
        k,
        "",
        Some(if queued { Submit::Queue } else { Submit::Send }),
        can_submit,
        (session.interactive() && (session.working() || session.stopping())).then(|| Stop {
            stopping: session.stopping(),
            finishing: false,
            label: if session.external().is_some() {
                "Cancel turn"
            } else {
                "Stop generation"
            },
        }),
        send_now,
    );
    let shells = crate::shells::view(s, k, index);
    let has_queue = !session.queue.is_empty() || !session.inbox.items.is_empty();
    let activity = activity(session, live.app.needs_input(session))
        .filter(|a| {
            // Task counts already describe the generic working state. The
            // queue has its own header; preserve its progress and any foreground work.
            let redundant = has_strip
                && !has_queue
                && !session.submitting()
                && a.kind == ActivityKind::Working
                && session.conversation.foreground_entry().is_none();
            !redundant
                && a.kind != ActivityKind::Input
                && (a.kind != ActivityKind::Background || shells.is_none())
        })
        .map(|a| crate::activity::indicator(&a, session.options.agent.as_deref(), k));
    let status = if has_queue {
        Some(crate::panels::queue_section(s, k, index, activity))
    } else {
        activity.map(El::w_full)
    };
    let context = context
        .scroll_margin(if has_queue || session.shells.len() > 1 {
            28.
        } else {
            0.
        })
        .children(crate::worktree::setup_banner(s, k, &session.scope.project))
        .children(crate::composer::overlap::warning(live, index, k))
        .children(status)
        .children(crate::activity::background(live, index, k))
        .children(shells)
        .child(crate::panels::composer_context(s, k, index));
    let pinned = crate::remote::pinned_for_project(s, k, &session.scope.project);
    let meter = crate::panels::context_pill(s, k, index, wide);
    let usage = (pinned.is_some() || meter.is_some())
        .then(|| row().center_y().gap(5.).children(pinned).children(meter));
    (context, actions, usage)
}

fn external_bar(s: &Workspace, index: usize, k: &Kit) -> Option<El> {
    let session = live(s).app.sessions.get(index)?;
    let mode = session.external()?;
    let key = session.key()?;
    let detached = mode == ExternalSession::Detached;
    let label = match mode {
        ExternalSession::Connecting => "Connecting…",
        _ if session.disconnected => "Disconnected",
        ExternalSession::Interactive => "Live · Interactive",
        ExternalSession::Observing => "Live · View only",
        ExternalSession::Detached if !session.loaded() => "Detached",
        ExternalSession::Detached => "History only",
    };
    Some(
        row()
            .w_full()
            .center_y()
            .gap(6.)
            .child(
                ui::caption(label, k)
                    .min_w(0.)
                    .grow(1.)
                    .truncate()
                    .help(&key.id),
            )
            .child(
                Button::new(if detached { "Reattach" } else { "Detach" })
                    .variant(ButtonVariant::GhostMuted)
                    .disabled(session.submitting() || session.stopping())
                    .on_press(move |s: &mut Workspace| {
                        let l = live_mut(s);
                        if l.app.sessions.get(index).and_then(|s| s.key()).as_ref() != Some(&key) {
                            return;
                        }
                        if detached {
                            l.app.attach_external(key.clone());
                        } else {
                            l.app.detach_external(index);
                        }
                        l.schedule();
                    })
                    .build(k)
                    .key("external-session-action"),
            ),
    )
}
