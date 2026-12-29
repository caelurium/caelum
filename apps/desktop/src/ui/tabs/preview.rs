//! A delayed, read-only look at the conversation behind a tab.
use super::{Open, Preview, context, identity, status};
use crate::{Workspace, live::live, theme, ui};
use caelum_core::application::presentation::{ActivityKind, excerpt, latest_assistant_message};
use rune::{El, col, row, text};
use rune_kit::{Kit, Placement, popover, shell::TabItemStatus};

pub(super) fn view(s: &Workspace, k: &Kit) -> Option<El> {
    let l = live(s);
    let tabs = &l.tabs;
    if tabs.preview != Preview::Open || tabs.drag.dragging().is_some() {
        return None;
    }
    let id = tabs.drag.hovered()?;
    let (_, tab) = tabs.visible_tab(id)?;
    let (title, provider) = identity(&l.app, tab);
    let detail = format!("{} · {provider}", context(l, tab));
    let body = col()
        .key("thread-preview")
        .role("tooltip")
        .label(title)
        .w(264.)
        .px(12.)
        .py(10.)
        .gap(2.)
        .child(
            text(title)
                .font(rune::TextStyle {
                    weight: k.ty.body_medium.weight,
                    ..theme::row_title(k)
                })
                .color(k.c.text_base)
                .wrap_anywhere()
                .max_lines(5),
        )
        .child(ui::caption(detail, k).wrap_anywhere().max_lines(4))
        .children(snippet(s, tab, title, k, 3))
        .on_any_press(|s: &mut Workspace, _, _, tx| {
            super::dismiss_preview(s, tx);
        });
    Some(popover::anchored(
        k,
        k.elevate(
            body.radius(k.radius.lg)
                .fill(k.c.surface_float)
                .border(1., k.c.border_base),
            &k.elevation.md,
        ),
        &format!("t-{id}"),
        Placement::Bottom,
        ui::POPUP_OFFSET,
    ))
}

pub(super) fn snippet(s: &Workspace, tab: &Open, title: &str, k: &Kit, lines: usize) -> Option<El> {
    let app = &live(s).app;
    let mut mark = None;
    let mut ink = k.c.text_base;
    let mut value = match tab {
        Open::Local { index, .. } => {
            let session = &app.sessions[*index];
            if let Some(activity) = crate::activity::session_activity(s, *index) {
                mark = Some(match activity.kind {
                    ActivityKind::Input | ActivityKind::Background => {
                        ui::status_dot(ui::activity_color(&activity, k))
                    }
                    _ => ui::busy_icon(&ui::MATRIX, 12., k),
                });
                match activity.kind {
                    ActivityKind::Working
                    | ActivityKind::Thinking
                    | ActivityKind::Responding
                    | ActivityKind::Tool => session
                        .focus_progress()
                        .map(str::to_owned)
                        .unwrap_or(activity.label),
                    _ => activity.label,
                }
            } else if let Some(message) = session.error.as_deref().or_else(|| {
                session
                    .conversation
                    .failure
                    .notice()
                    .map(|n| n.message.as_str())
            }) {
                ink = k.c.danger.fg;
                excerpt(message)
            } else if let Some(progress) = session.focus_progress() {
                match session.focus_next() {
                    Some(next) => format!("{progress}\nNext: {next}"),
                    None => progress.into(),
                }
            } else {
                latest_assistant_message(&session.conversation.entries)?
            }
        }
        Open::Vm(link) => {
            let (checkout, thread) = link.resolve(&app.remote.saved)?;
            if checkout.thread.editor_key(&link.checkout) == link.thread
                && let Some(activity) =
                    crate::remote::thread_activity(&app.remote, &link.checkout, checkout)
            {
                if status(app, tab, false) == Some(TabItemStatus::Busy) {
                    mark = Some(ui::busy_icon(&ui::MATRIX, 12., k));
                }
                activity
            } else {
                let reply = thread
                    .lines
                    .iter()
                    .rev()
                    .find(|line| line.speaker.is_assistant())?;
                excerpt(&reply.text)
            }
        }
    };
    if ui::markdown::has_markup(&value) {
        value = ui::markdown::plain_text(&value, None);
    }
    if value.is_empty() || value == title {
        return None;
    }
    Some(
        row()
            .w_full()
            .pt(5.)
            .center_y()
            .gap(6.)
            .children(mark.map(El::a11y_hidden))
            .child(
                text(value)
                    .font(k.ty.small)
                    .color(ink)
                    .min_w(0.)
                    .shrink()
                    .wrap_anywhere()
                    .max_lines(lines),
            ),
    )
}
