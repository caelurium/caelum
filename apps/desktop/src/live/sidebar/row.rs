use crate::ui;
use caelum_core::application::FeedSession;
use rune::{Align, Anim, Color, El, Side, col, row, text};
use rune_kit::{Kit, Loader};

pub(super) const HEIGHT: f32 = 50.;
pub(super) const GAP: f32 = 4.;
const GLYPH: f32 = 14.;
const GUTTER: f32 = 6.;
const INSET: f32 = GLYPH + GUTTER;

pub(super) fn spinner(k: &Kit) -> El {
    Loader::new()
        .size(GLYPH)
        .build(k)
        .key("status-running")
        .label("Running")
}

pub(super) fn key(session: &FeedSession) -> String {
    match session {
        FeedSession::Local(i) => format!("live-session-{i}"),
        FeedSession::Vm(link) => format!("vm-session-{}/{}", link.checkout, link.thread),
    }
}

pub(super) struct Child {
    pub key: String,
    pub label: Option<String>,
    pub help: String,
    pub adjacent: bool,
}

pub(super) struct Summary {
    pub index: usize,
    pub line: El,
}

fn preview_trigger(label: El, index: usize) -> El {
    use std::time::Duration;
    label
        .hover_delays(Duration::from_millis(500), Duration::ZERO)
        .on_hover_change(move |s: &mut crate::Workspace, inside, _| {
            let preview = &mut super::live_mut(s).feed.navigation.preview;
            if inside || *preview == Some(index) {
                *preview = inside.then_some(index);
            }
        })
}

pub(super) struct Card<'a> {
    pub unread: bool,
    pub indicator_help: String,
    pub child: Option<Child>,
    pub project: Option<&'a str>,
    pub pull_request: Option<El>,
    pub summary: Option<Summary>,
    pub status: Option<(&'a str, &'a str, Color, Option<String>)>,
    pub reminder: Option<&'a str>,
    pub branch: Option<&'a str>,
    pub history: Option<String>,
    pub machine: Option<(&'a str, &'a str)>,
    pub title: &'a str,
    pub age: String,
    pub mark: Option<El>,
    pub actions: Option<(El, bool)>,
}

pub(super) fn provider_help(provider: &str, model: Option<&str>) -> String {
    match model.filter(|model| !model.is_empty()) {
        Some(model) => format!("{provider} · {model}"),
        None => provider.to_owned(),
    }
}

fn trailing(age: String, actions: Option<(El, bool)>, k: &Kit) -> El {
    let age = ui::metadata(age, k)
        .key("session-age")
        .align(Align::End)
        .color(k.c.text_faint);
    let Some((actions, revealed)) = actions else {
        return age;
    };
    // Let the wider of the timestamp and controls size one shared slot.
    // Clear the outgoing content before fading in its replacement.
    row()
        .key("session-trailing")
        .equal_columns(1)
        .center_y()
        .child(
            age.grid_cell(0)
                .group_opacity(if revealed { 0.0 } else { 1.0 }, 0.0)
                .group_motion(Anim::INSTANT, k.motion.control),
        )
        .child(
            actions
                .grid_cell(0)
                .justify_end()
                .mr(-6.) // Align the last glyph with the project disclosure.
                .group_opacity(if revealed { 1.0 } else { 0.0 }, 1.0)
                .group_motion(k.motion.control, Anim::INSTANT),
        )
}

