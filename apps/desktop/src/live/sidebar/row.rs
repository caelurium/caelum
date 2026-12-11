use crate::ui;
use caelum_core::application::FeedSession;
use rune::{Color, El, col, row, text};
use rune_kit::Kit;

pub(super) const HEIGHT: f32 = 54.0;

pub(super) fn key(session: &FeedSession) -> String {
    match session {
        FeedSession::Local(i) => format!("live-session-{i}"),
        FeedSession::Vm(link) => format!("vm-session-{}/{}", link.checkout, link.thread),
    }
}

pub(super) struct Card<'a> {
    pub glyph: Option<El>,
    pub project: Option<&'a str>,
    pub pull_request: Option<El>,
    pub status: Option<(&'a str, &'a str, Color, Option<String>)>,
    pub detail: &'a str,
    pub title: &'a str,
    pub age: &'a str,
    pub mark: Option<El>,
    pub actions: Option<El>,
}

impl Card<'_> {
    pub fn build(self, k: &Kit, selected: bool, position: usize, count: usize) -> El {
        let title = self
            .title
            .lines()
            .map(str::trim)
            .find(|line| !line.is_empty())
            .unwrap_or_else(|| self.title.trim());
        let show_branch = !self.detail.is_empty()
            && self.pull_request.is_none()
            && self
                .status
                .as_ref()
                .is_none_or(|(_, _, _, key)| key.is_none());
        let status = self.status.map(|(value, label, ink, key)| {
            let status = text(value)
                .font(k.ty.small)
                .color(ink)
                .max_w(128.0)
                .truncate()
                .shrink()
                .role("status")
                .label(label);
            match key {
                Some(key) => status.key(key),
                None => status,
            }
        });
        let separator = || text("·").font(k.ty.small).color(k.c.text_faint);
        let separate_branch = show_branch && (self.project.is_some() || status.is_some());
        let meta = row()
            .w_full()
            .h(16.0)
            .gap(4.0)
            .center_y()
            .pl(20.)
            .children(self.project.map(|project| {
                text(project)
                    .font(k.ty.small)
                    .color(k.c.text_muted)
                    .max_w(100.0)
                    .help_when_truncated(project)
                    .truncate()
                    .min_w(0.0)
                    .shrink()
            }))
            .children(
                (self.project.is_some() && self.pull_request.is_none() && status.is_some())
                    .then(separator),
            )
            .children(self.pull_request)
            .children(status)
            .children(separate_branch.then(separator))
            .child(
                if show_branch {
                    ui::metadata(self.detail, k)
                        .truncate()
                        .help_when_truncated(self.detail)
                } else {
                    rune::el()
                }
                .min_w(0.0)
                .grow(1.0),
            )
            .child(
                ui::metadata(self.age, k)
                    .key("session-age")
                    .color(k.c.text_faint)
                    .shrink(),
            );
        k.interactive(
            col()
                .w_full()
                .h(HEIGHT - 4.0)
                .px(8.0)
                .py(6.0)
                .gap(2.0)
                .hover_group()
                .child(
                    row()
                        .w_full()
                        .gap(6.0)
                        .center_y()
                        .child(
                            row()
                                .size(14., 20.)
                                .center()
                                .children(self.mark)
                                .children(self.glyph),
                        )
                        .child(
                            text(title)
                                .font(rune::TextStyle {
                                    weight: if selected {
                                        600.0
                                    } else {
                                        k.ty.ui_medium.weight
                                    },
                                    ..crate::theme::row_title(k)
                                })
                                .color(k.c.text_base)
                                .truncate()
                                .help_when_truncated(title)
                                .min_w(0.0)
                                .grow(1.0),
                        )
                        .children(
                            self.actions
                                .map(|actions| actions.pin(None, Some(0.0), Some(0.0), None)),
                        ),
                )
                .child(meta),
        )
        .role("listitem")
        .label(title)
        .focusable(true)
        .focus_selected(selected)
        .focus_group()
        .focus_ring(1.5, -1.5, k.c.border_focus)
        .position_in_set(position + 1, count)
    }
}
