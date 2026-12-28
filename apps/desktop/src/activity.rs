use crate::ui::Button;
use crate::{
    Workspace,
    live::{live, live_mut},
    panels, quiet_button, theme, ui,
};
use caelum_core::application::{
    Entry, EntryKind,
    presentation::{Outcome, Tool, now},
};
use rune::{El, col, icon, row, text};
use rune_kit::{ButtonVariant, Kit, ScrollBar};

mod background;
mod detail;
pub(crate) use background::background;
pub(crate) mod group;
use detail::Part;
pub(crate) use detail::{fetch_markdown, fetch_url};

pub fn session_activity(
    s: &Workspace,
    index: usize,
) -> Option<caelum_core::application::presentation::Activity> {
    let l = live(s);
    let app = &l.app;
    let session = &app.sessions[index];
    let input = app.needs_input(session);
    let activity = caelum_core::application::presentation::activity(session, input);
    use caelum_core::application::presentation::{Activity, ActivityKind};
    if !session.submitting()
        && !session.disconnected
        && activity
            .as_ref()
            .is_none_or(|a| matches!(a.kind, ActivityKind::Working | ActivityKind::Background))
        && let Some((waiting, running)) = crate::subagents::active_counts(s, index)
        && session.conversation.foreground_entry().is_none()
    {
        let noun = if waiting + running == 1 {
            "subagent"
        } else {
            "subagents"
        };
        let label = if waiting == 0 {
            format!("{running} {noun} running")
        } else if running == 0 {
            format!("{waiting} {noun} waiting")
        } else {
            format!("{waiting} waiting · {running} running")
        };
        Some(Activity {
            kind: if waiting == 0 {
                ActivityKind::Background
            } else {
                ActivityKind::Input
            },
            compact: None,
            label,
        })
    } else if activity.is_none()
        && !session.background_tasks.is_empty()
        && session.shell_controls_available()
    {
        let count = session.background_tasks.len();
        Some(Activity {
            kind: ActivityKind::Background,
            compact: Some("Background"),
            label: if count == 1 {
                format!(
                    "{} · {}",
                    if session.background_tasks[0].running {
                        "Running"
                    } else {
                        "Scheduled"
                    },
                    session.background_tasks[0].name
                )
            } else {
                format!("{count} background tasks")
            },
        })
    } else {
        activity
    }
}

pub fn indicator(
    activity: &caelum_core::application::presentation::Activity,
    agent: Option<&str>,
    k: &Kit,
) -> El {
    use caelum_core::application::presentation::ActivityKind;
    let waiting = matches!(
        activity.kind,
        ActivityKind::Input | ActivityKind::Background
    );
    let color = ui::activity_color(activity, k);
    row()
        .key("session-activity")
        .role("status")
        .label(&activity.label)
        .min_w(0.0)
        .min_h(24.0)
        .gap(6.0)
        .center_y()
        .help(format!(
            "{} · {}",
            agent.map_or("Agent", crate::select::agent_label),
            activity.label
        ))
        .child(if activity.kind == ActivityKind::Thinking {
            icon(&ui::BRAIN, 14.0).color(color)
        } else if !waiting {
            ui::busy_icon(&ui::MATRIX, 12.0, k).a11y_hidden()
        } else {
            rune::el()
                .size(5.0, 5.0)
                .radius(2.5)
                .fill(color)
                .a11y_hidden()
        })
        .child(if waiting {
            text(&activity.label)
                .font(k.ty.small_medium)
                .color(color)
                .truncate()
                .min_w(0.0)
        } else {
            ui::busy_text(&activity.label, k.ty.small_medium, k)
                .min_w(0.0)
                .clip_rounded(0.0)
        })
}

