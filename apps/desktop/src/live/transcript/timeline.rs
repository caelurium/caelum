use super::*;
use caelum_core::application::{Entry, presentation};
use std::borrow::Cow;

fn older_messages(index: usize, loading: bool, k: &Kit) -> El {
    const LABEL: &str = "Load older messages";
    let glyph = if loading {
        rune_kit::Loader::new().size(14.).build(k)
    } else {
        icon(&crate::SEND, 14.)
            .color(k.c.icon_muted)
            .group_color(k.c.icon_base)
    };
    // Reserve the idle label, glyph and gap so paging never shifts the divider.
    let width = rune::text::measure(LABEL, &[], k.ty.small_medium, None)
        .0
        .ceil();
    let pill = row()
        .key("load-older")
        .h(28.)
        .radius(14.)
        .px(12.)
        .fill(k.c.layer_01)
        .border(1., k.c.border_weak)
        .child(
            row()
                .w(width + 14. + 6.)
                .center()
                .gap(6.)
                .child(glyph.a11y_hidden())
                .child(
                    text(if loading { "Loading…" } else { LABEL })
                        .font(k.ty.small_medium)
                        .color(k.c.text_muted)
                        .group_color(k.c.text_base)
                        .a11y_hidden(),
                ),
        );
    let pill = if loading {
        pill.role("status").label("Loading older messages")
    } else {
        ui::inline_action(k.interactive_with(pill, ui::tonal_fill(k), k.c.pressed), k)
            .label(LABEL)
            .on_press(move |s: &mut Workspace| live_mut(s).app.older(index))
    };
    row()
        .w_full()
        .center_y()
        .gap(10.)
        .child(ui::divider(k).w(0.).grow(1.))
        .child(pill)
        .child(ui::divider(k).w(0.).grow(1.))
}

fn boat_codex_auth_error(s: &Workspace, index: usize, error: &str) -> bool {
    let app = &live(s).app;
    let scope = &app.sessions[index].scope;
    scope.provider == caelum_core::application::Provider::Codex
        && error.contains("workspace routing discovery unauthorized (401)")
        && caelum_core::remote::native::checkout_id(&scope.project).is_some_and(|id| {
            app.native_checkout(&scope.project).is_some() && !app.personal_checkout(id)
        })
}

fn assistant_text(entry: &Entry) -> Cow<'_, str> {
    // Keep the common path borrowed even on a Markdown memo hit. Let the
    // presentation layer handle images and potentially incomplete reminders.
    if entry.text.contains('<') || entry.text.contains("![") {
        presentation::entry_text(entry).into()
    } else {
        entry.text.as_str().into()
    }
}

fn connection_action(s: &Workspace, index: usize, k: &Kit) -> Option<El> {
    let l = live(s);
    let scope = &l.app.sessions[index].scope;
    let provider = scope.provider;
    let action = if provider == caelum_core::application::Provider::OpenCode
        && caelum_core::remote::native::checkout_id(&scope.project)
            .is_some_and(|id| l.app.personal_checkout(id))
    {
        // The workspace already offers Reconnect when the SSH link itself is down.
        if !crate::remote::native::project_ready(l, &scope.project) {
            return None;
        }
        let scope = scope.clone();
        Button::new("Retry").on_press(move |s: &mut Workspace| {
            let app = &mut live_mut(s).app;
            app.discover_sessions(scope.clone());
            app.refresh_choices_for(scope.clone());
        })
    } else {
        Button::new("Provider settings").on_press(move |s: &mut Workspace| {
            let l = live_mut(s);
            l.panels.settings_page = crate::settings::Page::Providers;
            l.panels.settings_provider = provider;
            crate::panels::show(s, crate::panels::Screen::Settings);
        })
    };
    Some(
        action
            .variant(ButtonVariant::Neutral)
            .build(k)
            .h(28.0)
            .px(10.0)
            .key(format!("provider-notice-action-{index}")),
    )
}

