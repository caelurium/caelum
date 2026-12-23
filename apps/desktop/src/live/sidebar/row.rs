use crate::ui;
use caelum_core::application::FeedSession;
use rune::{Align, Anim, Color, El, Side, col, row, text};
use rune_kit::Kit;

pub(super) const HEIGHT: f32 = 54.0;
pub(super) const BRANCH_WIDTH: f32 = 248.;
const GLYPH: f32 = 14.;
const GUTTER: f32 = 8.;
// Keep the entire status mark and its guide mask outside the row's hover,
// focus and selection surfaces, including at the rounded top left corner.
pub(super) const GUIDE_CLEARANCE: f32 = GLYPH / 2. + 1.;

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
    pub running: bool,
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
    pub grouped: bool,
    pub unread: bool,
    pub indicator_help: &'a str,
    pub child: Option<Child>,
    pub owner: Option<&'a str>,
    pub pull_request: Option<El>,
    pub summary: Option<Summary>,
    pub status: Option<(&'a str, &'a str, Color, Option<String>)>,
    pub detail: &'a str,
    pub machine: Option<&'a str>,
    pub title: &'a str,
    pub age: &'a str,
    pub mark: Option<El>,
    pub actions: Option<(El, bool)>,
}

pub(super) fn provider_help(provider: &str, model: Option<&str>) -> String {
    match model.filter(|model| !model.is_empty()) {
        Some(model) => format!("{provider} · {model}"),
        None => provider.to_owned(),
    }
}

