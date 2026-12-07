use std::{
    collections::{HashSet, hash_map::DefaultHasher},
    hash::{Hash, Hasher},
    ops::Range,
    rc::Rc,
};

use caelum_core::application::EntryKind;
use rune::{El, ScrollSpec, TextEdit, col, icon, row, text};
use rune_kit::{ButtonVariant, Kit, glyphs};

use crate::ui::Button;
use crate::{Workspace, quiet_button, theme, ui};

use super::{live, live_mut, open_project};

pub fn transcript(s: &Workspace, k: &Kit, reduced: bool, padding: f32, layers: &mut Vec<El>) -> El {
    if live(s).panels.screen == crate::panels::Screen::Review {
        return crate::panels::view(s, k, layers);
    }
    let live = live(s);
    let mut content = col().w_full().max_w(840.0).px(padding).py(24.0).gap(24.0);
    if let Some(error) = live.app.persistence_error() {
        content = content.child(text(error).font(k.ty.ui).color(k.c.text_accent).wrap());
    }
    if let Some(error) = &live.app.error {
        content = content.child(
            text(error.clone())
                .font(k.ty.ui)
                .color(k.c.text_accent)
                .wrap()
                .selectable(true),
        );
    }
    let Some(index) = live.app.selected else {
        return content
            .child(ui::empty(
                "A little room to think",
                "Open a project to work with Codex or OpenCode.",
                k,
            ))
            .child(
                Button::new("Open project")
                    .variant(ButtonVariant::Neutral)
                    .on_press_tx(open_project)
                    .build(k)
                    .key("welcome-open"),
            )
            .grow(1.0);
    };
    transcript_for(s, k, index, reduced, padding, false)
}