#[allow(clippy::too_many_arguments)]
pub fn tool(
    s: &Workspace,
    k: &Kit,
    reduced: bool,
    index: usize,
    entries: &[Entry],
    prefix: &str,
    density: theme::Density,
) -> El {
    let entry = &entries[0];
    if entry.name == "subagent"
        && entry.kind() == EntryKind::Tool
        && let Some(view) = crate::subagents::view(s, k, index, entries)
    {
        return view;
    }
    let presentation = Tool::from_entry(entry, now());
    let row_id = live(s).app.sessions[index].transcript_id(entry);
    let id = row_id.to_string();
    let expanded = live(s).expanded.contains(&(index, id.clone()));
    let patch = !presentation.patch.is_empty();
    let preview = patch && !live(s).collapsed_patches.contains(&(index, id.clone()));
    let open = if patch { preview } else { expanded };
    let running = presentation.outcome == Outcome::Running;
    let narrative = entry.kind() == EntryKind::Reasoning || entry.name == "plan";
    // A search scope can be a directory. It isn't a file result to open.
    let files = !patch && presentation.name != "Search" && !presentation.paths.is_empty();
    let has_details = presentation.command.is_some()
        || presentation.fetch.is_some()
        || !Part::Arguments.value(&presentation).is_empty()
        || !presentation.output.is_empty()
        || !presentation.error.is_empty()
        || !presentation.details.is_empty()
        || files
        || (narrative && !presentation.summary.is_empty());
    let can_expand = patch || has_details;
    let fetch = presentation.fetch.as_ref().filter(|_| expanded);
    let summary = if patch {
        let count = live(s)
            .patches
            .get(&(index, id.clone()))
            .map_or(presentation.paths.len().max(1), |p| p.diff.files().len());
        // Only the file count needs a path tooltip, not the gap before the timing.
        row().child(
            ui::caption(
                format!("{count} file{}", if count == 1 { "" } else { "s" }),
                k,
            )
            .truncate()
            .min_w(0.)
            .help(&presentation.summary),
        )
    } else if fetch.is_some() {
        ui::caption(presentation.details.join(" · "), k).truncate()
    } else if narrative && expanded {
        rune::el()
    } else {
        text(&presentation.summary)
            .font(
                if matches!(presentation.name.as_str(), "Run" | "Code" | "Read") {
                    k.ty.small.mono()
                } else {
                    k.ty.small
                },
            )
            .color(k.c.text_muted)
            .help_when_truncated(&presentation.summary)
            .truncate()
    };
    let mut header = row()
        .w_full()
        .gap(7.0)
        .center_y()
        .child(
            icon(detail::glyph(&presentation.name), 14.0)
                .color(k.c.icon_muted)
                .group_color(k.c.icon_base)
                .key(format!("tool-icon-{index}-{row_id}")),
        )
        .child(if running {
            ui::busy_text(
                detail::running_label(&presentation.name),
                k.ty.small_medium,
                k,
            )
        } else {
            text(&presentation.name)
                .font(k.ty.small_medium)
                .color(k.c.text_base)
        })
        .child(summary.grow(1.0).min_w(0.0));
    header = detail::status(header, &presentation, k);
    if can_expand {
        header = header.child(ui::disclosure(open, k).size(16., 16.));
    }
    let open_file = expanded && files && presentation.paths.len() == 1;
    let details = patch && has_details;
    // Keep elapsed time, status and disclosure in the same columns when
    // another step has a trailing file or details action.
    let header = header
        .h(density.tool_height)
        .pl(6.)
        .pr(if open_file || details { 6. } else { 34. })
        .radius(k.radius.md)
        .grow(1.0)
        .min_w(0.0)
        .label(format!("{} {}", presentation.name, presentation.summary))
        .key(format!("tool-{index}-{row_id}"));
    let header = if can_expand {
        ui::inline_action(header, k).expanded(open).on_press(
            move |s: &mut Workspace, tx: &mut rune::Tx| {
                tx.keep_on_screen(format!("tool-{index}-{id}"));
                let set = if patch {
                    &mut live_mut(s).collapsed_patches
                } else {
                    &mut live_mut(s).expanded
                };
                if !set.remove(&(index, id.clone())) {
                    set.insert((index, id.clone()));
                }
            },
        )
    } else {
        header.role("group")
    };
    let mut heading = row().w_full().center_y().gap(4.0).child(header);
    if open_file {
        let path = presentation.paths[0].clone();
        heading = heading.child(
            quiet_button(&ui::EXTERNAL, "Open file")
                .on_press(move |s: &mut Workspace, tx: &mut rune::Tx| {
                    panels::open_link(s, index, &path, tx)
                })
                .build(k)
                .help(&presentation.paths[0])
                .key(format!("open-tool-file-{index}-{row_id}")),
        );
    }
    if details {
        let details_key = row_id.to_string();
        heading = heading.child(
            quiet_button(
                &ui::MORE,
                if expanded {
                    "Hide tool details"
                } else {
                    "Show tool details"
                },
            )
            .on_press(move |s: &mut Workspace, tx: &mut rune::Tx| {
                tx.keep_on_screen(format!("tool-{index}-{details_key}"));
                let set = &mut live_mut(s).expanded;
                if !set.remove(&(index, details_key.clone())) {
                    set.insert((index, details_key.clone()));
                }
            })
            .build(k)
            .key(format!("tool-details-{index}-{row_id}")),
        );
    }
    let mut content = col().w_full().gap(density.tool_gap).child(heading);
    if let Some(fetch) = fetch {
        content = content
            .child(fetch_url(s, k, fetch, format!("copy-fetch-url-{index}-{row_id}")).pl(27.));
    } else if expanded && !presentation.details.is_empty() {
        content = content.child(ui::caption(presentation.details.join(" · "), k).pl(27.0));
    }
    if !expanded
        && presentation.outcome == Outcome::Running
        && matches!(presentation.name.as_str(), "Run" | "Code")
        && !presentation.output.is_empty()
    {
        let recent = presentation
            .output
            .lines()
            .rev()
            .take(3)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect::<Vec<_>>()
            .join("\n");
        content = content.child(
            output_rail(
                col().w_full().max_h(60.0).clip_rounded(0.0).child(
                    text(recent)
                        .font(output_font(k))
                        .color(k.c.text_muted)
                        .wrap_anywhere(),
                ),
                k.c.border_muted,
            )
            .pl(27.0),
        );
    }
    if !presentation.patch.is_empty() {
        let owner = (index, row_id.to_string());
        if preview && live(s).patches.contains_key(&owner) {
            let edit = owner.clone();
            let keyboard = owner.clone();
            let file_owner = owner.clone();
            let copy = presentation.patch.clone();
            let key = crate::code_view::source_key(&index.to_string(), &row_id);
            let full_key = format!("{row_id}:patch-full");
            let full = live(s).expanded.contains(&(index, full_key.clone()));
            let (height, expandable) =
                crate::code_view::inline_height(&live(s).patches[&owner].diff, full);
            content = content.child(
                col()
                    .w_full()
                    .h(height + 2.0)
                    .min_h(0.0)
                    .padding(1.0)
                    .key(format!("patch-preview-{index}-{row_id}"))
                    .radius(k.radius.md)
                    .clip_rounded(k.radius.md)
                    .border(1.0, k.c.border_weak)
                    .child(
                        crate::code_view::patch(
                            k,
                            move |s: &Workspace| &live(s).patches[&owner].diff,
                            move |s: &mut Workspace| {
                                &mut s
                                    .live
                                    .as_mut()
                                    .unwrap()
                                    .patches
                                    .get_mut(&edit)
                                    .unwrap()
                                    .diff
                            },
                        )
                        .key(format!("tool-{key}"))
                        .header_actions({
                            let kit = k.clone();
                            move |s, file| {
                                let copy = copy.clone();
                                let path = live(s).patches[&file_owner].diff.files()[file]
                                    .path()
                                    .to_owned();
                                row()
                                    .gap(2.0)
                                    .child(
                                        quiet_button(&ui::EXTERNAL, "Open file")
                                            .on_press(
                                                move |s: &mut Workspace, tx: &mut rune::Tx| {
                                                    panels::open_link(s, index, &path, tx)
                                                },
                                            )
                                            .build(&kit)
                                            .key(format!(
                                                "open-patch-file-{index}-{}-{file}",
                                                file_owner.1
                                            )),
                                    )
                                    .child({
                                        let copy_key =
                                            format!("copy-patch-{index}-{}-{file}", file_owner.1);
                                        let feedback_key = copy_key.clone();
                                        crate::copy_feedback::button(s, &copy_key, "Copy patch")
                                            .on_press(
                                                move |s: &mut Workspace, tx: &mut rune::Tx| {
                                                    crate::copy_feedback::text(
                                                        s,
                                                        tx,
                                                        feedback_key.clone(),
                                                        copy.clone(),
                                                    );
                                                },
                                            )
                                            .build(&kit)
                                            .key(copy_key)
                                    })
                            }
                        })
                        .build(s, k)
                        .focusable(true)
                        .on_key(move |s: &mut Workspace, ev, tx| {
                            crate::code_view::key(
                                &mut live_mut(s).patches.get_mut(&keyboard).unwrap().diff,
                                ev,
                                tx,
                            )
                        }),
                    ),
            );
            if expandable {
                let anchor = format!("expand-patch-{index}-{row_id}");
                content = content.child(
                    row().w_full().center_y().justify_end().child(
                        Button::new(if full {
                            "Compact preview"
                        } else {
                            "Expand preview"
                        })
                        .variant(ButtonVariant::GhostMuted)
                        .on_press_tx(move |s: &mut Workspace, tx| {
                            tx.keep_on_screen(&anchor);
                            let set = &mut live_mut(s).expanded;
                            if !set.remove(&(index, full_key.clone())) {
                                set.insert((index, full_key.clone()));
                            }
                        })
                        .build(k)
                        .key(format!("expand-patch-{index}-{row_id}")),
                    ),
                );
            }
        } else if !preview {
            let paths = live(s).patches.get(&owner).map_or_else(
                || presentation.paths.join(", "),
                |document| {
                    document
                        .diff
                        .files()
                        .iter()
                        .map(|file| file.path())
                        .collect::<Vec<_>>()
                        .join(", ")
                },
            );
            let added = presentation
                .patch
                .lines()
                .filter(|l| l.starts_with('+') && !l.starts_with("+++"))
                .count();
            let removed = presentation
                .patch
                .lines()
                .filter(|l| l.starts_with('-') && !l.starts_with("---"))
                .count();
            content = content.child(
                row()
                    .gap(8.0)
                    .pl(27.0)
                    .center_y()
                    .child(icon(&ui::FILE, 13.0).color(k.c.icon_muted))
                    .child(
                        ui::caption(format!("{paths} · +{added} −{removed}"), k)
                            .truncate()
                            .grow(1.0),
                    ),
            );
        }
    }
    if expanded {
        if narrative {
            let streaming = !entry.complete() && live(s).app.sessions[index].working();
            content = content.child(
                crate::diagrams::transcript(
                    s,
                    k,
                    prefix,
                    index,
                    &row_id,
                    caelum_core::application::presentation::entry_text(entry),
                )
                .selectable(true)
                .streaming(streaming)
                .reveal(if reduced { 0.0 } else { 0.12 })
                .render(&theme::thought(k))
                .key(format!("reasoning-md-{index}-{row_id}"))
                .pl(27.0),
            );
        } else {
            if files && presentation.paths.len() > 1 {
                let mut paths = row().gap(6.0);
                for path in &presentation.paths {
                    let path = path.clone();
                    paths = paths.child(
                        Button::new(&path)
                            .variant(ButtonVariant::GhostMuted)
                            .on_press_tx(move |s: &mut Workspace, tx| {
                                panels::open_link(s, index, &path, tx)
                            })
                            .build(k),
                    );
                }
                content =
                    content.child(col().w_full().pl(27.0).scroll_x().child(paths.self_start()));
            }
            for part in [Part::Command, Part::Arguments, Part::Error, Part::Output] {
                if !part.value(&presentation).is_empty() {
                    content = content.child(tool_output(s, k, index, entry, &presentation, part));
                }
            }
        }
    }
    content
}

