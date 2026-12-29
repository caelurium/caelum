//! Project rail on the left of the tab strip.
//!
//! Pinned projects stay anchored first (even with zero open tabs), followed by
//! any other projects with open threads. Clicking a project switches the strip
//! to that project's threads.
use super::{TabItemStatus, groups, layout, select};
use crate::{
    Workspace,
    live::{live, live_mut},
    ui,
};
use rune::{El, Tx, col, el, row};
use rune_kit::Kit;

const SIZE: f32 = 28.;
const DIVIDER_SPACE: f32 = 1. + layout::GAP * 2.;

fn open(s: &mut Workspace, path: &str) {
    let l = live_mut(s);
    if l.tabs.groups.project_slot(path).is_some() {
        select(s, &format!("project-{path}"));
    } else if let Some(index) = l.app.project_session(path) {
        crate::live::select_session(s, index);
    }
}

pub(super) fn rail(s: &Workspace, k: &Kit, viewport: Option<f32>) -> Option<(El, f32)> {
    let l = live(s);
    if l.tabs.chats || !l.tabs.groups.rail_active(&l.app) {
        return None;
    }
    let projects = l.tabs.groups.rail_projects(&l.app);
    if projects.is_empty() {
        return None;
    }
    // Keep the active conversation and trailing actions reachable at compact widths.
    let pitch = SIZE + layout::GAP;
    let capacity = (viewport.unwrap_or(f32::INFINITY) / 3. / pitch)
        .floor()
        .max(1.);
    let rail_width = capacity.min(projects.len() as f32) * pitch - layout::GAP;
    let mut badges = row().self_start().center_y().gap(layout::GAP);
    for path in &projects {
        let id = format!("t-project-{path}");
        let name = crate::checkouts::project_heading(l, path);
        let slot = l.tabs.groups.project_slot(path);
        let active = slot.is_some_and(|slot| slot.active);
        let pinned = l.app.preferences.pinned_projects.iter().any(|p| p == path);
        let count = slot.map_or(0, |s| s.len);
        let status = slot
            .filter(|slot| !slot.active)
            .and_then(|slot| groups::summary(l, slot));
        let activity = status.map(|status| match status {
            TabItemStatus::Attention => ("Needs attention", ui::status_dot(k.c.warning.fg)),
            TabItemStatus::Failed => ("Failed", ui::status_dot(k.c.danger.fg)),
            TabItemStatus::Busy => ("Working", super::switching::ring(k)),
            _ => ("Unread", ui::status_dot(k.c.text_accent)),
        });
        let target = path.clone();
        let label = if pinned && count == 0 {
            format!("{name} · pinned project")
        } else if count == 1 {
            format!("{name} · 1 tab")
        } else {
            format!("{name} · {count} tabs")
        };
        let mut button = ui::inline_action(row().size(SIZE, SIZE).center(), k)
            .key(&id)
            .label(label)
            .help(format!(
                "{name}\n{}",
                crate::checkouts::project_location(&l.app, path)
            ))
            .expanded(active)
            .press_on_return()
            .radius(k.radius.md)
            .hover(k.c.hover)
            .on_press(move |s: &mut Workspace, _: &mut Tx| open(s, &target))
            .child(l.feed.project_badge(&l.app, Some(path), k).size(16., 16.));
        if let Some((description, mark)) = activity {
            button =
                button
                    .description(description)
                    .child(mark.pin(None, Some(2.), Some(2.), None));
        }
        if active {
            button = button.fill(k.c.layer_02).border(1., k.c.border_weak);
        }
        badges = badges.child(crate::context::project_tab(button, path, id));
    }
    let mut rail = col()
        .key("project-pins")
        .size(rail_width, SIZE)
        .scroll_x()
        .child(badges);
    if projects.len() as f32 > capacity {
        rail = rail.scroll_fade(rune::ScrollFade::strength(10.));
    }
    let strip = row()
        .center_y()
        .gap(layout::GAP)
        .child(rail)
        .child(el().w(1.).h(16.).fill(k.c.border_weak).a11y_hidden());
    Some((strip, rail_width + DIVIDER_SPACE))
}