pub fn transcript_for(
    s: &Workspace,
    k: &Kit,
    index: usize,
    reduced: bool,
    padding: f32,
    split: bool,
) -> El {
    let live = live(s);
    if index >= live.app.sessions.len() {
        return ui::empty(
            "Session unavailable",
            "Close the split pane or select another session.",
            k,
        );
    }
    let prefix = if split { "split" } else { "live" };
    let peaceful = live.app.preferences.peaceful_mode;
    let clearance = transcript_clearance(live);
    let mut version = DefaultHasher::new();
    index.hash(&mut version);
    peaceful.hash(&mut version);
    (clearance.round() as u32).hash(&mut version);
    let session = &live.app.sessions[index];
    let entries = &session.conversation.entries;
    let visible: Rc<Vec<_>> = Rc::new(
        crate::subagents::transcript_rows(entries)
            .filter(|row| {
                caelum_core::application::presentation::entry_visible_in_mode(
                    &entries[row.start],
                    peaceful,
                )
            })
            .inspect(|row| {
                session
                    .transcript_id(&entries[row.start])
                    .hash(&mut version);
                row.len().hash(&mut version);
            })
            .collect(),
    );
    let count = visible.len();
    let keys = visible.clone();
    let rows = visible.clone();
    let reading = live.reading[index].position.clone();
    let kit = k.clone();
    let transcript_key = format!("{prefix}-transcript-{index}");
    let far_from_bottom = live.reading[index].far_from_bottom;
    let working = session.working();
    let container = col()
        .key(transcript_key.clone())
        .role("region")
        .label(if split {
            "Split conversation"
        } else {
            "Conversation"
        })
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .items_center()
        .scroll(ScrollSpec { stick_bottom: true })
        .scroll_edge_fade(20.0)
        .on_far_from_bottom_if(160.0, None, move |s, far| {
            super::reading::set_far_from_bottom(s, index, far)
        })
        .on_scroll_offset(move |position| reading.set(position));
    let container = container.child(
        col()
            .key(format!("{prefix}-rows-{index}"))
            .w_full()
            .max_w(840.0)
            .growth(rune::GrowthSpec::default())
            .virtual_rows(
                count + 2,
                130.0,
                move |s: &Workspace, row| {
                    if row == 0 {
                        return format!("{prefix}-header-{index}").into();
                    }
                    let session = &crate::live::live(s).app.sessions[index];
                    match session
                        .conversation
                        .entries
                        .get(keys.get(row - 1).map_or(usize::MAX, |r| r.start))
                    {
                        Some(entry) => {
                            format!("{prefix}-entry-{index}-{}", session.transcript_id(entry))
                                .into()
                        }
                        None => format!("{prefix}-tail-{index}").into(),
                    }
                },
                move |s: &Workspace, row| {
                    timeline_row(
                        s,
                        &kit,
                        reduced,
                        padding,
                        prefix,
                        index,
                        (row != 0)
                            .then(|| rows.get(row - 1).cloned().unwrap_or(usize::MAX..usize::MAX)),
                    )
                },
            )
            .virtual_rows_version(version.finish())
            .on_visible_rows(move |s: &mut Workspace, range| {
                let positions: Vec<_> = range
                    .filter_map(|row| {
                        row.checked_sub(1)
                            .and_then(|i| visible.get(i))
                            .map(|r| r.start)
                    })
                    .collect();
                let l = s.live.as_mut().unwrap();
                let entries = &l.app.sessions[index].conversation.entries;
                let current = positions
                    .first()
                    .and_then(|i| entries.get(..=*i))
                    .and_then(|loaded| {
                        loaded.iter().rev().find(|e| {
                            e.kind() == EntryKind::User
                                && caelum_core::application::presentation::entry_visible(e)
                        })
                    })
                    .map(|e| l.app.sessions[index].transcript_id(e).into_owned());
                if split {
                    l.secondary_prompt = current.map(|id| (index, id));
                } else {
                    let next: HashSet<_> = positions
                        .iter()
                        .filter_map(|i| {
                            entries.get(*i).map(|e| {
                                (index, l.app.sessions[index].transcript_id(e).into_owned())
                            })
                        })
                        .collect();
                    l.visible_entries = next;
                    l.current_prompt = current;
                }

                let requested = crate::media::request(s, index, &positions);
                if requested {
                    s.live.as_mut().unwrap().schedule();
                }
                requested
            }),
    );
    let body = if let Some(rail) = crate::panels::task_rail(s, k, index, padding, split) {
        col()
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .child(rail)
            .child(container)
    } else {
        container
    };
    super::reading::wrap_with_jump(
        body,
        transcript_key,
        prefix,
        index,
        far_from_bottom,
        working,
        (transcript_clearance(live) + 12.0).max(16.0),
        k,
    )
}