fn trailing(age: &str, actions: Option<(El, bool)>, k: &Kit) -> El {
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
            || self.owner.is_some()
            || !self.detail.is_empty()
            || self.machine.is_some()
            || self.pull_request.is_some()
            || self.status.is_some();
        let compact = !has_metadata && self.summary.is_none();
        // In a project section the guide doubles as the activity column.
        // A status change must not move the title or compete with its width.
        let mut heading = row().w_full().gap(GUTTER).center_y();
        let indicator = row()
            .size(GLYPH, 20.)
            .center()
            .help(self.indicator_help)
            .help_above();
        if self.grouped {
            if let Some(mark) = self.mark.take() {
                heading = heading.child(
                    indicator
                        .key("session-indicator")
                        .absolute(
                            -GUTTER - GUIDE_CLEARANCE - GLYPH / 2.,
                            if compact { 6. } else { 0. },
                        )
                        .fill(k.c.surface_weak)
                        .child(mark),
                );
            }
        } else {
            heading = heading.child(indicator.children(self.mark.take()));
        }
        let mut title_inset = if self.grouped { 0. } else { GLYPH + GUTTER };
        if let Some(child) = self.child.as_ref().filter(|child| child.adjacent) {
            title_inset += GLYPH + GUTTER;
            heading = heading.child(
                rune::icon(&ui::REPLY, GLYPH)
                    .key("child-connector")
                    .color(k.c.icon_muted)
                    .help(&child.help)
                    .a11y_hidden(),
            );
        }
        let label = text(title)
            .font(rune::TextStyle {
                weight: if selected || self.unread {
                    600.0
                } else {
                    k.ty.ui_medium.weight
                },
                ..crate::theme::row_title(k)
            })
            .color(k.c.text_base)
            .truncate()
            .min_w(0.0)
            .grow(1.0);
        let heading = heading.child(if let Some(summary) = &self.summary {
            let index = summary.index;
            preview_trigger(label.key(format!("session-title-{index}")), index)
        } else {
            label
                .help(format!("{title}\n{}", self.indicator_help))
                .help_side(Side::Right)
        });
        let settled = self.summary.as_ref().is_some_and(|s| !s.running)
            && !selected
            && self.owner.is_none()
            && self.child.is_none()
            && self.status.is_none();
        let content = if compact {
            heading.h(32.).child(trailing(self.age, self.actions, k))
        } else {
            let metadata = has_metadata && !settled;
            let extra_line = metadata && self.summary.is_some();
            let heading = if settled {
                heading.child(trailing(self.age, self.actions.take(), k))
            } else {
                heading
            };
            let summary = self.summary.take().map(|summary| {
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
                    .children(if settled {
                        self.pull_request.take()
                    } else {
                        (!metadata).then(|| trailing(self.age, self.actions.take(), k))
                    })
            });
            col()
                .w_full()
                .min_h(HEIGHT - 4.0)
                .py(6.0)
                .gap(if extra_line { 1. } else { 2. })
                .child(heading)
                .children(summary)
                .children(metadata.then(|| self.metadata(k)))
        };
        let hover =
            k.c.hover
                .alpha(k.c.hover.a * if selected { 0.3 } else { 0.7 });
        k.interactive_with(
            content
                .px(8.0)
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
        let child = self.child.is_some();
        let show_parent = self.child.as_ref().is_some_and(|c| c.label.is_some());
        let show_detail = !child
            && !self.detail.is_empty()
            && (self.pull_request.is_none() || (self.owner.is_none() && self.status.is_none()))
            && self
                .status
                .as_ref()
                .is_none_or(|(_, _, _, key)| key.is_none());
        let status = self.status.map(|(value, label, ink, key)| {
            let status = text(value)
                .font(k.ty.small)
                .color(ink)
                .role("status")
                .label(label);
            // Let the parent title yield to a short status before truncating both.
            let status = if key.is_some() {
                status
                    .min_w(0.)
                    .shrink()
                    .truncate()
                    .help_when_truncated(label)
            } else if show_parent {
                status
            } else {
                status.max_w(128.0).truncate().help_when_truncated(label)
            };
            match key {
                Some(key) => status.key(key),
                None => status.key("session-status"),
            }
        });
        let separator = || text("·").font(k.ty.small).color(k.c.text_faint);
        let separate_detail = show_detail && (self.owner.is_some() || status.is_some());
        let separate_status =
            (child || self.owner.is_some()) && self.pull_request.is_none() && status.is_some();
        // Let the PR use the same icon column as the host and child markers.
        // A PR after one of those labels stays inline.
        let leading_pr = self.pull_request.is_some() && !child && self.owner.is_none();
        let gap = if show_detail || show_parent || leading_pr {
            4.0
        } else {
            2.0
        };
        let mut meta = row().w_full().h(16.0).gap(gap).center_y().pl(
            if self.grouped || self.machine.is_some() || child || leading_pr {
                0.
            } else {
                GLYPH + GUTTER
            },
        );
        if let Some(child) = self.child {
            let label = text(child.label.as_deref().unwrap_or("Child"))
                .font(k.ty.small)
                .color(k.c.text_muted)
                .key(child.key);
            meta = meta
                .help(child.help)
                .help_side(Side::Right)
                .children((!child.adjacent).then(|| {
                    rune::icon(&ui::REPLY, GLYPH)
                        .color(k.c.icon_muted)
                        .mr(GUTTER - gap)
                        .a11y_hidden()
                }))
                .child(if show_parent { label.truncate() } else { label })
                .children(self.owner.is_some().then(separator));
        } else if let Some(endpoint) = self.machine {
            // Anchor the whole address beside the row, clear of its actions.
            meta = meta
                .key("session-machine")
                .help(endpoint)
                .help_side(Side::Right);
        }
        let meta = meta
            .children(self.machine.map(|_| {
                rune::icon(&ui::SERVER, GLYPH)
                    .color(k.c.icon_muted)
                    .mr(GUTTER - gap)
                    .a11y_hidden()
            }))
            .children(self.owner.map(|owner| {
                let mut label = text(owner)
                    .font(k.ty.small)
                    .color(k.c.text_muted)
                    .min_w(0.0)
                    .shrink();
                if show_detail || self.pull_request.is_some() || status.is_some() {
                    label = label.max_w(100.);
                }
                if self.machine.is_some() {
                    label.truncate_middle()
                } else {
                    label.truncate().help_when_truncated(owner)
                }
            }))
            .children(separate_status.then(separator))
            .children(self.pull_request.map(|pr| {
                if leading_pr && !self.grouped {
                    pr.pl(1.).gap(GUTTER + 1.)
                } else {
                    pr
                }
            }))
            .children(status)
            .children(separate_detail.then(|| separator().key("session-detail-separator")));
        let end = trailing(self.age, self.actions, k);
        if show_detail {
            let detail = ui::metadata(self.detail, k)
                .truncate_middle()
                .min_w(0.0)
                .grow(1.0);
            let detail = if self.machine.is_some() {
                detail
            } else {
                detail
                    .help_when_truncated(self.detail)
                    .help_side(Side::Right)
            };
            meta.child(detail).child(end)
        } else {
            meta.child(end.grow(1.0))
        }
    }
}