pub(crate) fn output_font(k: &Kit) -> rune::TextStyle {
    rune::TextStyle {
        size: k.ty.small.size,
        line_height: k.ty.small.line_height + 2.,
        ..k.ty.mono
    }
}

pub(crate) fn output_rail(body: El, color: rune::Color) -> El {
    col().w_full().child(
        col()
            .w_full()
            .pl(10.0)
            .child(
                rune::el()
                    .w(1.0)
                    .fill(color)
                    .pin(Some(0.0), Some(0.0), None, Some(0.0)),
            )
            .child(body),
    )
}

fn tool_output(s: &Workspace, k: &Kit, index: usize, entry: &Entry, tool: &Tool, part: Part) -> El {
    let name = part.name(tool);
    let value = part.value(tool);
    let error = part == Part::Error;
    let row_id = live(s).app.sessions[index].transcript_id(entry);
    let key = format!("tool-output-{index}-{row_id}-{name}");
    let full_id = format!("{row_id}:{name}");
    let full = live(s).expanded.contains(&(index, full_id.clone()));

    let cutoff = value.char_indices().nth(12_000).map(|(i, _)| i);
    let displayed = if let Some(end) = cutoff.filter(|_| !full) {
        &value[..value[..end].rfind('\n').filter(|i| *i > 0).unwrap_or(end)]
    } else {
        value
    };
    let entry_id = entry.id.clone();
    let copy_key = format!("{key}-copy");
    let feedback_key = copy_key.clone();
    let mut body = col().w_full().gap(2.0).child(
        col()
            .w_full()
            .min_h(24.0)
            .pr(32.0)
            .children(error.then(|| ui::caption("Error", k).color(k.c.danger.fg)))
            .children(matches!(part, Part::Command | Part::Arguments).then(|| ui::caption(name, k)))
            .child(
                col()
                    .key(format!("{key}-scroll"))
                    .w_full()
                    .max_h(13. * output_font(k).line_height + 4.)
                    .scroll(rune::ScrollSpec {
                        stick_bottom: false,
                    })
                    .child(
                        col().w_full().pr(8.0).py(2.0).child(
                            part.body(k, tool, displayed)
                                .key(format!("{key}-text"))
                                .w_full(),
                        ),
                    )
                    .scroll_bar(k),
            )
            .child(
                crate::copy_feedback::button(
                    s,
                    &copy_key,
                    &format!("Copy {}", name.to_lowercase()),
                )
                .on_press(move |s: &mut Workspace, tx: &mut rune::Tx| {
                    let entries = &live(s).app.sessions[index].conversation.entries;
                    if let Some(e) = entries.iter().rev().find(|e| e.id == entry_id) {
                        let t = Tool::from_entry(e, 0);
                        crate::copy_feedback::text(
                            s,
                            tx,
                            feedback_key.clone(),
                            part.value(&t).to_owned(),
                        );
                    }
                })
                .build(k)
                .key(copy_key)
                .pin(None, Some(0.0), Some(0.0), None),
            ),
    );
    let lines = value.lines().count();
    if cutoff.is_some() || lines > 13 {
        let count = format!("{lines} line{}", if lines == 1 { "" } else { "s" });
        let mut footer = row().w_full().center_y().gap(8.0).child(
            ui::caption(
                if cutoff.is_some() && !full {
                    format!("Preview · {count} total")
                } else {
                    count
                },
                k,
            )
            .grow(1.0),
        );
        if cutoff.is_some() {
            let anchor = format!("{key}-expand");
            footer = footer.child(
                Button::new(if full {
                    "Show less"
                } else {
                    "Show full output"
                })
                .variant(ButtonVariant::GhostMuted)
                .on_press_tx(move |s: &mut Workspace, tx| {
                    tx.keep_on_screen(&anchor);
                    let set = &mut live_mut(s).expanded;
                    if !set.remove(&(index, full_id.clone())) {
                        set.insert((index, full_id.clone()));
                    }
                })
                .build(k)
                .h(24.0)
                .key(format!("{key}-expand")),
            );
        }
        body = body.child(footer);
    }
    output_rail(
        body,
        if error {
            k.c.danger.fg
        } else {
            k.c.border_muted
        },
    )
    .pl(27.0)
    .role("group")
    .label(format!("Tool {}", name.to_lowercase()))
    .key(key)
}

