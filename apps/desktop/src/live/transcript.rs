use std::{
    collections::{HashSet, hash_map::DefaultHasher},
    hash::{Hash, Hasher},
    ops::Range,
};

use caelum_core::application::EntryKind;
use rune::{El, ScrollSpec, TextEdit, col, icon, row, text};
use rune_kit::{ButtonVariant, Kit, glyphs};

use crate::ui::Button;
use crate::{Workspace, quiet_button, theme, ui};

mod timeline;
use timeline::timeline_row;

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
    live.capture_density_anchor();
    if index >= live.app.sessions.len() {
        return ui::empty(
            "Session unavailable",
            "Close the split pane or select another session.",
            k,
        );
    }
    let prefix = if split { "split" } else { "live" };
    let peaceful = live.app.preferences.peaceful_mode;
    let density = theme::density(live.app.preferences.density);
    let clearance = transcript_clearance(live);
    let session = &live.app.sessions[index];
    let (visible, rows_hash) =
        live.caches
            .rows
            .borrow_mut()
            .get_or_build(index, session, peaceful, density.preset);
    let mut version = DefaultHasher::new();
    rows_hash.hash(&mut version);
    density.preset.hash(&mut version);
    (clearance.round() as u32).hash(&mut version);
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
                density.estimated_row_height,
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
                        density,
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
                let next: HashSet<_> = positions
                    .iter()
                    .filter_map(|i| {
                        entries
                            .get(*i)
                            .map(|e| (index, l.app.sessions[index].transcript_id(e).into_owned()))
                    })
                    .collect();
                if split {
                    l.secondary_prompt = current.map(|id| (index, id));
                    l.secondary_visible_entries = next;
                } else {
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

pub(super) fn transcript_clearance(l: &super::Live) -> f32 {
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
