use crate::{PLUS, Workspace, live::live, panels::Screen, ui};
use rune::{El, col, icon, row, text};
use rune_kit::Kit;

const MAX_TABS: usize = 4;

pub(crate) fn bar(s: &Workspace, k: &Kit) -> Option<El> {
    let l = s.live.as_ref()?;
    if l.panels.screen != Screen::Conversation || l.panels.overlay().is_some() {
        return None;
    }
    let selected = l.app.selected;
    let mut indices: Vec<usize> = l
        .app
        .sessions
        .iter()
        .enumerate()
        .filter(|(_, session)| !session.archived() && !session.forgotten())
        .map(|(i, _)| i)
        .collect();
    if indices.len() < 2 {
        return None;
    }
    indices.sort_by(|a, b| {
        l.app.sessions[*b]
            .last_activity
            .cmp(&l.app.sessions[*a].last_activity)
    });
    indices.truncate(MAX_TABS);
    if let Some(sel) = selected
        && !indices.contains(&sel)
        && l.app
            .sessions
            .get(sel)
            .is_some_and(|s| !s.archived() && !s.forgotten())
    {
        if indices.len() == MAX_TABS {
            indices.pop();
        }
        indices.insert(0, sel);
    }

    let mut strip = row()
        .key("thread-tabs-bar")
        .role("tablist")
        .label("Recent threads")
        .w_full()
        .h(32.0)
        .px(12.0)
        .gap(4.0)
        .center_y()
        .fill(k.c.bg_base);

    for index in indices {
        let session = &l.app.sessions[index];
        let active = selected == Some(index);
        let provider = ui::provider_name(session.scope.provider);
        let glyph = crate::models::brand_glyph(provider).map(|g| {
            icon(g, 11.0)
                .color(if active {
                    k.c.text_base
                } else {
                    k.c.icon_muted
                })
                .a11y_hidden()
        });
        let title = session
            .title
            .lines()
            .map(str::trim)
            .find(|line| !line.is_empty())
            .unwrap_or_else(|| session.title.trim());
        let tab = k
            .interactive(
                row()
                    .h(24.0)
                    .max_w(180.0)
                    .min_w(0.0)
                    .px(8.0)
                    .gap(5.0)
                    .center_y()
                    .radius(6.0)
                    .fill(if active {
                        k.c.layer_01
                    } else {
                        rune::Color::TRANSPARENT
                    })
                    .border(
                        1.0,
                        if active {
                            k.c.border_weak
                        } else {
                            rune::Color::TRANSPARENT
                        },
                    )
                    .children(glyph)
                    .child(
                        text(title)
                            .font(if active {
                                k.ty.small_medium
                            } else {
                                k.ty.small
                            })
                            .color(if active {
                                k.c.text_base
                            } else {
                                k.c.text_muted
                            })
                            .truncate()
                            .min_w(0.0)
                            .shrink(),
                    ),
            )
            .key(format!("thread-tab-{index}"))
            .role("tab")
            .label(title)
            .focusable(true)
            .focus_selected(active)
            .focus_ring(1.5, 0.0, k.c.border_focus)
            .on_press(move |s: &mut Workspace| {
                if live(s).app.sessions.get(index).is_some() {
                    crate::live::select_session(s, index);
                }
            });
        strip = strip.child(tab);
    }

    let new_btn = k
        .interactive(
            row()
                .size(24.0, 24.0)
                .center()
                .radius(6.0)
                .child(icon(&PLUS, 12.0).color(k.c.icon_muted).a11y_hidden()),
        )
        .key("thread-tabs-new")
        .role("button")
        .label("New session")
        .help("New session")
        .focusable(true)
        .focus_ring(1.5, 0.0, k.c.border_focus)
        .on_press(|s: &mut Workspace| crate::live::new_general_session(s));

    Some(
        col()
            .w_full()
            .child(strip.child(new_btn))
            .child(ui::divider(k)),
    )
}
