mod windows;

use super::label;
use crate::{Workspace, live::Live, ui};
use caelum_core::application::{Provider, Scope, Task};
use rune::{El, LineCap, Shape, TextStyle, canvas, col, icon, row, text};
use rune_kit::Kit;
use windows::{Group, Window};

fn scopes(l: &Live) -> Vec<Scope> {
    let state = &l.commands.stats;
    let Some(project) = state.project.as_ref().or(state.target.as_ref()) else {
        return vec![];
    };
    let available = l.app.available_providers(Some(project));
    [Provider::OpenCode, Provider::Antigravity, Provider::Codex]
        .into_iter()
        .filter(|p| {
            state
                .provider
                .is_none_or(|selected| selected.name() == p.name())
        })
        .filter_map(|provider| {
            let cached = |path: &str| {
                l.app
                    .services
                    .checkouts
                    .get(path)
                    .is_some_and(|c| c.usage.contains_key(&provider))
            };
            let mut path = project;
            if state.project.is_none()
                && !cached(path)
                && let Some(other) = l.app.projects.iter().find(|p| cached(&p.path))
            {
                path = &other.path;
            }
            (available.contains(&provider) || cached(path) || state.session.is_some()).then(|| {
                Scope {
                    project: path.clone(),
                    provider,
                }
            })
        })
        .collect()
}

fn task(scope: &Scope) -> Task {
    Task::Usage {
        project: scope.project.clone(),
        provider: scope.provider,
    }
}

pub(super) fn refresh(l: &mut Live) {
    for scope in scopes(l) {
        let task = task(&scope);
        if !l.app.services.busy(&task) {
            l.app.task(task);
        }
    }
}

fn notice(message: impl Into<String>, k: &Kit) -> El {
    ui::caption(message, k).w_full().py(8.).role("status")
}

pub(super) fn view(s: &Workspace, width: f32, k: &Kit) -> El {
    let l = crate::live::live(s);
    let state = &l.commands.stats;
    let mut body = col().key("usage-allowances").gap(24.);
    if let Some(index) = state.session
        && let Some(session) = l.app.sessions.get(index)
        && state.project.as_ref() == Some(&session.scope.project)
        && state
            .provider
            .is_some_and(|p| p.name() == session.scope.provider.name())
        && session.conversation.used_tokens.is_some()
    {
        body = body.child(
            row()
                .w_full()
                .center_y()
                .justify_between()
                .child(label("Current session", k))
                .child(crate::activity::context(s, k, index, true)),
        );
    }
    let scopes = scopes(l);
    if scopes.is_empty() {
        return body.child(notice("No limits configured", k));
    }
    for scope in scopes {
        let task = task(&scope);
        let provider = scope.provider;
        let services = &l.app.services;
        let value = services
            .checkouts
            .get(&scope.project)
            .and_then(|c| c.usage.get(&provider));
        let groups = value
            .map(|v| windows::groups(provider, v, state.clock))
            .unwrap_or_default();
        let name = provider.name();
        if let Some(error) = services.error(&task) {
            body = body.child(notice(format!("{name} · {error}"), k));
        } else if groups.is_empty() {
            let status = if services.busy(&task) {
                "Checking limits…"
            } else {
                "No limits configured"
            };
            body = body.child(notice(format!("{name} · {status}"), k));
        }
        for (index, group) in groups.into_iter().enumerate() {
            let key = format!("limits-{}-{index}", provider.as_str());
            body = body.child(section(group, &key, width, k));
        }
    }
    body
}

