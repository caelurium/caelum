mod format;

use format::{compact, cost, model_name, token_total};

use crate::{
    Workspace,
    commands::{service_body, service_refresh, service_scroll},
    context::EditMenu,
    live::{Live, live, live_mut},
    panels::Screen,
    ui,
};
use caelum_core::application::Task;
use caelum_protocol::{OpenCodeStats, OpenCodeStatsFilter, StatsProvider, StatsTokens};
use rune::{El, col, row, text};
use rune_kit::Kit;

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum FilterMenu {
    Provider,
    Project,
}

impl FilterMenu {
    pub(crate) fn trigger(self) -> &'static str {
        match self {
            Self::Provider => "stats-provider-trigger",
            Self::Project => "stats-project-trigger",
        }
    }
}

fn close_menu(s: &mut Workspace) {
    let c = &mut live_mut(s).commands;
    c.stats_menu = None;
    c.stats_search.focused = false;
}

pub(crate) fn open(s: &mut Workspace) {
    crate::panels::open_page(live_mut(s), Screen::Stats);
    load(s);
}

pub(super) fn load(s: &mut Workspace) {
    close_menu(s);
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
    l.commands.stats_search.clear();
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
    let [_, _, width, _] = rune::memo::window_layout("command-results")
        .or_else(|| rune::memo::window_layout("main-pane"))
        .unwrap_or([0., 0., live(s).window_width.get(), 900.]);
    let inset = if width >= 780. { 24. } else { 12. };
    let body = content(s, k, layers, width - 2. * inset, true)
        .max_w(1040.)
        .px(inset)
        .py(16.);
    service_scroll(body, k)
}

pub(super) fn inline(s: &Workspace, k: &Kit, layers: &mut Vec<El>, width: f32) -> El {
    col()
        .key("overview-statistics")
        .w_full()
        .gap(6.)
        .child(ui::group_heading("Statistics", k))
        .child(content(s, k, layers, width, false))
}

