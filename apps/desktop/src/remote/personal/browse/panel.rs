use super::{Browser, Phase, navigate};
use crate::{Workspace, ui};
use rune::{El, col, row, text};
use rune_kit::{ButtonVariant, Kit};

impl Browser {
    pub(in crate::remote::personal) fn view(&self, k: &Kit) -> El {
        let panel = || col().w_full().min_w(0.).gap(0.);
        match &self.phase {
            Phase::Ready(listing) => listing.view(k),
            Phase::Loading { .. } => panel().child(
                ui::busy_text("Reading folders…", k.ty.small, k)
                    .role("status")
                    .key("ssh-browse-loading"),
            ),
            Phase::Failed {
                error,
                retry,
                requested,
            } => panel().child(
                col()
                    .w_full()
                    .gap(4.0)
                    .role("alert")
                    .key("ssh-browse-error")
                    .child(
                        text("Couldn’t read this folder")
                            .font(k.ty.small_medium)
                            .color(k.c.danger.fg),
                    )
                    .child(ui::caption(error, k).selectable(true))
                    .children(retry.then(|| {
                        let owner = self.target.machine_id.clone();
                        let directory = requested.clone();
                        row().w_full().justify_end().child(
                            ui::Button::new("Retry")
                                .variant(ButtonVariant::Neutral)
                                .on_press(move |s: &mut Workspace| {
                                    navigate(s, &owner, directory.clone())
                                })
                                .build(k)
                                .key("ssh-browse-retry"),
                        )
                    })),
            ),
        }
        .key("ssh-browser")
    }
}