impl Card<'_> {
    pub fn build(mut self, k: &Kit, selected: bool, position: usize, count: usize) -> El {
        let title = ui::tabs::title_line(self.title);
        let has_metadata = self.child.is_some()
            || self.project.is_some()
            || self.branch.is_some()
            || self.history.is_some()
            || self.machine.is_some()
            || self.pull_request.is_some()
            || self.reminder.is_some()
            || self.status.is_some();
        let compact = !has_metadata && self.summary.is_none();
        let label = text(title)
            .font(if selected || self.unread {
                k.ty.ui_medium
            } else {
                k.ty.ui
            })
            .color(k.c.text_base)
            .shrink()
            .wrap_anywhere()
            .max_lines(2)
            .grow(1.0);
        let label = if let Some(summary) = &self.summary {
            let index = summary.index;
            preview_trigger(label.key(format!("session-title-{index}")), index)
        } else {
            label
                .help(format!("{title}\n{}", self.indicator_help))
                .help_side(Side::Right)
        };
        // Reserve the same column for idle, waiting and running sessions.
        let mut heading = row().w_full().gap(GUTTER).items_start().child(
            row()
                .key("session-indicator")
                .size(GLYPH, 20.)
                .center()
                .help(std::mem::take(&mut self.indicator_help))
                .help_above()
                .children(self.mark.take()),
        );
        let mut title_inset = INSET;
        if let Some(child) = self.child.as_ref().filter(|child| child.adjacent) {
            title_inset += INSET;
            heading = heading.child(
                rune::icon(&ui::REPLY, GLYPH)
                    .key("child-connector")
                    .mt(3.)
                    .color(k.c.icon_muted)
                    .help(&child.help)
                    .a11y_hidden(),
            );
        }
        let heading = heading.child(label);
        let content = if compact {
            heading.py(6.).child(trailing(self.age, self.actions, k))
        } else {
            let extra_line = has_metadata && self.summary.is_some();
            let summary =
                self.summary.take().map(|summary| {
                    row()
                        .w_full()
                        .h(16.)
                        .pl(title_inset)
                        .gap(4.)
                        .center_y()
                        .child(preview_trigger(
                            summary.line.min_w(0.).grow(1.),
                            summary.index,
                        ))
                        .children((!has_metadata).then(|| {
                            trailing(std::mem::take(&mut self.age), self.actions.take(), k)
                        }))
                });
            col()
                .w_full()
                .min_h(HEIGHT)
                .py(6.0)
                .gap(if extra_line { 1. } else { 2. })
                .child(heading)
                .children(summary)
                .children(has_metadata.then(|| self.metadata(k)))
        };
        let hover =
            k.c.hover
                .alpha(k.c.hover.a * if selected { 0.3 } else { 0.7 });
        k.interactive_with(
            content
                .pl(6.)
                .pr(8.)
                .radius(k.radius.md)
                .fill(if selected {
                    ui::tonal_fill(k)
                } else {
                    Color::TRANSPARENT
                })
                .hover_group()
                .hover_motion(k.motion.control, k.motion.control),
            hover,
            k.c.pressed,
        )
        .role("listitem")
        .label(title)
        .focusable(true)
        .focus_selected(selected)
        .focus_group()
        .focus_ring(1.5, -1.5, k.c.border_focus)
        .position_in_set(position + 1, count)
    }

    fn metadata(self, k: &Kit) -> El {
        // Wrap whole fields before sacrificing a branch or a live status. Keep
        // the age/action slot out of the wrap so hovering never moves a link.
        let mut fields = row()
            .w(0.)
            .grow(1.)
            .min_w(0.)
            .flex_wrap()
            .gaps(1., 6.)
            .center_y();
        let label = |value: &str| text(value).font(k.ty.small).color(k.c.text_muted);
        let leading_pr = self.child.is_none() && self.machine.is_none() && self.project.is_none();
        let leading_machine = self.child.is_none();
        if let Some(child) = self.child {
            fields = fields.child(
                row()
                    .ml(if child.adjacent { 0. } else { -INSET })
                    .center_y()
                    .gap(GUTTER)
                    .shrink()
                    .min_w(0.)
                    .help(child.help)
                    .help_side(Side::Right)
                    .children((!child.adjacent).then(|| {
                        rune::icon(&ui::REPLY, GLYPH)
                            .color(k.c.icon_muted)
                            .a11y_hidden()
                    }))
                    .child(
                        label(child.label.as_deref().unwrap_or("Child"))
                            .key(child.key)
                            .min_w(0.)
                            .truncate(),
                    ),
            );
        }
        let fields = fields
            .children(self.machine.map(|(name, _)| {
                row()
                    .ml(if leading_machine { -INSET } else { 0. })
                    .center_y()
                    .gap(GUTTER)
                    .min_w(0.)
                    .shrink()
                    .child(
                        rune::icon(&ui::SERVER, GLYPH)
                            .color(k.c.icon_muted)
                            .a11y_hidden(),
                    )
                    .child(label(name).min_w(0.).truncate_middle())
            }))
            .children(self.project.map(|project| {
                label(project)
                    .min_w(0.)
                    .truncate_middle()
                    .help_when_truncated(project)
            }))
            .children(self.pull_request.map(|pr| {
                if leading_pr {
                    pr.ml(-INSET).px(0.).gap(GUTTER)
                } else {
                    pr
                }
            }))
            .children(self.status.map(|(value, full, ink, key)| {
                label(value)
                    .key(key.as_deref().unwrap_or("session-status"))
                    .color(ink)
                    .role("status")
                    .label(full)
                    .shrink()
                    .wrap_anywhere()
                    .max_lines(2)
                    .help_when_truncated(full)
            }))
            .children(
                self.reminder
                    .map(|value| label(value).role("status").label(value)),
            )
            .children(self.branch.map(|branch| {
                label(branch)
                    .color(k.c.text_faint)
                    .shrink()
                    .wrap_anywhere()
                    .max_lines(2)
                    .help_when_truncated(branch)
                    .help_side(Side::Right)
            }))
            .children(
                self.history
                    .map(|id| ui::metadata(id, k).min_w(0.).truncate_middle()),
            );
        let meta = row()
            .w_full()
            .pl(INSET)
            .gap(4.)
            .items_start()
            .child(fields)
            .child(
                row()
                    .h(16.)
                    .center_y()
                    .child(trailing(self.age, self.actions, k)),
            );
        // Anchor the full address beside the row, clear of its actions.
        if let Some((_, endpoint)) = self.machine {
            meta.key("session-machine")
                .help(endpoint)
                .help_side(Side::Right)
        } else {
            meta
        }
    }
}