fn content(s: &Workspace, k: &Kit, layers: &mut Vec<El>, width: f32, standalone: bool) -> El {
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
    let providers = [
        StatsProvider::Codex,
        StatsProvider::OpenCode,
        StatsProvider::Antigravity,
        StatsProvider::Boat,
    ];
    let names: Vec<_> = std::iter::once("All providers")
        .chain(providers.map(StatsProvider::name))
        .collect();
    let provider = crate::select::Select::new("stats-provider", &names)
        .current(Some(
            l.commands
                .stats_provider
                .map_or("All providers", StatsProvider::name),
        ))
        .label("Statistics provider")
        .open(l.commands.stats_menu == Some(FilterMenu::Provider))
        .on_toggle(|s: &mut Workspace| {
            let menu = &mut live_mut(s).commands.stats_menu;
            *menu = (*menu != Some(FilterMenu::Provider)).then_some(FilterMenu::Provider);
        })
        .on_close(close_menu)
        .on_choose(move |s: &mut Workspace, value, _| {
            live_mut(s).commands.stats_provider = providers.into_iter().find(|p| p.name() == value);
            close_menu(s);
            refresh_stats(s);
        })
        .build(k, layers);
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
    let scope = row()
        .min_w(0.)
        .shrink()
        .center_y()
        .gap(8.)
        .flex_wrap()
        .child(provider)
        .child(
            crate::select::Select::new("stats-project", &options)
                .current(current)
                .display(project_name)
                .label("Statistics project")
                .open(l.commands.stats_menu == Some(FilterMenu::Project))
                .on_toggle(|s: &mut Workspace| {
                    let c = &mut live_mut(s).commands;
                    if c.stats_menu == Some(FilterMenu::Project) {
                        c.stats_menu = None;
                        c.stats_search.focused = false;
                    } else {
                        c.stats_menu = Some(FilterMenu::Project);
                        c.stats_search.clear();
                        c.stats_search.focused = true;
                    }
                })
                .on_close(close_menu)
                .on_choose(move |s: &mut Workspace, value, _| {
                    let c = &mut live_mut(s).commands;
                    c.stats_project = projects
                        .iter()
                        .find(|p| p.0 == value)
                        .and_then(|p| p.1.clone());
                    close_menu(s);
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
        .children(standalone.then(|| service_refresh(s, k, task.clone()).key("stats-refresh")));
    let filters = row()
        .w_full()
        .center_y()
        .justify_between()
        .flex_wrap()
        .gap(8.)
        .child(track)
        .child(scope);
    let spacing = if width < 700. { 12. } else { 18. };
    let mut body = col().w_full().gap(spacing).child(filters);
    let stats = checkout.and_then(|c| c.stats.as_ref());
    if let Some(stats) = stats {
        if stats.sessions == 0
            && stats.prompts == 0
            && stats.steps == 0
            && stats.models.is_empty()
            && token_total(&stats.tokens) == 0.
            && !stats.recorded_only
            && stats.dropped == 0
        {
            body = body.child(ui::empty("No usage in this period", "", k));
            return service_body(body, s, k, task, true);
        }
        let activity = activity(stats, l.focus_key.as_deref(), k);
        let tokens = breakdown(&stats.tokens, k);
        let charts = if width >= 820. {
            row()
                .w_full()
                .gap(if width >= 900. { 24. } else { 16. })
                .child(activity.w(0.).min_w(0.).grow(1.2))
                .child(rune::el().w(1.).fill(k.c.border_weak))
                .child(tokens.w(0.).min_w(0.).grow(1.))
        } else {
            col()
                .w_full()
                .gap(spacing)
                .child(activity)
                .child(ui::divider(k))
                .child(tokens)
        };
        body = body
            .child(ui::group_surface(k).py(14.).child(summary(stats, k)))
            .child(ui::group_surface(k).py(14.).child(charts))
            .child(
                ui::group_surface(k)
                    .py(14.)
                    .child(models(stats, l, width, k)),
            );
    } else if l.app.services.busy(&task) {
        for (label, rows) in [("Loading summary", 2), ("Loading activity", 3)] {
            body = body
                .child(ui::divider(k))
                .child(ui::skeleton(label, rows, k).py(4.0));
        }
    } else if l.app.services.error(&task).is_none() {
        body = body.child(ui::empty("No statistics yet", "", k));
    }
    service_body(body, s, k, task, stats.is_some())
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
    for pair in metrics.as_chunks::<2>().0 {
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
        let mut parts = Vec::new();
        if stats.estimated_turns > 0 {
            let noun = if stats.estimated_turns == 1 {
                "turn"
            } else {
                "turns"
            };
            parts.push(format!(
                "{} {noun} with approximate text tokens",
                stats.estimated_turns
            ));
        }
        if stats.unpriced > 0 {
            let noun = if stats.unpriced == 1 { "turn" } else { "turns" };
            parts.push(format!("{} {noun} without a price", stats.unpriced));
        }
        body = body.child(ui::caption(parts.join(" · "), k));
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
            .flex_wrap()
            .gap(8.0)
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
            .gap(if days.len() > 40 { 2. } else { 4. })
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
                            .max_w(28.)
                            .self_center()
                            .h((day.steps as f32 / peak.max(1) as f32 * 96.0).max(2.0))
                            .radius(2.0)
                            .fill(if focused {
                                k.c.text_accent
                            } else {
                                k.c.text_base
                            })
                            .group_opacity(
                                if day.steps == 0 {
                                    0.12
                                } else if day.steps == peak || focused {
                                    1.0
                                } else {
                                    0.48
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

fn percent(share: f64) -> String {
    if share > 0.0 && share < 0.01 {
        "<1%".to_owned()
    } else {
        format!("{:.0}%", share * 100.0)
    }
}

fn breakdown(usage: &StatsTokens, k: &Kit) -> El {
    let total = token_total(usage);
    let input = usage.input + usage.cache.read + usage.cache.write;
    let mut summary = format!("{} tokens", compact(total));
    if input > 0. {
        summary.push_str(&format!(
            " · {} input cached",
            percent(usage.cache.read / input)
        ));
    }
    let mut tokens = col().w_full().gap(8.0).child(
        row()
            .w_full()
            .center_y()
            .justify_between()
            .flex_wrap()
            .gap(4.)
            .child(heading("Tokens", k))
            .child(ui::caption(summary, k).help(format!("{total:.0} tokens"))),
    );
    let mut categories = [
        ("Input", usage.input),
        ("Output", usage.output),
        ("Reasoning", usage.reasoning),
        ("Cache read", usage.cache.read),
        ("Cache write", usage.cache.write),
    ];
    categories.sort_by(|a, b| b.1.total_cmp(&a.1));
    for (name, n) in categories {
        let share = (n / total.max(1.0)).clamp(0.0, 1.0);
        tokens = tokens.child(
            row()
                .w_full()
                .gap(12.0)
                .center_y()
                .child(text(name).font(k.ty.ui).color(k.c.text_muted).w(82.0))
                .child(meter(share, k))
                .child(
                    row()
                        .w(36.0)
                        .justify_end()
                        .child(ui::metadata(percent(share), k)),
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
    tokens
}

fn meter(share: f64, k: &Kit) -> El {
    row()
        .grow(1.)
        .min_w(0.)
        .h(5.)
        .radius(2.5)
        .fill(ui::tonal_fill(k))
        .child(
            rune::el()
                .w_frac(share.clamp(0., 1.) as f32)
                .h_full()
                .radius(2.5)
                .fill(k.alpha(k.c.text_base, 0.65)),
        )
}

#[derive(Clone, Copy, Default, PartialEq)]
enum Metric {
    #[default]
    Tokens,
    Steps,
    Cost,
}

#[derive(Clone, Copy, Default)]
pub(crate) struct ModelSort {
    metric: Metric,
    ascending: bool,
}

impl ModelSort {
    fn header(self, metric: Metric, k: &Kit) -> El {
        let name = match metric {
            Metric::Tokens => "Tokens",
            Metric::Steps => "Steps",
            Metric::Cost => "Cost",
        };
        let active = self.metric == metric;
        let ascending = active && !self.ascending;
        let glyph = if self.ascending {
            &rune_kit::glyphs::CHEVRON_UP
        } else {
            &rune_kit::glyphs::CHEVRON_DOWN
        };
        ui::inline_action(
            row()
                .center_y()
                .gap(4.)
                .h(26.)
                .children(active.then(|| rune::icon(glyph, 12.).color(k.c.icon_base)))
                .child(
                    text(name)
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
                        .group_color(k.c.text_base),
                ),
            k,
        )
        .key(format!("stats-sort-{name}"))
        .label(format!(
            "Sort by {name}, {}",
            if ascending { "ascending" } else { "descending" }
        ))
        .on_press(move |s: &mut Workspace| {
            live_mut(s).commands.stats_sort = Self { metric, ascending };
        })
    }
}

fn models(stats: &OpenCodeStats, l: &Live, width: f32, k: &Kit) -> El {
    let sort = l.commands.stats_sort;
    let mut usage: Vec<_> = stats.models.iter().collect();
    usage.sort_by(|a, b| {
        if sort.metric == Metric::Cost {
            let unknown = |model: &caelum_protocol::StatsModelUsage| {
                model.unpriced > 0 && model.unpriced == model.steps
            };
            let order = unknown(a).cmp(&unknown(b));
            if !order.is_eq() {
                return order;
            }
        }
        let (a, b) = if sort.ascending { (a, b) } else { (b, a) };
        match sort.metric {
            Metric::Tokens => token_total(&a.tokens).total_cmp(&token_total(&b.tokens)),
            Metric::Steps => a.steps.cmp(&b.steps),
            Metric::Cost => a.cost.total_cmp(&b.cost),
        }
    });
    let wide = width >= 660.;
    let gap = if wide { 20. } else { 8. };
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
            .gap(gap)
            .center_y()
            .child(heading("Models", k).w(0.).grow(1.0))
            .children(wide.then(|| {
                row()
                    .w(0.)
                    .grow(1.)
                    .justify_end()
                    .child(ui::caption("Token share", k))
            }))
            .child(column(68.0, sort.header(Metric::Tokens, k)))
            .child(column(64.0, sort.header(Metric::Steps, k)))
            .child(column(80.0, sort.header(Metric::Cost, k))),
    );
    let total = token_total(&stats.tokens);
    for model in usage {
        let id = &model.model.id;
        let fallback = model_name(id);
        let name = l
            .app
            .choices
            .values()
            .flat_map(|c| &c.models)
            .find(|m| m.id == *id && m.name != *id && !m.name.is_empty())
            .map_or(fallback.as_str(), |m| m.name.as_str());
        let tokens = token_total(&model.tokens);
        let share = tokens / total.max(1.);
        let mut provider = match model.model.provider_id.as_str() {
            "openai" => "OpenAI",
            "anthropic" => "Anthropic",
            "google" => "Google",
            "opencode" => "OpenCode",
            other => other,
        }
        .to_owned();
        if let Some(variant) = model.model.variant.as_deref().filter(|v| !v.is_empty()) {
            provider.push_str(" · ");
            provider.push_str(variant);
        }
        models =
            models.child(ui::divider(k)).child(
                row()
                    .w_full()
                    .gap(gap)
                    .center_y()
                    .child(
                        col()
                            .w(0.)
                            .grow(1.0)
                            .min_w(0.0)
                            .gap(3.0)
                            .child(
                                text(name)
                                    .font(k.ty.ui_medium)
                                    .color(k.c.text_base)
                                    .help(id)
                                    .truncate(),
                            )
                            .child(
                                ui::caption(&provider, k)
                                    .truncate()
                                    .help_when_truncated(provider),
                            ),
                    )
                    .children(wide.then(|| {
                        row()
                            .w(0.)
                            .grow(1.)
                            .min_w(0.)
                            .center_y()
                            .gap(12.)
                            .child(meter(share, k))
                            .child(column(40., ui::metadata(percent(share), k)))
                    }))
                    .child(column(
                        68.0,
                        col()
                            .items_end()
                            .gap(3.)
                            .child(number(compact(tokens), k.c.text_base))
                            .children((!wide && total > 0.).then(|| {
                                row().justify_end().child(ui::metadata(percent(share), k))
                            }))
                            .help(format!("{tokens:.0} tokens")),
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