pub fn compaction(
    s: &Workspace,
    k: &Kit,
    reduced: bool,
    index: usize,
    entry: &Entry,
    prefix: &str,
) -> El {
    let outcome = if entry.error.is_empty() {
        caelum_core::application::presentation::outcome(entry.status(), entry.complete())
    } else {
        Outcome::Failure
    };
    let title = match outcome {
        Outcome::Running => "Compacting context…",
        Outcome::Failure => "Context compaction failed",
        Outcome::Interrupted => "Context compaction interrupted",
        Outcome::Success => "Context compacted",
        _ => "Context compaction",
    };
    let summary = caelum_core::application::presentation::entry_text(entry);
    let has_summary = !summary.trim().is_empty();
    let row_id = live(s).app.sessions[index].transcript_id(entry);
    let id = row_id.to_string();
    let expanded = has_summary && live(s).expanded.contains(&(index, id.clone()));
    let mut label = row()
        .gap(8.0)
        .center_y()
        .child(if outcome == Outcome::Running {
            ui::busy_text(title, k.ty.small_medium, k)
        } else {
            text(title)
                .font(k.ty.small_medium)
                .color(k.c.text_muted)
                .group_color(k.c.text_base)
        });
    if outcome != Outcome::Running {
        label = label.child(ui::outcome(outcome, k));
    }
    if has_summary {
        label = label.child(ui::disclosure(expanded, k));
    }
    let label = if has_summary {
        ui::inline_action(label.px(8.0).py(6.0).radius(6.0), k)
            .label(title)
            .description("Compaction summary")
            .expanded(expanded)
            .on_press(move |s: &mut Workspace, tx: &mut rune::Tx| {
                tx.keep_on_screen(format!("compaction-{index}-{id}"));
                let set = &mut live_mut(s).expanded;
                if !set.remove(&(index, id.clone())) {
                    set.insert((index, id.clone()));
                }
            })
    } else {
        label.px(8.0).py(6.0).role("status").label(title)
    };
    let line = || rune::el().grow(1.0).h(1.0).fill(k.c.border_muted);
    let mut body = col().w_full().gap(10.0).child(
        row()
            .w_full()
            .center_y()
            .gap(8.0)
            .child(line())
            .child(label.key(format!("compaction-{index}-{row_id}")))
            .child(line()),
    );
    if !entry.error.is_empty() {
        body = body.child(
            ui::caption(&entry.error, k)
                .color(k.c.danger.fg)
                .selectable(true),
        );
    }
    if expanded {
        let copy = summary.clone();
        body = body.child(
            col()
                .w_full()
                .pl(14.0)
                .child(rune::el().w(1.0).fill(k.c.border_muted).pin(
                    Some(0.0),
                    Some(0.0),
                    None,
                    Some(0.0),
                ))
                .child(
                    row()
                        .w_full()
                        .center_y()
                        .child(ui::caption("Context summary", k).grow(1.0))
                        .child({
                            let key = format!("copy-compaction-{index}-{row_id}");
                            let feedback = key.clone();
                            crate::copy_feedback::button(s, &key, "Copy context summary")
                                .on_press(move |s: &mut Workspace, tx: &mut rune::Tx| {
                                    crate::copy_feedback::text(
                                        s,
                                        tx,
                                        feedback.clone(),
                                        copy.clone(),
                                    );
                                })
                                .build(k)
                                .key(key)
                        }),
                )
                .child(
                    crate::diagrams::transcript(s, k, prefix, index, &row_id, summary)
                        .selectable(true)
                        .streaming(!entry.complete())
                        .reveal(if reduced { 0.0 } else { 0.12 })
                        .on_link_tx(move |s: &mut Workspace, url, tx| {
                            panels::open_link(s, index, url, tx)
                        })
                        .render(&theme::markdown(k))
                        .key(format!("compaction-md-{index}-{row_id}")),
                ),
        );
    }
    body
}

pub fn context(s: &Workspace, k: &Kit, index: usize, wide: bool) -> El {
    panels::context_meter(s, k, index, wide, false)
}
