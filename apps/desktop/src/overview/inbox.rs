use super::{Target, choose, inspector, pull_requests, row_key, sessions};
use crate::{
    Workspace, checkouts, diagrams,
    live::{Live, live, live_mut},
    questions, theme, ui,
};
use caelum_core::{
    application::{
        EntryKind, FeedSession, OverviewActivity,
        presentation::{
            TurnFile, entry_text, entry_visible, managed_turn_files, turn_files, turn_start,
        },
        split_context,
    },
    remote::{Message, Speaker, Thread},
};
use caelum_protocol::QuestionPrompt;
use rune::{El, ScrollSpec, col, row, text};
use rune_kit::{ButtonVariant, Kit, ScrollBar};

pub(super) fn view(s: &Workspace, id: &FeedSession, k: &Kit) -> Option<El> {
    let l = live(s);
    let app = &l.app;
    let (title, context, pr, unread) = match id {
        FeedSession::Local(index) => {
            let session = app.sessions.get(*index)?;
            (
                session.display_title(),
                checkouts::session_context(l, session),
                app.session_pull_request(session)
                    .map(|pr| sessions::pr_link(session.scope.project.clone(), pr, k)),
                session.unread.then_some(*index),
            )
        }
        FeedSession::Vm(link) => {
            let (checkout, thread) = link.resolve(&app.remote.saved)?;
            (
                thread.title(),
                checkouts::vm_context(app, checkout),
                None,
                None,
            )
        }
    };
    l.overview.frame.borrow_mut().preview = Some(Target::Session(id.clone()));
    let owner = id.clone();
    let header = col()
        .w_full()
        .gap(8.)
        .child(
            row()
                .w_full()
                .center_y()
                .gap(8.)
                .child(l.feed.project_badge(app, id.project_group(app), k))
                .child(
                    ui::caption(&context, k)
                        .min_w(0.)
                        .shrink()
                        .truncate_middle()
                        .help_when_truncated(context),
                )
                .children(pr)
                .child(rune::el().grow(1.))
                .child(inspector::close(k)),
        )
        .child(
            text(title)
                .font(theme::section_title())
                .color(k.c.text_base)
                .wrap_anywhere()
                .max_lines(3)
                .help_when_truncated(title),
        )
        .child(
            row()
                .w_full()
                .center_y()
                .gap(4.)
                .child(
                    ui::Button::new("Open session")
                        .variant(ButtonVariant::Contrast)
                        .on_press_tx(move |s, tx| choose(s, &owner, tx))
                        .build(k)
                        .key("overview-preview-open"),
                )
                .children(unread.map(|index| {
                    ui::Button::new("Mark read")
                        .variant(ButtonVariant::GhostMuted)
                        .on_press(move |s: &mut Workspace| live_mut(s).app.set_unread(index, false))
                        .build(k)
                        .key("overview-preview-mark-read")
                })),
        );
    let mut details = col()
        .key(format!("inbox-{}", row_key(id)))
        .w_full()
        .gap(12.);
    let (local_prompt, local_reply);
    let (prompt, reply, files) = match id {
        FeedSession::Local(index) => {
            let index = *index;
            let session = &app.sessions[index];
            if let Some(prompt) = questions::active(l, index) {
                details = details.child(question(l, prompt, k));
            } else if let Some(prompt) = app.pending_approval_for(index) {
                details = details
                    .child(message(&prompt.summary, k).font(k.ty.ui_medium))
                    .children(
                        (!prompt.description.is_empty() && prompt.description != prompt.summary)
                            .then(|| message(&prompt.description, k).font(k.ty.mono)),
                    )
                    .child(sessions::approval_actions(l, index, prompt, true, k));
            } else if let Some(OverviewActivity::Queued(prompt)) = app.overview_activity(session) {
                let prompt = split_context(prompt).0;
                let queued = if prompt.trim().is_empty() {
                    "Attached context"
                } else {
                    prompt
                };
                details = details.child(markdown(s, id, "Queued", queued, k));
            } else if !session.working()
                && let Some((status, tone)) = sessions::local_excerpt(s, index, k)
            {
                details = details.child(message(&status, k).color(tone));
            }
            let entries = &session.conversation.entries;
            let start = turn_start(entries, entries.len());
            let turn = &entries[start.unwrap_or(0)..];
            local_prompt = start.map(|i| entry_text(&entries[i]));
            local_reply = turn
                .iter()
                .rev()
                .find(|entry| entry.kind() == EntryKind::Assistant && entry_visible(entry))
                .map(entry_text);
            (
                local_prompt.as_deref(),
                local_reply.as_deref(),
                turn_files(turn),
            )
        }
        FeedSession::Vm(link) => {
            let (_, thread) = link.resolve(&app.remote.saved)?;
            vm_turn(thread)
        }
    };
    for (label, content) in [("You", prompt), ("Latest reply", reply)] {
        if let Some(value) = content.filter(|v| !v.trim().is_empty()) {
            details = details.child(markdown(s, id, label, value, k));
        }
    }
    if !files.is_empty() {
        details = details.child(edited_files(l, id, &files, k));
    }
    Some(
        col()
            .key("overview-preview")
            .w_full()
            .gap(14.)
            .child(header)
            .child(ui::divider(k))
            .child(details),
    )
}