pub(super) fn timeline_row(
    s: &Workspace,
    k: &Kit,
    reduced: bool,
    padding: f32,
    prefix: &str,
    index: usize,
    entries: Option<Range<usize>>,
) -> El {
    let live = live(s);
    let mut content = col().w_full().px(padding).py(12.0).gap(16.0);
    let session = &live.app.sessions[index];
    let Some(entries) = entries else {
        content = content.children(crate::subagents::parent(s, k, index));
        if let Some(error) = &live.app.error {
            content = content.child(text(error).font(k.ty.ui).color(k.c.text_accent).wrap());
        }
        if session.loading() {
            content = content.child(ui::skeleton("Loading history", 3, k));
        }
        if session.next_cursor().is_some() {
            content = content.child(
                Button::new("Load older messages")
                    .variant(ButtonVariant::GhostMuted)
                    .disabled(session.loading())
                    .on_press(move |s: &mut Workspace| live_mut(s).app.older(index))
                    .build(k)
                    .key("load-older")
                    .self_start(),
            );
        }
        let needs_input = live.app.approvals.iter().any(|p| {
            p.provider == session.scope.provider.as_str()
                && p.project_path == session.scope.project
                && p.session_id == session.remote_id
        }) || live.app.questions.iter().any(|p| {
            p.provider == session.scope.provider.as_str()
                && p.project_path == session.scope.project
                && Some(&p.session_id) == session.remote_id.as_ref()
        });
        if session.scope.provider_available()
            && session.conversation.entries.is_empty()
            && !session.loading()
            && !needs_input
        {
            content = content.child(ui::empty(
                "A little room to think",
                "Ask a question, describe a change, or @mention a file.",
                k,
            ));
            if prefix == "live" && !live.split.is_visible(live.window_width.get()) {
                content = content.children(crate::starters::session(s, k, index));
            }
            if let Some(error) = live.app.notices.get(&session.scope) {
                let scope = session.scope.clone();
                content = content.child(
                    dismissible_notice(
                        &format!("Connect {}", ui::provider_name(session.scope.provider)),
                        error,
                        Some(
                            Button::new("Provider settings")
                                .variant(ButtonVariant::Neutral)
                                .on_press(move |s: &mut Workspace| {
                                    let l = live_mut(s);
                                    l.panels.settings_page = crate::settings::Page::Providers;
                                    l.panels.settings_provider =
                                        l.app.sessions[index].scope.provider;
                                    crate::panels::show(s, crate::panels::Screen::Settings);
                                })
                                .build(k)
                                .h(28.0)
                                .px(10.0),
                        ),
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
        let source = session.previous_scope(entry).unwrap_or(&session.scope);
        let mut item = col()
            .w_full()
            .gap(8.0)
            .key(format!("live-entry-{index}-{row_id}"));
        match entry.kind() {
            EntryKind::User => {
                let (_, files) = caelum_core::application::split_context(&entry.text);
                let message = caelum_core::application::presentation::entry_text(entry);
                let pane_width = rune::memo::window_layout(&format!("{prefix}-transcript-{index}"))
                    .or_else(|| rune::memo::window_layout("main-pane"))
                    .map(|r| r[2]);
                let mut bubble = ui::user_bubble_in(
                    &message,
                    !files.is_empty() || !entry.media.is_empty(),
                    pane_width,
                    k,
                )
                .key(format!("user-bubble-{index}-{row_id}"));
                if !message.trim().is_empty() {
                    bubble = bubble.child(
                        crate::diagrams::transcript(s, k, prefix, index, &row_id, &message)
                            .selectable(true)
                            .on_link_tx(move |s: &mut Workspace, url, tx| {
                                crate::panels::open_link(s, index, url, tx)
                            })
                            .on_link_secondary(move |s: &mut Workspace, url, at, tx| {
                                crate::context::link(s, index, url, at, tx)
                            })
                            .render(&ui::user_markdown(k)),
                    );
                }
                let mut attachments = col().w_full().gap(6.0);
                let has_files = !files.is_empty() || !entry.media.is_empty();
                for (i, file) in files.into_iter().enumerate() {
                    let key = format!("{prefix}-attachment-{index}-{row_id}-{i}");
                    if file.kind == caelum_core::application::AttachmentKind::Image {
                        attachments = attachments.child(crate::media::thumbnail(
                            s,
                            k,
                            &session.scope.project,
                            &caelum_core::application::presentation::Media {
                                name: file.path,
                                source: file.content,
                            },
                            key,
                        ));
                        continue;
                    }
                    attachments = attachments.child(
                        k.interactive(
                            row()
                                .w_full()
                                .max_w(600.0)
                                .gap(7.0)
                                .px(8.0)
                                .py(5.0)
                                .radius(6.0)
                                .fill(ui::tonal_fill(k))
                                .child(crate::composer::attachment_symbol(&file, 13.0, k))
                                .child(
                                    text(format!(
                                        "{}{}",
                                        file.label(),
                                        if file.truncated { " · Partial" } else { "" }
                                    ))
                                    .font(k.ty.small)
                                    .color(k.c.text_muted)
                                    .truncate()
                                    .min_w(0.0),
                                ),
                        )
                        .role("button")
                        .key(key.clone())
                        .label(file.label())
                        .focusable(true)
                        .focus_ring(1.0, 0.0, k.c.border_focus)
                        .on_press(move |s: &mut Workspace| {
                            crate::composer::open_snapshot(
                                crate::live::live_mut(s),
                                index,
                                file.clone(),
                                key.clone(),
                            );
                        }),
                    );
                }
                for (i, media) in entry.media.iter().enumerate() {
                    attachments = attachments.child(crate::media::thumbnail(
                        s,
                        k,
                        &session.scope.project,
                        media,
                        format!("{prefix}-image-{index}-{row_id}-{i}"),
                    ));
                }
                if has_files {
                    bubble = bubble.child(attachments);
                }
                let copy_key = format!("copy-user-{index}-{row_id}");
                let feedback_key = copy_key.clone();
                let focused = live
                    .focus_key
                    .as_ref()
                    .is_some_and(|key| key.ends_with(&copy_key));
                let mut turn = row().w_full().justify_end().gap(6.0);
                if !message.is_empty() {
                    turn = turn.child(
                        crate::copy_feedback::button(s, &copy_key, "Copy message")
                            .on_press_tx(move |s: &mut Workspace, tx| {
                                crate::copy_feedback::text(
                                    s,
                                    tx,
                                    feedback_key.clone(),
                                    message.clone(),
                                );
                            })
                            .build(k)
                            .key(copy_key)
                            .self_end()
                            .group_opacity(if focused { 1.0 } else { 0.0 }, 1.0),
                    );
                }
                item = item.hover_group().child(turn.child(bubble));
            }
            EntryKind::Assistant => {
                let id = entry.id.clone();
                let bookmark_id = entry.id.clone();
                let bookmarked = session.is_bookmarked(&entry.id);
                let copy_key = format!("copy-response-{index}-{row_id}");
                let feedback_key = copy_key.clone();
                item = item
                    .child(
                        row()
                            .w_full()
                            .center_y()
                            .justify_between()
                            .child(
                                row()
                                    .center_y()
                                    .gap(7.0)
                                    .child(icon(&glyphs::SPARKLE, 13.0).color(k.c.icon_muted))
                                    .child(
                                        text(if entry.complete() {
                                            ui::provider_name(source.provider)
                                        } else {
                                            "Responding…"
                                        })
                                        .font(k.ty.small)
                                        .color(k.c.text_muted),
                                    ),
                            )
                            .child(
                                row()
                                    .center_y()
                                    .gap(2.0)
                                    .child(
                                        quiet_button(
                                            &ui::BOOKMARK,
                                            if bookmarked {
                                                "Remove bookmark"
                                            } else {
                                                "Bookmark message"
                                            },
                                        )
                                        .on_press(move |s: &mut Workspace| {
                                            live_mut(s)
                                                .app
                                                .toggle_bookmark(index, bookmark_id.clone());
                                        })
                                        .build(k)
                                        .color(if bookmarked {
                                            k.c.text_accent
                                        } else {
                                            k.c.icon_muted
                                        })
                                        .key(format!("bookmark-response-{index}-{row_id}")),
                                    )
                                    .child(
                                        crate::copy_feedback::button(s, &copy_key, "Copy response")
                                            .on_press_tx(move |s: &mut Workspace, tx| {
                                                if let Some(entry) = live_mut(s).app.sessions
                                                    [index]
                                                    .conversation
                                                    .entries
                                                    .iter()
                                                    .find(|entry| entry.id == id)
                                                {
                                                    let text = caelum_core::application::presentation::entry_text(
                                                        entry,
                                                    );
                                                    crate::copy_feedback::text(
                                                        s,
                                                        tx,
                                                        feedback_key.clone(),
                                                        text,
                                                    );
                                                }
                                            })
                                            .build(k)
                                            .key(copy_key),
                                    ),
                            ),
                    )
                    .child(
                        crate::diagrams::transcript(
                            s,
                            k,
                            prefix,
                            index,
                            &row_id,
                            caelum_core::application::presentation::entry_text(entry),
                        )
                        .selectable(true)
                        .streaming(!entry.complete() && session.working())
                        .reveal(if reduced { 0.0 } else { 0.12 })
                        .on_link_tx(move |s: &mut Workspace, url, tx| {
                            crate::panels::open_link(s, index, url, tx)
                        })
                        .on_link_secondary(move |s: &mut Workspace, url, at, tx| {
                            crate::context::link(s, index, url, at, tx)
                        })
                        .render(&theme::markdown(k))
                        .key(format!("response-md-{index}-{row_id}")),
                    );
                if entry.complete() {
                    let agent = entry.metadata["agent"].as_str().map(|id| {
                        live.app
                            .choices
                            .get(source)
                            .and_then(|choices| choices.agents.iter().find(|agent| agent.id == id))
                            .map_or(id, |agent| agent.name.as_str())
                    });
                    let duration = entry.metadata["outputDurationMs"]
                        .as_u64()
                        .map(caelum_core::application::presentation::duration);
                    let details = match (agent, duration.as_deref()) {
                        (Some(agent), Some(duration)) => Some(format!("{agent} · {duration}")),
                        (Some(agent), None) => Some(agent.to_owned()),
                        (None, Some(duration)) => Some(duration.to_owned()),
                        (None, None) => None,
                    };
                    if let Some(details) = details {
                        item = item.child(crate::panels::turn_latency(
                            s,
                            k,
                            index,
                            start,
                            &row_id,
                            &details,
                            duration.is_some(),
                        ));
                    }
                }
            }
            EntryKind::Tool | EntryKind::Reasoning => {
                item = item.child(crate::activity::tool(s, k, reduced, index, group, prefix));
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
                    text(caelum_core::application::presentation::entry_text(entry))
                        .font(k.ty.small)
                        .color(k.c.text_muted)
                        .wrap(),
                );
            }
        }
        for (i, media) in entry
            .media
            .iter()
            .filter(|_| entry.kind() != EntryKind::User)
            .enumerate()
        {
            item = item.child(crate::media::thumbnail(
                s,
                k,
                &session.scope.project,
                media,
                format!("{prefix}-image-{index}-{row_id}-{i}"),
            ));
        }
        return content.child(crate::context::message(
            item,
            index,
            start,
            format!("live-entry-{index}-{row_id}"),
            (entry.kind() == EntryKind::User
                && !entry.optimistic()
                && session.previous_scope(entry).is_none())
            .then(|| entry.id.clone()),
            matches!(entry.kind(), EntryKind::User | EntryKind::Assistant)
                .then(|| entry.id.clone()),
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
        content = content.child(
            dismissible_notice(
                "Session needs attention",
                error,
                None,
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
                                live.app.sessions[index].attachments = attachments;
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
                            text(prompt.summary.clone())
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
                            text(prompt.description.clone())
                                .key(format!("approval-description-text-{}", prompt.attempt))
                                .font(k.ty.mono)
                                .color(k.c.text_muted)
                                .wrap_anywhere()
                                .w_full()
                                .selectable(true),
                        )
                }))
                .child(super::approval_rules::actions(live, prompt, k)),
        );
    }
    content.pb(12.0 + transcript_clearance(live))
}

fn transcript_clearance(l: &super::Live) -> f32 {
    if crate::split::stacked_composer(l) {
        0.
    } else {
        crate::composer::clearance()
    }
}

fn dismissible_notice(
    title: &str,
    detail: &str,
    action: Option<El>,
    dismiss_label: &str,
    dismiss_key: impl Into<String>,
    on_dismiss: impl Fn(&mut Workspace) + 'static,
    k: &Kit,
) -> El {
    row()
        .w_full()
        .center_y()
        .gap(12.0)
        .px(14.0)
        .py(10.0)
        .radius(8.0)
        .fill(k.c.layer_01)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(
                    row()
                        .center_y()
                        .gap(7.0)
                        .child(rune::el().size(6.0, 6.0).radius(3.0).fill(k.c.danger.fg))
                        .child(
                            text(title)
                                .font(k.ty.ui_medium)
                                .color(k.c.text_base)
                                .grow(1.0)
                                .min_w(0.0)
                                .wrap(),
                        ),
                )
                .child(ui::caption(detail, k).selectable(true).wrap()),
        )
        .children(action)
        .child(
            quiet_button(&glyphs::CLOSE, dismiss_label)
                .on_press(on_dismiss)
                .build(k)
                .key(dismiss_key),
        )
}
