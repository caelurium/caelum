use caelum_core::application::FeedSession;
use rune::{Color, El, col, row, text};
use rune_kit::Kit;

pub(super) const HEIGHT: f32 = 58.0;

pub(super) fn key(session: &FeedSession) -> String {
    match session {
        FeedSession::Local(i) => format!("live-session-{i}"),
        FeedSession::Vm(link) => format!("vm-session-{}/{}", link.checkout, link.thread),
    }
}

pub(super) struct Card<'a> {
    pub badge: Option<El>,
    pub glyph: Option<El>,
    pub project: &'a str,
    pub title: &'a str,
    pub provider: &'a str,
    pub age: &'a str,
    pub ink: Color,
    pub mark: Option<El>,
}

impl Card<'_> {
    pub fn build(self, k: &Kit, bottom: El, selected: bool, position: usize, count: usize) -> El {
        let title = self
            .title
            .lines()
            .map(str::trim)
            .find(|line| !line.is_empty())
            .unwrap_or_else(|| self.title.trim());
        let has_project = !self.project.is_empty();
        let _ = self.ink;
        let description = if has_project {
            format!("{} · {}", self.provider, self.project)
        } else {
            self.provider.to_owned()
        };
        k.interactive(
            col()
                .w_full()
                .h(HEIGHT - 4.0)
                .px(8.)
                .py(6.)
                .gap(2.)
                .hover_group()
                .child(
                    row()
                        .w_full()
                        .gap(6.)
                        .center_y()
                        .children(self.mark)
                        .children(self.glyph)
                        .child(
                            text(title)
                                .font(k.ty.ui_medium)
                                .color(k.c.text_base)
                                .truncate()
                                .min_w(0.)
                                .grow(1.),
                        )
                        .child(
                            text(self.age)
                                .key("session-age")
                                .font(k.ty.small)
                                .color(k.c.text_faint),
                        ),
                )
                .child(
                    row()
                        .w_full()
                        .gap(5.)
                        .center_y()
                        .children(self.badge)
                        .children(has_project.then(|| {
                            text(self.project)
                                .font(k.ty.small)
                                .color(k.c.text_muted)
                                .max_w(88.)
                                .truncate()
                        }))
                        .child(bottom.grow(1.).min_w(0.)),
                ),
        )
        .role("listitem")
        .label(title)
        .description(description)
        .focusable(true)
        .focus_selected(selected)
        .focus_group()
        .focus_ring(1., 0., k.c.border_focus)
        .position_in_set(position + 1, count)
    }
}
