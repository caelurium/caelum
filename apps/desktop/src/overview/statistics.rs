use crate::{
    Workspace,
    commands::{service_refresh, service_status},
    context::EditMenu,
    live::{Live, live, live_mut},
    panels::Screen,
    ui,
};
use caelum_core::application::Task;
use caelum_protocol::{OpenCodeStats, OpenCodeStatsFilter, StatsProvider, StatsTokens};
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
    let mut track = ui::segmented_track().label("Time range");
    for (name, days) in [
        ("All history", None),
        ("7 days", Some(7)),
        ("30 days", Some(30)),
    ] {
        track = track.child(
            ui::segment(name, l.commands.stats_days == days, k)
                .key(format!("stats-range-{name}"))
                .on_press(move |s: &mut Workspace| {
                    live_mut(s).commands.stats_days = days;
                    refresh_stats(s);
                }),
        );
    }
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
    let projects = row()
        .center_y()
        .gap(8.)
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
    let mut providers = ui::segmented_track()
        .label("Statistics provider")
        .flex_wrap();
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
    let filters = row().w_full().center_y().flex_wrap().gap(12.).child(track);
    // Move the provider track as a unit rather than stranding its last
    // option on a second line at compact widths.
    let filters = if l.window_width.get() >= 960. {
        filters
            .child(rune::el().w(1.).h(16.).fill(k.c.border_base))
            .child(providers)
            .child(rune::el().grow(1.))
            .child(projects)
    } else {
        col()
            .w_full()
            .gap(4.)
            .child(filters.child(rune::el().grow(1.)).child(projects))
            .child(providers)
    };
    let mut body = col()
        .w_full()
        .max_w(944.0)
        .px(12.0)
        .pt(12.0)
        .gap(20.0)
        .child(filters);
    let stats = checkout.and_then(|c| c.stats.as_ref());
    if let Some(stats) = stats {
        for section in [
            summary(stats, k),
            activity(stats, l.focus_key.as_deref(), k),
            breakdown(&stats.tokens, k),
            models(stats, k),
        ] {
            body = body.child(ui::divider(k)).child(section);
        }
    } else if l.app.services.busy(&task) {
        for (label, rows) in [("Loading summary", 2), ("Loading activity", 3)] {
            body = body
                .child(ui::divider(k))
                .child(ui::skeleton(label, rows, k).py(4.0));
        }
    } else if l.app.services.error(&task).is_none() {
        body = body.child(ui::empty(
            "No statistics yet",
            "Recorded sessions, tokens and model usage will appear here.",
            k,
        ));
    }
    service_status(body, s, k, task, stats.is_some())
}