#[allow(clippy::too_many_arguments)]
pub(super) fn timeline_row(
    s: &Workspace,
    k: &Kit,
    reduced: bool,
    padding: f32,
    prefix: &str,
    index: usize,
    density: theme::Density,
    entries: Option<Range<usize>>,
) -> El {
    let live = live(s);
    let mut content = col()
        .w_full()
        .px(padding)
        .py(density.row_py)
        .gap(density.row_gap);
    let session = &live.app.sessions[index];
    let Some(entries) = entries else {
        if prefix == SUBAGENT {
            return content.child(older_messages(index, session.loading(), k));
        }
        content = content.children(crate::subagents::parent(s, k, index));
        if let Some(error) = &live.app.error {
            content = content.child(text(error).font(k.ty.ui).color(k.c.text_accent).wrap());
        }
        if session.next_cursor().is_some() {
            content = content.child(older_messages(index, session.loading(), k));
        } else if session.loading() {
            content = content.child(ui::skeleton("Loading history", 3, k));
        }
        let needs_input = || {
            live.app.approvals.iter().any(|p| {
                p.provider == session.scope.provider.as_str()
                    && p.project_path == session.scope.project
                    && p.session_id == session.remote_id
            }) || live.app.questions.iter().any(|p| {
                p.provider == session.scope.provider.as_str()
                    && p.project_path == session.scope.project
                    && Some(&p.session_id) == session.remote_id.as_ref()
            })
        };
        if session.scope.provider_available()
            && session.conversation.entries.is_empty()
            && !session.loading()
            && !needs_input()
        {
            let height = rune::memo::window_layout(&format!("{prefix}-transcript-{index}"))
                .map_or(0., |r| r[3] - transcript_clearance(live) - 32.);
            let mut hints = row().w_full().flex_wrap().justify_center().gap(16.);
            let items: &[&str] = if session.unbound {
                &["/ Commands"]
            } else {
                &["/ Commands", "@ Files", "# Pull requests"]
            };
            for hint in items {
                hints = hints.child(ui::caption(*hint, k));
            }
            if session.scope.provider.supports_skills() {
                hints = hints.child(ui::caption("$ Skills", k));
            }
            content = content
                .min_h(height.max(0.))
                .justify_center()
                .child(
                    icon(&ui::MATRIX, 24.)
                        .self_center()
                        .color(k.c.icon_faint)
                        .a11y_hidden(),
                )
                .child(hints);
            if prefix == "live" && !live.split.is_visible(live.window_width.get()) {
                content = content.children(crate::starters::session(s, k, index));
            }
            if let Some(error) = live.app.notices.get(&session.scope) {
                let scope = session.scope.clone();
                content = content.child(
                    dismissible_notice(
                        &format!("Connect {}", ui::provider_name(session.scope.provider)),
                        error,
                        connection_action(s, index, k),
                        "Dismiss connection notice",
                        format!("dismiss-provider-notice-{index}"),
                        move |s: &mut Workspace| {
                            live_mut(s).app.notices.remove(&scope);
                        },
                        k,
                    )
                    .key(format!("provider-notice-{index}")),
                );
            }
        }
        return content;
    };
    let start = entries.start;
    if let Some(group) = session.conversation.entries.get(entries)
        && let Some(entry) = group.first()
    {
        let row_id = session.transcript_id(entry);
        let kind = entry.kind();
        let pane = if prefix == SUBAGENT { SUBAGENT } else { "live" };
        let entry_key = format!("{pane}-entry-{index}-{row_id}");
        let mut item = col().w_full().gap(density.item_gap).key(&entry_key);
        // Prompts consume their images inside the bubble; all other rows
        // append them below the entry.
        let mut images = entry.media.iter().enumerate().map(|(i, media)| {
            crate::media::thumbnail(
                s,
                k,
                &session.scope.project,
                media,
                format!("{prefix}-image-{index}-{row_id}-{i}"),
            )
        });
        match kind {
            EntryKind::User => {
                let (prompt, files) = caelum_core::application::split_context(&entry.text);
                // User messages are complete. Don't decode their context a
                // second time just to get the visible message.
                let message = presentation::visible_text(prompt);
                let markdown = |text: &str| {
                    crate::diagrams::linked(
                        crate::diagrams::transcript(s, k, prefix, index, &row_id, text),
                        caelum_core::application::FeedSession::Local(index),
                    )
                };
                let attachments = (!files.is_empty() || !entry.media.is_empty()).then(|| {
                    let mut attachments = col().w_full().gap(6.0);
                    for (i, file) in files.into_iter().enumerate() {
                        let key = format!("{prefix}-attachment-{index}-{row_id}-{i}");
                        let attachment =
                            if file.kind == caelum_core::application::AttachmentKind::Image {
                                crate::media::thumbnail(
                                    s,
                                    k,
                                    &session.scope.project,
                                    &presentation::Media {
                                        name: file.path,
                                        source: file.content,
                                    },
                                    key,
                                )
                            } else {
                                crate::composer::transcript_file(k, key, file)
                            };
                        attachments = attachments.child(attachment);
                    }
                    attachments.children(images.by_ref())
                });
                if presentation::steering(&session.conversation.entries, start) {
                    item = item.child(
                        text("↳ Steering conversation")
                            .font(k.ty.small)
                            .color(k.c.text_faint)
                            .self_end()
                            .pr(density.bubble_px)
                            .key(format!("steering-{index}-{row_id}")),
                    );
                }
                item = item.child(ui::prompt(
                    s,
                    k,
                    density,
                    &format!("{index}-{row_id}"),
                    message,
                    markdown,
                    attachments,
                ));
            }
            EntryKind::Assistant => {
                let message = assistant_text(entry);
                let source = session.previous_scope(entry).unwrap_or(&session.scope);
                let complete = entry.complete();
                if prefix != SUBAGENT
                    && let Some(mark) = live
                        .catchup
                        .local(index)
                        .filter(|mark| mark.reply == row_id)
                {
                    item = item.child(
                        mark.divider(caelum_core::application::FeedSession::Local(index), k),
                    );
                }
                // The active provider already lives in the composer. Identify a handoff
                // or a live response without repeating that heading on every answer.
                item = Response {
                    key: format!("response-md-{index}-{row_id}"),
                    owner: &FeedSession::Local(index),
                    message: &message,
                    provider: (source.provider != session.scope.provider)
                        .then(|| ui::provider_name(source.provider)),
                    complete,
                    streaming: !complete && session.working(),
                    reduced,
                }
                .render(s, k, item, || {
                    crate::diagrams::transcript(s, k, prefix, index, &row_id, message.as_ref())
                });
                if complete
                    && let Some(footer) =
                        crate::panels::assistant_footer(s, k, index, start, &row_id, entry)
                {
                    item = item.child(footer);
                }
            }
            EntryKind::Tool | EntryKind::Reasoning => {
                content = crate::activity::group::step(content, density, reduced);
                item = item.child(crate::activity::tool(
                    s, k, reduced, index, group, prefix, density,
                ));
            }
            EntryKind::Compaction => {
                item = item.child(crate::activity::compaction(
                    s, k, reduced, index, entry, prefix,
                ));
            }
            EntryKind::Status => {
                if entry.name == "session-approval" {
                    item = item.child(
                        ui::caption("Auto-approved · Session rule", k)
                            .self_start()
                            .px(6.0)
                            .py(2.0)
                            .radius(4.0)
                            .fill(k.c.layer_02),
                    );
                }
                item = item.child(
                    text(presentation::entry_text(entry))
                        .font(k.ty.small)
                        .color(k.c.text_muted)
                        .wrap(),
                );
            }
        }
        return content.child(crate::context::message(
            item.children(images),
            index,
            start,
            entry_key,
            (kind == EntryKind::User
                && !entry.optimistic()
                && session.previous_scope(entry).is_none())
            .then(|| entry.id.clone()),
            matches!(kind, EntryKind::User | EntryKind::Assistant).then(|| entry.id.clone()),
        ));
    }
    if let Some(notice) = session.conversation.failure.notice() {
        let generation = notice.generation;
        let details = notice.details.clone();
        content = content.child(
            ui::notice("Provider needs attention", &notice.message, k)
                .key(format!("provider-error-{index}"))
                .child(
                    row()
                        .gap(8.0)
                        .child(
                            Button::new("Copy details")
                                .variant(ButtonVariant::GhostMuted)
                                .on_press_tx(move |_: &mut Workspace, tx| tx.copy(details.clone()))
                                .build(k)
                                .key(format!("copy-provider-error-{index}")),
                        )
                        .child(
                            Button::new("Dismiss")
                                .variant(ButtonVariant::GhostMuted)
                                .on_press(move |s: &mut Workspace| {
                                    live_mut(s).app.sessions[index]
                                        .conversation
                                        .failure
                                        .dismiss(generation);
                                })
                                .build(k)
                                .key(format!("dismiss-provider-error-{index}")),
                        ),
                ),
        );
    }
    if let Some(error) = &session.error {
        let (title, detail, action) = if boat_codex_auth_error(s, index, error) {
            let action = Button::new("Open Boat")
                .variant(ButtonVariant::Neutral)
                .on_press_tx(|_: &mut Workspace, tx| {
                    let _ = tx.open_url("https://boat.dev/dashboard?tab=agents");
                })
                .build(k)
                .key(format!("boat-codex-auth-{index}"));
            (
                "Codex sign-in rejected on this VM (401)",
                "Reconnect ChatGPT in Boat → Agents & Proxying. Once other work finishes, stop and resume the VM, then retry your message.",
                Some(action),
            )
        } else {
            ("Session needs attention", error.as_str(), None)
        };
        content = content.child(
            dismissible_notice(
                title,
                detail,
                action,
                "Dismiss session notice",
                format!("dismiss-session-error-{index}"),
                move |s: &mut Workspace| live_mut(s).app.dismiss_session_error(index),
                k,
            )
            .key(format!("session-error-{index}")),
        );
    }
    if let Some(status) = session.control_status() {
        content = content.child(ui::caption(status, k).role("status").wrap());
    }
    if let Some(prompt) = &session.failed_prompt {
        let prompt = prompt.clone();
        content = content.child(
            col()
                .w_full()
                .gap(8.0)
                .child(
                    text(format!("Unsent message\n{prompt}"))
                        .font(k.ty.ui)
                        .color(k.c.text_base)
                        .wrap()
                        .selectable(true),
                )
                .child(
                    Button::new("Restore unsent message")
                        .variant(ButtonVariant::GhostMuted)
                        .disabled(
                            !live.drafts[index].text.is_empty()
                                || !session.attachments.is_empty()
                                || session.attaching > 0,
                        )
                        .on_press(move |s: &mut Workspace| {
                            let live = live_mut(s);
                            if live.drafts[index].text.is_empty()
                                && live.app.sessions[index].attachments.is_empty()
                            {
                                let (text, attachments) =
                                    caelum_core::application::split_context(&prompt);
                                live.drafts[index] = TextEdit::new(text);
                                live.app.sessions[index].attachments = attachments.into();
                                live.drafts[index].focused = true;
                                live.app.sessions[index].failed_prompt = None;
                            }
                        })
                        .build(k)
                        .key("restore-message")
                        .self_start(),
                ),
        );
    }
    for prompt in live.app.approvals.iter().filter(|p| {
        p.project_path == session.scope.project
            && p.provider == session.scope.provider.as_str()
            && (p.session_id.is_none() || p.session_id == session.remote_id)
    }) {
        content = content.child(
            col()
                .w_full()
                .min_w(0.0)
                .gap(12.0)
                .padding(16.0)
                .radius(10.0)
                .fill(k.c.layer_01)
                .border(1.0, k.c.border_base)
                .child(
                    col()
                        .w_full()
                        .min_w(0.0)
                        .gap(4.0)
                        .child(
                            row()
                                .gap(6.0)
                                .center_y()
                                .child(
                                    rune::icon(&ui::BELL, 13.0)
                                        .color(k.c.warning.icon)
                                        .a11y_hidden(),
                                )
                                .child(
                                    text("Approval needed")
                                        .font(k.ty.small_medium)
                                        .color(k.c.warning.fg),
                                ),
                        )
                        .child(
                            text(&prompt.summary)
                                .font(k.ty.ui_medium)
                                .color(k.c.text_base)
                                .wrap_anywhere()
                                .w_full(),
                        ),
                )
                .children((!prompt.description.is_empty()).then(|| {
                    col()
                        .key(format!("approval-description-{}", prompt.attempt))
                        .w_full()
                        .min_w(0.0)
                        .px(12.0)
                        .py(10.0)
                        .radius(6.0)
                        .fill(ui::tonal_fill(k))
                        .child(
                            text(&prompt.description)
                                .key(format!("approval-description-text-{}", prompt.attempt))
                                .font(k.ty.mono)
                                .color(k.c.text_muted)
                                .wrap_anywhere()
                                .w_full()
                                .selectable(true),
                        )
                }))
                .child(crate::live::approval_rules::actions(live, prompt, k)),
        );
    }
    content.pb(12.0 + transcript_clearance(live))
}

#[test]
fn assistant_text_borrows_plain_markdown_and_preserves_stream_filtering() {
    let plain = Entry::new("a".into(), EntryKind::Assistant, "**Hello**".into(), false);
    assert!(matches!(assistant_text(&plain), Cow::Borrowed("**Hello**")));
    for text in [
        "Answer\n<system-rem",
        "Answer\n<system-reminder>hidden</system-reminder>",
        "![screenshot](file:///image.png)\nAnswer",
        "```\n<system-reminder>\n```",
    ] {
        for complete in [false, true] {
            let entry = Entry::new("a".into(), EntryKind::Assistant, text.into(), complete);
            assert_eq!(assistant_text(&entry), presentation::entry_text(&entry));
        }
    }
}
