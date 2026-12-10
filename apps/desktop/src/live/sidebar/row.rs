use caelum_core::application::FeedSession;
use rune::{Color, El, col, row, text};
use rune_kit::Kit;

pub(super) const HEIGHT: f32 = 48.0;

pub(super) fn key(session: &FeedSession) -> String {
    match session {
        FeedSession::Local(i) => format!("live-session-{i}"),
        FeedSession::Vm(link) => format!("vm-session-{}/{}", link.checkout, link.thread),
    }
}

pub(super) struct Card<'a> {
    pub glyph: Option<El>,
    pub project: &'a str,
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
        let description = if self.detail.is_empty() {
            format!("{} · {}", self.project, self.age)
        } else {
            format!("{} · {} · {}", self.project, self.detail, self.age)
        };
        let status = self.status.map(|(value, label, ink, key)| {
            let status = text(value)
                .font(k.ty.small)
                .color(ink)
                .max_w(96.0)
                .truncate()
                .shrink()
                .role("status")
                .label(label);
            match key {
                Some(key) => status.key(key),
                None => status,
            }
        });
        let mut meta = row()
            .w_full()
            .h(16.0)
            .gap(4.0)
            .center_y()
            .child(
                text(self.project)
                    .font(k.ty.small)
                    .color(k.c.text_muted)
                    .max_w(76.0)
                    .truncate()
                    .min_w(0.0),
            )
            .child(text("·").font(k.ty.small).color(k.c.text_faint));
        if let Some(pull_request) = self.pull_request {
            meta = meta.child(pull_request);
        }
        if status.is_some() {
            meta = meta
                .children(status)
                .child(text("·").font(k.ty.small).color(k.c.text_faint));
        }
        meta = meta
            .child(
                text(self.detail)
                    .font(k.ty.small)
                    .color(k.c.text_muted)
                    .truncate()
                    .min_w(0.0)
                    .grow(1.0),
            )
            .child(
                text(self.age)
                    .key("session-age")
                    .font(k.ty.small)
                    .color(k.c.text_faint)
                    .shrink(),
            );
        k.interactive(
            col()
                .w_full()
                .h(HEIGHT - 4.0)
                .px(8.0)
                .py(4.0)
                .gap(1.0)
                .hover_group()
                .child(
                    row()
                        .w_full()
                        .gap(6.0)
                        .center_y()
                        .children(self.mark)
                        .children(self.glyph)
                        .child(
                            text(title)
                                .font(k.ty.ui_medium)
                                .color(k.c.text_base)
                                .truncate()
                                .min_w(0.0)
                                .grow(1.0),
                        )
                        .children(self.actions),
                )
                .child(meta),
        )
        .role("listitem")
        .label(title)
        .description(description)
        .focusable(true)
        .focus_selected(selected)
        .focus_group()
        .focus_ring(1.0, 0.0, k.c.border_focus)
        .position_in_set(position + 1, count)
    }
}