fn summary(stats: &OpenCodeStats, k: &Kit) -> El {
    let mut totals = row().w_full().flex_wrap().gap(12.0);
    let metrics = [
        ("Sessions", stats.sessions.to_string()),
        ("Prompts", stats.prompts.to_string()),
        (
            "Observed time",
            caelum_core::application::presentation::duration(stats.duration_ms),
        ),
        ("Est. cost", cost(stats.cost, stats.unpriced, stats.prompts)),
    ];
    // Wrap into two balanced pairs rather than leaving the cost on its own.
    for pair in metrics.chunks_exact(2) {
        let mut group = row().w(0.).min_w(210.0).grow(1.0).gap(12.0);
        for (name, value) in pair {
            group = group.child(
                col()
                    .w(0.)
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(4.0)
                    .child(ui::caption(*name, k))
                    .child(
                        text(value)
                            .font(crate::theme::page_title())
                            .color(k.c.text_base)
                            .truncate()
                            .help_when_truncated(value),
                    ),
            );
        }
        totals = totals.child(group);
    }
    let mut body = col().w_full().gap(8.0).child(totals);
    if stats.recorded_only {
        body = body.child(ui::caption(
            "OpenCode server history unavailable for this scope · Showing locally recorded turns.",
            k,
        ));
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
    body
}

fn activity(stats: &OpenCodeStats, focus: Option<&str>, k: &Kit) -> El {
    let count = |n| {
        if n == 1 {
            "1 step".to_owned()
        } else {
            format!("{n} steps")
        }
    };
    let mut activity = col().w_full().gap(12.0).child(
        row()
            .w_full()
            .center_y()
            .justify_between()
            .child(heading("Activity", k))
            .child(ui::caption(
                format!(
                    "{} active {} · {} day streak",
                    stats.active_days,
                    if stats.active_days == 1 {
                        "day"
                    } else {
                        "days"
                    },
                    stats.streak
                ),
                k,
            )),
    );
    if stats.activity.is_empty() {
        activity = activity
            .child(ui::caption("No activity in this period. Try a wider date range.", k).py(20.0));
    } else {
        let days = &stats.activity[stats.activity.len().saturating_sub(60)..];
        let peak = days.iter().map(|d| d.steps).max().unwrap_or(0);
        let steps = days.iter().map(|day| day.steps).sum::<u64>();
        let mut readout = format!("{} · Peak {peak}/day", count(steps));
        let mut bars = row()
            .key("stats-activity")
            .w_full()
            .h(100.0)
            .gap(3.0)
            .focus_group()
            .role("group")
            .label("Daily steps");
        for y in [0.0, 49.0, 99.0] {
            bars = bars.child(
                rune::el()
                    .h(1.0)
                    .fill(k.c.border_weak)
                    .pin(Some(0.0), Some(y), Some(0.0), None)
                    .a11y_hidden(),
            );
        }
        for day in days {
            let key = format!("stats-day-{}", day.date);
            let description = format!("{} · {}", day.date, count(day.steps));
            let focused = focus == Some(&key);
            if focused {
                readout.clone_from(&description);
            }
            bars = bars.child(
                col()
                    .key(key)
                    .grow(1.0)
                    .min_w(0.0)
                    .h_full()
                    .justify_end()
                    .hover_group()
                    .hover_fill(k.c.hover)
                    .focus_ring(1.5, 0.0, k.c.border_focus)
                    .child(
                        rune::el()
                            .w_full()
                            .h((day.steps as f32 / peak.max(1) as f32 * 96.0).max(2.0))
                            .radius(2.0)
                            .fill(k.c.text_accent)
                            .group_opacity(
                                if day.steps == 0 {
                                    0.12
                                } else if day.steps == peak || focused {
                                    1.0
                                } else {
                                    0.54
                                },
                                1.0,
                            ),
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
                .child(
                    ui::caption(readout, k)
                        .key("stats-activity-readout")
                        .truncate()
                        .min_w(0.0)
                        .shrink(),
                )
                .children((days.len() > 1).then(|| ui::metadata(&days[days.len() - 1].date, k))),
        );
    }
    activity
}

fn breakdown(usage: &StatsTokens, k: &Kit) -> El {
    let total = token_total(usage);
    let mut tokens = col().w_full().gap(10.0).child(
        row()
            .w_full()
            .center_y()
            .justify_between()
            .child(heading("Token breakdown", k))
            .child(
                ui::metadata(format!("{} tokens", compact(total)), k)
                    .help(format!("{total:.0} tokens")),
            ),
    );
    for (name, n) in [
        ("Input", usage.input),
        ("Output", usage.output),
        ("Reasoning", usage.reasoning),
        ("Cache read", usage.cache.read),
        ("Cache write", usage.cache.write),
    ] {
        let share = (n / total.max(1.0)).clamp(0.0, 1.0);
        let percent = if share > 0.0 && share < 0.01 {
            "<1%".to_owned()
        } else {
            format!("{:.0}%", share * 100.0)
        };
        tokens = tokens.child(
            row()
                .w_full()
                .gap(12.0)
                .center_y()
                .child(text(name).font(k.ty.ui).color(k.c.text_muted).w(82.0))
                .child(
                    row()
                        .grow(1.0)
                        .min_w(0.0)
                        .h(6.0)
                        .radius(3.0)
                        .fill(ui::tonal_fill(k))
                        .child(
                            rune::el()
                                .w_frac(share as f32)
                                .h_full()
                                .radius(3.0)
                                .fill(k.alpha(k.c.text_accent, 0.65)),
                        ),
                )
                .child(row().w(36.0).justify_end().child(ui::metadata(percent, k)))
                .child(
                    row()
                        .w(68.0)
                        .justify_end()
                        .child(text(compact(n)).font(k.ty.mono).color(k.c.text_base)),
                )
                .help(format!("{name}: {n:.0} tokens")),
        );
    }
    tokens
}

fn models(stats: &OpenCodeStats, k: &Kit) -> El {
    let column = |width, value| row().w(width).justify_end().child(value);
    let number = |value: String, color| {
        text(&value)
            .font(k.ty.mono)
            .color(color)
            .min_w(0.0)
            .shrink()
            .truncate()
            .help_when_truncated(value)
    };
    let mut models = col().w_full().gap(10.0).child(
        row()
            .w_full()
            .gap(16.0)
            .child(heading("Models", k).grow(1.0))
            .child(column(68.0, ui::caption("Tokens", k)))
            .child(column(64.0, ui::caption("Steps", k)))
            .child(column(80.0, ui::caption("Cost", k))),
    );
    for model in &stats.models {
        let mut provider = model.model.provider_id.clone();
        if let Some(variant) = model.model.variant.as_deref().filter(|v| !v.is_empty()) {
            provider.push_str(" · ");
            provider.push_str(variant);
        }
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
                                .help_when_truncated(&model.model.id)
                                .truncate(),
                        )
                        .child(
                            ui::caption(&provider, k)
                                .truncate()
                                .help_when_truncated(provider),
                        ),
                )
                .child(column(
                    68.0,
                    ui::metadata(compact(token_total(&model.tokens)), k),
                ))
                .child(column(
                    64.0,
                    number(model.steps.to_string(), k.c.text_muted),
                ))
                .child(column(
                    80.0,
                    number(cost(model.cost, model.unpriced, model.steps), k.c.text_base),
                )),
        );
    }
    if stats.models.is_empty() {
        models = models.child(ui::caption("No model usage reported in this period.", k));
    }
    models
}

fn heading(name: &str, k: &Kit) -> El {
    text(name)
        .font(crate::theme::section_title())
        .color(k.c.text_base)
}

fn token_total(tokens: &StatsTokens) -> f64 {
    tokens.input + tokens.output + tokens.reasoning + tokens.cache.read + tokens.cache.write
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