fn message(value: &str, k: &Kit) -> El {
    text(value)
        .font(k.ty.ui)
        .color(k.c.text_base)
        .wrap_anywhere()
        .selectable(true)
}

fn question(l: &Live, prompt: &QuestionPrompt, k: &Kit) -> El {
    let title = questions::question_title(prompt);
    let mut body = col()
        .w_full()
        .gap(8.)
        .children(title.map(|title| message(title, k).font(k.ty.ui_medium)));
    for field in questions::visible_fields(l, prompt) {
        let label = field["label"].as_str().or(field["title"].as_str());
        let description = field["description"].as_str();
        let options = if field["type"] == "boolean" {
            "Yes · No".into()
        } else {
            field["options"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|option| option["label"].as_str().or(option["value"].as_str()))
                .collect::<Vec<_>>()
                .join(" · ")
        };
        body = body.child(
            col()
                .w_full()
                .gap(5.)
                .children(
                    label
                        .filter(|v| Some(*v) != title && Some(*v) != description)
                        .map(|v| message(v, k).font(k.ty.ui_medium)),
                )
                .children(
                    description
                        .filter(|v| Some(*v) != title)
                        .map(|v| message(v, k)),
                )
                .children((!options.is_empty()).then(|| ui::caption(options, k).wrap_anywhere())),
        );
    }
    body
}

fn markdown(s: &Workspace, id: &FeedSession, label: &str, value: &str, k: &Kit) -> El {
    let content = diagrams::linked(
        diagrams::markdown(s, k, ("overview", id, label), value),
        id.clone(),
    )
    .render(&theme::markdown(k));
    let (key, height) = match label {
        "Latest reply" => ("overview-preview-reply", 320.),
        "Queued" => ("overview-preview-queued", 144.),
        _ => ("overview-preview-prompt", 144.),
    };
    col()
        .w_full()
        .gap(6.)
        .child(ui::group_heading(label, k))
        .child(
            col()
                .key(key)
                .role("document")
                .label(label)
                .w_full()
                .min_h(0.)
                .max_h(height)
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .child(content)
                .scroll_bar(k),
        )
}

fn edited_files(l: &Live, id: &FeedSession, files: &[TurnFile], k: &Kit) -> El {
    let label = format!("Edited files · {}", files.len());
    let mut body = col().w_full().gap(6.).child(ui::divider(k));
    if files.len() >= 3 {
        let open = l.overview.expanded_files.as_ref() == Some(id);
        let owner = id.clone();
        body = body.child(
            ui::inline_action(
                row()
                    .w_full()
                    .center_y()
                    .min_h(28.)
                    .gap(6.)
                    .child(ui::group_heading(&label, k))
                    .child(ui::disclosure(open, k)),
                k,
            )
            .key("overview-preview-files")
            .label(label)
            .expanded(open)
            .on_press(move |s: &mut Workspace| {
                live_mut(s).overview.expanded_files = (!open).then(|| owner.clone());
            }),
        );
        if !open {
            return body;
        }
    } else {
        body = body.child(ui::group_heading(&label, k));
    }
    body.children(files.iter().map(|file| {
        row()
            .w_full()
            .center_y()
            .gap(8.)
            .child(
                crate::code_view::file_label(&file.path, k)
                    .grow(1.)
                    .help(&file.path),
            )
            .children(
                file.counts()
                    .map(|(added, removed)| pull_requests::changes(added, removed, k)),
            )
    }))
}

fn vm_turn(thread: &Thread) -> (Option<&str>, Option<&str>, Vec<TurnFile>) {
    let start = thread
        .lines
        .iter()
        .rposition(|line| line.speaker == Speaker::You);
    let turn = &thread.lines[start.map_or(0, |i| i + 1)..];
    let files = managed_turn_files(turn);
    let mut reply = turn
        .iter()
        .rev()
        .find(|line| line.speaker.is_assistant() && !line.text.trim().is_empty())
        .map(|line| line.text.as_str());
    if let Some(i) = start {
        return (Some(&thread.lines[i].text), reply, files);
    }
    if let Some(history) = thread.continuation() {
        for message in history.chat.messages.iter().rev() {
            match message {
                Message::User(text) => return (Some(text), reply, files),
                Message::Assistant(text) => {
                    reply.get_or_insert(text);
                }
            }
        }
    }
    (None, reply, files)
}
