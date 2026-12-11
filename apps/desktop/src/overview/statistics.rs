use crate::{
    Workspace,
    commands::{service_refresh, service_status},
    context::EditMenu,
    live::{Live, live, live_mut},
    panels::Screen,
    ui,
};
use caelum_core::application::Task;
use caelum_protocol::{OpenCodeStatsFilter, StatsProvider};
use rune::{El, col, row, text};
use rune_kit::Kit;

pub(crate) fn open(s: &mut Workspace) {
    let l = live_mut(s);
    let local = l
        .app
        .active_project
        .as_ref()
        .filter(|p| caelum_core::remote::native::checkout_id(p).is_none())
        .or_else(|| {
            l.app
                .projects
                .iter()
                .find(|p| caelum_core::remote::native::checkout_id(&p.path).is_none())
                .map(|p| &p.path)
        });
    l.commands.stats_target = local
        .cloned()
        .or_else(|| {
            l.app
                .selected
                .map(|i| l.app.sessions[i].scope.project.clone())
        })
        .or_else(|| {
            l.app
                .remote
                .saved
                .selected
                .as_deref()
                .map(caelum_core::remote::native::project_key)
        });
    l.commands.stats_anchor = caelum_core::application::presentation::now();
    l.commands.stats_projects_open = false;
    l.commands.stats_search.clear();
    crate::panels::open_page(l, Screen::Stats);
    refresh_stats(s);
}
fn stats_task(l: &Live, project: &str) -> Task {
    Task::Stats {
        project: project.to_owned(),
        filter: OpenCodeStatsFilter {
            from: l
                .commands
                .stats_days
                .map(|days| l.commands.stats_anchor.saturating_sub(days * 86_400_000)),
            project: l.commands.stats_project.clone(),
            provider: l.commands.stats_provider,
            ..Default::default()
        },
    }
}
fn refresh_stats(s: &mut Workspace) {
    let l = live_mut(s);
    if let Some(project) = &l.commands.stats_target {
        l.app.task(stats_task(l, project));
    }
}
pub(crate) fn view(s: &Workspace, k: &Kit, layers: &mut Vec<El>) -> El {
    let l = live(s);
    let Some(owner) = l.commands.stats_target.as_deref() else {
        return ui::caption("No recorded projects", k);
    };
    let checkout = l.app.services.checkouts.get(owner);
    let task = stats_task(l, owner);
    let mut track = ui::segmented_track();
    for (name, days) in [
        ("All history", None),
        ("7 days", Some(7)),
        ("30 days", Some(30)),
    ] {
        track = track.child(
            ui::segment(name, l.commands.stats_days == days, k).on_press(
                move |s: &mut Workspace| {
                    live_mut(s).commands.stats_days = days;
                    refresh_stats(s);
                },
            ),
        );
    }
    let ranges = row().w_full().flex_wrap().gap(8.0).center_y().child(track);
    let project_name = checkout
        .and_then(|c| {
            c.stats_projects
                .iter()
                .find(|p| Some(&p.id) == l.commands.stats_project.as_ref())
        })
        .and_then(|p| p.name.as_deref())
        .or(l.commands.stats_project.as_deref())
        .unwrap_or("All projects");
    let query = l.commands.stats_search.text.to_lowercase();
    let mut projects = vec![("All projects".to_owned(), None)];
    if let Some(c) = checkout {
        projects.extend(
            c.stats_projects
                .iter()
                .filter(|p| {
                    format!("{} {}", p.name.as_deref().unwrap_or_default(), p.canonical)
                        .to_lowercase()
                        .contains(&query)
                })
                .map(|p| {
                    (
                        format!(
                            "{} · {}",
                            p.name.as_deref().unwrap_or("Project"),
                            p.canonical
                        ),
                        Some(p.id.clone()),
                    )
                }),
        );
    }
    let options: Vec<_> = projects.iter().map(|p| p.0.clone()).collect();
    let current = projects
        .iter()
        .find(|p| p.1 == l.commands.stats_project)
        .map(|p| p.0.as_str());
    let ranges = ranges
        .child(rune::el().grow(1.0))
        .child(
            crate::select::Select::new("stats-project", &options)
                .current(current)
                .display(project_name)
                .label("Statistics project")
                .appearance(rune_kit::SelectAppearance::Field)
                .width(180.0)
                .open(l.commands.stats_projects_open)
                .on_toggle(|s: &mut Workspace| {
                    let c = &mut live_mut(s).commands;
                    c.stats_projects_open = !c.stats_projects_open;
                    c.stats_search.clear();
                    c.stats_search.focused = c.stats_projects_open;
                })
                .on_close(|s: &mut Workspace| {
                    live_mut(s).commands.stats_projects_open = false;
                    live_mut(s).commands.stats_search.focused = false;
                })
                .on_choose(move |s: &mut Workspace, value, _| {
                    let c = &mut live_mut(s).commands;
                    c.stats_project = projects
                        .iter()
                        .find(|p| p.0 == value)
                        .and_then(|p| p.1.clone());
                    c.stats_projects_open = false;
                    c.stats_search.focused = false;
                    refresh_stats(s);
                })
                .search(
                    ui::field(
                        &l.commands.stats_search,
                        "Find statistics project",
                        "Search projects…",
                        k,
                    )
                    .edit_menu("stats-project-search", |s| {
                        Some(&mut live_mut(s).commands.stats_search)
                    }),
                )
                .build(k, layers),
        )
        .child(service_refresh(s, k, task.clone()));
    let mut providers = ui::segmented_track();
    for choice in [
        None,
        Some(StatsProvider::Codex),
        Some(StatsProvider::OpenCode),
        Some(StatsProvider::Antigravity),
        Some(StatsProvider::Boat),
    ] {
        let name = choice.map_or("All", StatsProvider::name);
        providers = providers.child(
            ui::segment(name, l.commands.stats_provider == choice, k)
                .key(format!("stats-provider-{name}"))
                .on_press(move |s: &mut Workspace| {
                    live_mut(s).commands.stats_provider = choice;
                    refresh_stats(s);
                }),
        );
    }
    let mut body = col()
        .w_full()
        .max_w(820.0)
        .gap(12.0)
        .child(ranges)
        .child(row().child(providers).label("Statistics provider"));
    if let Some(stats) = checkout.and_then(|c| c.stats.as_ref()) {
        let mut totals = row().w_full().flex_wrap().gap(8.0);
        for (name, value) in [
            ("Sessions", stats.sessions.to_string()),
            ("Prompts", stats.prompts.to_string()),
            (
                "Observed time",
                caelum_core::application::presentation::duration(stats.duration_ms),
            ),
            ("Est. cost", cost(stats.cost, stats.unpriced, stats.prompts)),
        ] {
            totals = totals.child(
                col()
                    .grow(1.0)
                    .min_w(106.0)
                    .gap(4.0)
                    .py(8.0)
                    .child(ui::caption(name, k))
                    .child(
                        text(value)
                            .font(rune::TextStyle::new(26.0, 550.0))
                            .color(k.c.text_base),
                    ),
            );
        }
        body = body.child(totals);
        if stats.recorded_only {
            body=body.child(ui::caption("OpenCode server history unavailable for this scope · Showing locally recorded turns.",k));
        }
        if stats.estimated_turns > 0 || stats.unpriced > 0 {
            body = body.child(ui::caption(
                format!(
                    "{} turns with approximate text tokens · {} turns without a price",
                    stats.estimated_turns, stats.unpriced
                ),
                k,
            ));
        }
        if stats.dropped > 0 {
            body = body.child(ui::caption(
                format!("Local storage missed {} usage samples.", stats.dropped),
                k,
            ));
        }
        let mut activity = col().w_full().gap(12.0).child(
            row()
                .w_full()
                .center_y()
                .justify_between()
                .child(text("Activity").font(k.ty.ui_medium).color(k.c.text_base))
                .child(ui::caption(
                    format!(
                        "{} active days · {} day streak",
                        stats.active_days, stats.streak
                    ),
                    k,
                )),
        );
        if stats.activity.is_empty() {
            activity = activity.child(
                ui::caption("No activity in this period. Try a wider date range.", k).py(20.0),
            );
        } else {
            let days = &stats.activity[stats.activity.len().saturating_sub(60)..];
            let peak = days.iter().map(|d| d.steps).max().unwrap_or(1).max(1) as f32;
            let mut bars = row().w_full().h(92.0).gap(3.0);
            for day in days {
                let description = format!("{} · {} steps", day.date, day.steps);
                bars = bars.child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .h_full()
                        .justify_end()
                        .child(
                            rune::el()
                                .w_full()
                                .h((day.steps as f32 / peak * 88.0).max(3.0))
                                .radius(3.0)
                                .fill(k.alpha(
                                    k.c.text_accent,
                                    if day.steps == 0 { 0.12 } else { 0.65 },
                                )),
                        )
                        .role("img")
                        .label(&description)
                        .help(description)
                        .focusable(true),
                );
            }
            activity = activity.child(bars).child(
                row()
                    .w_full()
                    .justify_between()
                    .child(ui::metadata(&days[0].date, k))
                    .child(ui::caption(format!("{} steps", stats.steps), k))
                    .child(ui::metadata(&days[days.len() - 1].date, k)),
            );
        }
        body = body.child(ui::divider(k)).child(activity);
        let mut tokens = col().w_full().gap(10.0).child(
            text("Token breakdown")
                .font(k.ty.ui_medium)
                .color(k.c.text_base),
        );
        let total = (stats.tokens.input
            + stats.tokens.output
            + stats.tokens.reasoning
            + stats.tokens.cache.read
            + stats.tokens.cache.write)
            .max(1.0);
        for (name, n) in [
            ("Input", stats.tokens.input),
            ("Output", stats.tokens.output),
            ("Reasoning", stats.tokens.reasoning),
            ("Cache read", stats.tokens.cache.read),
            ("Cache write", stats.tokens.cache.write),
        ] {
            tokens = tokens.child(
                row()
                    .w_full()
                    .gap(12.0)
                    .center_y()
                    .child(ui::caption(name, k).w(82.0))
                    .child(
                        row().grow(1.0).h(5.0).radius(3.0).fill(k.c.layer_03).child(
                            rune::el()
                                .w_frac((n / total).clamp(0.0, 1.0) as f32)
                                .h_full()
                                .radius(3.0)
                                .fill(k.alpha(k.c.text_accent, 0.65)),
                        ),
                    )
                    .child(
                        row()
                            .w(68.0)
                            .justify_end()
                            .child(text(compact(n)).font(k.ty.mono).color(k.c.text_base)),
                    )
                    .help(format!("{name}: {n:.0} tokens")),
            );
        }
        body = body.child(ui::divider(k)).child(tokens);
        let mut models = col().w_full().gap(10.0).child(
            row()
                .w_full()
                .gap(16.0)
                .child(
                    text("Models")
                        .font(k.ty.ui_medium)
                        .color(k.c.text_base)
                        .grow(1.0),
                )
                .child(row().w(54.0).justify_end().child(ui::caption("Steps", k)))
                .child(row().w(60.0).justify_end().child(ui::caption("Cost", k))),
        );
        for model in &stats.models {
            models = models.child(ui::divider(k)).child(
                row()
                    .w_full()
                    .gap(16.0)
                    .center_y()
                    .child(
                        col()
                            .grow(1.0)
                            .min_w(0.0)
                            .gap(3.0)
                            .child(
                                text(&model.model.id)
                                    .font(k.ty.ui_medium)
                                    .color(k.c.text_base)
                                    .truncate(),
                            )
                            .child(ui::caption(&model.model.provider_id, k)),
                    )
                    .child(
                        row().w(54.0).justify_end().child(
                            text(model.steps.to_string())
                                .font(k.ty.mono)
                                .color(k.c.text_muted),
                        ),
                    )
                    .child(
                        row().w(60.0).justify_end().child(
                            text(cost(model.cost, model.unpriced, model.steps))
                                .font(k.ty.mono)
                                .color(k.c.text_base),
                        ),
                    ),
            );
        }
        if stats.models.is_empty() {
            models = models.child(ui::caption("No model usage reported in this period.", k));
        }
        body = body.child(ui::divider(k)).child(models);
    }
    let cached = checkout.is_some_and(|c| c.stats.is_some());
    if !cached && l.app.services.busy(&task) {
        body = body
            .child(ui::divider(k))
            .child(
                col()
                    .w_full()
                    .py(4.0)
                    .child(ui::skeleton("Loading summary", 2, k)),
            )
            .child(ui::divider(k))
            .child(
                col()
                    .w_full()
                    .py(4.0)
                    .child(ui::skeleton("Loading activity", 3, k)),
            );
    } else if !cached && l.app.services.error(&task).is_none() {
        body = body.child(ui::empty(
            "No statistics yet",
            "Recorded sessions, tokens and model usage will appear here.",
            k,
        ));
    }
    service_status(body, s, k, task, cached)
}
fn cost(usd: f64, unknown: u64, count: u64) -> String {
    if unknown > 0 && unknown == count {
        "—".into()
    } else if unknown > 0 {
        format!("${usd:.2}+")
    } else {
        format!("${usd:.2}")
    }
}
fn compact(n: f64) -> String {
    if n >= 1e9 {
        format!("{:.1}B", n / 1e9)
    } else if n >= 1e6 {
        format!("{:.1}M", n / 1e6)
    } else if n >= 1e3 {
        format!("{:.1}K", n / 1e3)
    } else {
        format!("{n:.0}")
    }
}