fn section(group: Group, key: &str, width: f32, k: &Kit) -> El {
    let mut header = row()
        .w_full()
        .center_y()
        .gap(8.)
        .child(
            icon(ui::provider_glyph_named(&group.name), 15.)
                .color(k.c.icon_base)
                .a11y_hidden(),
        )
        .child(
            text(&group.name)
                .font(k.ty.ui_medium)
                .color(k.c.text_base)
                .truncate()
                .min_w(0.)
                .grow(1.),
        );
    if let Some((title, url)) = group.link {
        header = header.child(
            ui::inline_action(label(title, k).group_color(k.c.text_base), k)
                .key(format!("{key}-manage"))
                .label(title)
                .on_press(move |_: &mut Workspace, tx: &mut rune::Tx| {
                    let _ = tx.open_url(&url);
                }),
        );
    }
    let mut section = col().key(key).w_full().gap(8.).child(header.mb(2.));
    for (i, window) in group.windows.iter().enumerate() {
        section = section.child(allowance(window, &format!("{key}-{i}"), width, k));
    }
    section
}

fn allowance(window: &Window, key: &str, width: f32, k: &Kit) -> El {
    let left = window.remaining;
    let alert = if window.limited || left <= 0. {
        Some(k.c.danger.fg)
    } else if left <= 0.15 {
        Some(k.c.warning.fg)
    } else {
        None
    };
    let percent = format!("{:.0}%", left * 100.);
    let info = col()
        .w(if width < 540. { 104. } else { 140. })
        .gap(2.)
        .child(
            label(&window.name, k)
                .truncate()
                .help_when_truncated(&window.name),
        )
        .child(
            row()
                .center_y()
                .gap(6.)
                .child(
                    text(&percent).color(alert.unwrap_or(k.c.text_base)).font(
                        TextStyle::new(25., 600.)
                            .tracking(-0.65)
                            .lh(30.)
                            .features("'tnum' 1"),
                    ),
                )
                .child(label("left", k).mt(6.)),
        );
    let fill = alert
        .unwrap_or_else(|| rune::color::hex(if k.dark { "#4a6278" } else { "#9ab7d3" }).unwrap());
    let h = 28.;
    let track_key = format!("{key}-track");
    let w = rune::memo::window_layout(&track_key)
        .map_or(width - 192., |rect| rect[2])
        .max(1.);
    let mut shape = Shape::new().view_box(w, h);
    let mut x = -h;
    while x < w {
        shape = shape.segment(
            [x, h],
            [x + h, 0.],
            1.,
            LineCap::Butt,
            k.alpha(k.c.text_faint, 0.14),
        );
        x += 7.;
    }
    shape = shape.rounded_rect([0., 0., w * left as f32, h], 6., fill);
    if let Some(pace) = window.pace {
        let x = w * pace;
        shape = shape.segment([x, 0.], [x, h], 1.5, LineCap::Butt, k.c.text_base);
    }
    let mut track = row()
        .key(track_key)
        .w(0.)
        .min_w(0.)
        .grow(1.)
        .h(h)
        .radius(6.)
        .clip_rounded(6.)
        .fill(k.alpha(k.c.text_faint, 0.07))
        .role("progressbar")
        .label(format!("{} · {percent} left", window.name))
        .child(
            canvas(shape)
                .pin(Some(0.), Some(0.), Some(0.), Some(0.))
                .a11y_hidden(),
        )
        .center_y()
        .justify_end()
        .pr(4.);
    if let Some(reset) = &window.reset {
        track = track.child(
            row()
                .center_y()
                .gap(4.)
                .h(20.)
                .px(7.)
                .radius(10.)
                .fill(k.alpha(k.c.surface_base, 0.94))
                .child(
                    icon(&super::super::RESET, 11.)
                        .color(k.c.icon_muted)
                        .a11y_hidden(),
                )
                .child(label(reset, k).font(k.ty.small_medium.features("'tnum' 1")))
                .label(format!("Resets in {reset}")),
        );
    }
    row()
        .key(key)
        .w_full()
        .center_y()
        .gap(12.)
        .px(18.)
        .py(15.)
        .radius(k.radius.lg)
        .border(1., k.c.border_weak)
        .fill(k.c.surface_base)
        .child(info)
        .child(track)
}
