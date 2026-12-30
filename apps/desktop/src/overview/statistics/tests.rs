use crate::{
    Workspace,
    live::{live, live_mut},
    panels::Screen,
    tests::{advance, click, design_runtime, element, fill, key, reveal},
};
use caelum_core::application::{Command, Provider, Task};
use caelum_protocol::{OpenCodeStats, ProjectInfo, StatsActivity};
use rune::{Key, Mods, Runtime};

fn contains(rt: &Runtime<Workspace>, key: &str, text: &str) -> bool {
    let path = element(rt, key).path;
    rt.elements()
        .iter()
        .any(|e| !e.exiting && e.path.starts_with(&path) && e.text.as_deref() == Some(text))
}

struct LimitsProbe {
    workspace: Workspace,
    polls: Vec<u64>,
}

fn limits_poll(probe: &mut LimitsProbe, _: f64, tx: &mut rune::Tx) -> bool {
    let now = tx.unix_ms() as u64;
    probe.polls.push(now);
    super::tick(live_mut(&mut probe.workspace), now, tx)
}

#[test]
fn limits_minute_wake_coalesces_repeated_polls() {
    use std::time::{Duration, UNIX_EPOCH};

    let base_ms = 1_800_000_000_000_u64;
    let mut state = Workspace::live(None);
    {
        let l = live_mut(&mut state);
        l.panels.set_overlay(Some(Screen::Stats));
        l.commands.stats.mode = super::Mode::Limits;
        l.commands.stats.clock = base_ms;
        l.commands.stats.anchor = base_ms;
    }
    let probe = LimitsProbe {
        workspace: state,
        polls: Vec::new(),
    };
    let mut rt = Runtime::new(
        probe,
        |_, _| rune::col(),
        (800., 620.),
        rune::Env::default(),
    );
    rt.set_wall_time(UNIX_EPOCH + Duration::from_millis(base_ms));
    rt.poll = Some(limits_poll);
    rt.frame(0.0);
    for _ in 0..1_200 {
        rt.frame(1.0 / 120.0);
    }
    let active_polls = rt.state.polls.len();
    for _ in 0..3 {
        let Some(wait) = rt.next_wake() else {
            break;
        };
        if rt.clock() + wait.as_secs_f64() > 130.0 {
            break;
        }
        rt.frame(wait.as_secs_f64());
    }
    let polls = &rt.state.polls[active_polls..];
    assert_eq!(polls, &[base_ms + 60_000, base_ms + 120_000][..]);
    assert_eq!(
        live(&rt.state.workspace).commands.stats.clock,
        base_ms + 120_000
    );
}

fn report(s: &mut Workspace) -> &mut OpenCodeStats {
    let l = live_mut(s);
    let owner = l.commands.stats.target.as_ref().unwrap();
    l.app
        .services
        .checkouts
        .get_mut(owner)
        .unwrap()
        .stats
        .as_mut()
        .unwrap()
}

#[test]
fn palette_and_footer_share_the_same_page_and_last_mode() {
    let mut rt = design_runtime("session-feed", (800., 620.));
    key(
        &mut rt,
        Key::Command('k'),
        Mods {
            cmd: true,
            ..Default::default()
        },
    );
    advance(&mut rt, 0.2);
    fill(&mut rt, "palette-search", "Statistics");
    key(&mut rt, Key::Enter, Mods::default());
    advance(&mut rt, 0.3);
    assert_eq!(live(&rt.state).panels.route_screen(), Some(Screen::Stats));
    assert!(element(&rt, "usage-tokens").item_selected);
    assert_eq!(
        element(&rt, "workspace-route-title").text.as_deref(),
        Some("Usage")
    );
    click(&mut rt, "usage-cost");
    click(&mut rt, "stats-close");
    advance(&mut rt, 0.3);
    click(&mut rt, "nav-usage");
    advance(&mut rt, 0.3);
    assert_eq!(live(&rt.state).panels.route_screen(), Some(Screen::Stats));
    assert!(element(&rt, "usage-cost").item_selected);
}

#[test]
fn usage_keeps_one_toolbar_and_stacks_the_plot_only_when_narrow() {
    let mut rt = design_runtime("stats", (1280., 1000.));
    for (width, height) in [(1280., 1000.), (800., 620.)] {
        rt.set_viewport((width, height), 1.);
        advance(&mut rt, 0.4);
        let toolbar = element(&rt, "usage-toolbar").rect;
        let hero = element(&rt, "usage-hero").rect;
        let chart = element(&rt, "usage-chart").rect;
        if width == 800. {
            assert!(chart[1] >= hero[1] + hero[3] + 20.);
            assert_eq!(hero[0], chart[0]);
        } else {
            assert_eq!(chart[1], hero[1]);
            assert!(chart[0] >= hero[0] + hero[2]);
            assert!((hero[2] / (hero[2] + chart[2]) - 0.36).abs() < 0.01);
        }
        let mut x = toolbar[0];
        for key in [
            "workspace-route-title",
            "stats-project-trigger",
            "stats-provider-trigger",
            "stats-range-trigger",
            "usage-cost",
            "usage-tokens",
            "usage-limits",
            "stats-refresh",
            "stats-close",
        ] {
            let e = element(&rt, key);
            assert!(
                e.rect[0] >= x - 1. && e.visible[2] >= e.rect[2] - 1.,
                "{e:?}"
            );
            assert!(
                (e.rect[1] + e.rect[3] / 2. - toolbar[1] - toolbar[3] / 2.).abs() <= 1.,
                "{e:?}"
            );
            x = e.rect[0] + e.rect[2];
        }
        assert!(x <= toolbar[0] + toolbar[2] + 1.);
        let totals = element(&rt, "usage-totals").rect;
        assert!(totals[1] >= chart[1] + chart[3]);
        assert!(totals[1] + totals[3] <= height);
        for key in [
            "usage-totals",
            "usage-type-bar",
            "usage-breakdown",
            "usage-model-0",
        ] {
            let [x, _, w, _] = element(&rt, key).rect;
            assert!(x >= 0. && x + w <= width, "{key}");
        }
    }
}

#[test]
fn codex_usage_command_opens_limits_for_the_current_session() {
    let mut rt = design_runtime("composer-empty", (800., 620.));
    rt.update(|s, _| {
        let app = &mut live_mut(s).app;
        app.sessions[0].scope.provider = Provider::Codex;
        app.commands();
    });
    fill(&mut rt, "live-draft-0", "/usage");
    key(&mut rt, Key::Enter, Mods::default());
    advance(&mut rt, 0.3);
    assert!(element(&rt, "usage-limits").item_selected);
    let app = &mut live_mut(&mut rt.state).app;
    let project = app.sessions[0].scope.project.clone();
    assert!(app.commands().iter().any(|(_, c)| matches!(
        c, Command::Task(Task::Usage { provider: Provider::Codex, project: target }) if target == &project
    )));
}

#[test]
fn limits_keep_the_exact_checkout_while_history_follows_the_project_group() {
    let mut rt = design_runtime("stats", (800., 620.));
    let linked = "/worktrees/rune/keyboard";
    rt.update(|s, _| {
        let app = &mut live_mut(s).app;
        app.sessions[0].scope.project = linked.into();
        app.sessions[0].scope.provider = Provider::Codex;
        app.commands();
        super::open_session(s, 0);
    });
    advance(&mut rt, 0.25);
    assert!(contains(&rt, "stats-project-trigger", "rune"));
    assert!(live_mut(&mut rt.state).app.commands().iter().any(|(_, c)| matches!(c,
        Command::Task(Task::Usage { project, provider: Provider::Codex }) if project == linked
    )));
    click(&mut rt, "usage-cost");
    assert!(live_mut(&mut rt.state).app.commands().iter().any(|(_, c)| matches!(c,
        Command::Task(Task::Stats { filter, .. }) if filter.project.as_deref() == Some("/projects/rune")
            && filter.checkouts == [linked] && filter.provider == Some(caelum_protocol::StatsProvider::Codex)
    )));
}

#[test]
fn usage_modes_share_history_and_limits_load_each_provider() {
    let mut rt = design_runtime("stats", (1280., 1000.));
    assert!(contains(&rt, "usage-hero", "9.13B"));
    assert!(contains(&rt, "usage-chart", "Daily processed tokens"));
    assert!(contains(&rt, "usage-history", "Tokens by type"));
    click(&mut rt, "usage-cost");
    assert!(contains(&rt, "usage-hero", "$2,902.90"));
    assert!(contains(&rt, "usage-chart", "Daily cost"));
    assert!(contains(&rt, "usage-history", "Cost by type"));
    assert!(!contains(&rt, "usage-history", "Unattributed"));
    assert!(
        !live_mut(&mut rt.state)
            .app
            .commands()
            .iter()
            .any(|(_, c)| matches!(c, Command::Task(Task::Stats { .. })))
    );
    click(&mut rt, "usage-limits");
    advance(&mut rt, 0.3);
    assert!(rt.find("stats-range-trigger").is_none());
    assert!(rt.find("usage-total").is_none());
    let commands = live_mut(&mut rt.state).app.commands();
    for p in Provider::ALL {
        assert!(commands.iter().any(|(_, c)| matches!(c,
            Command::Task(Task::Usage { project, provider }) if *provider == p && project == "/projects/caelum"
        )));
    }
    for (group, labels) in [
        (
            "limits-opencode-0",
            &["Go session", "Go weekly", "Go monthly", "76%", "4h 18m"][..],
        ),
        (
            "limits-antigravity-0",
            &["Gemini", "5h", "47%", "Weekly", "86%"],
        ),
        ("limits-antigravity-1", &["Claude", "12%", "1h 52m"]),
        ("limits-codex-0", &["Codex", "65%", "74%"]),
    ] {
        for label in labels {
            assert!(contains(&rt, group, label), "{group}: {label}");
        }
        let row = element(&rt, &format!("{group}-0")).rect;
        let track = element(&rt, &format!("{group}-0-track")).rect;
        assert!((26. ..=28.).contains(&track[3]));
        assert!(row[0] < track[0] && track[0] + track[2] <= row[0] + row[2]);
    }
    click(&mut rt, "stats-provider-trigger");
    click(&mut rt, "option1");
    advance(&mut rt, 0.25);
    assert!(rt.find("limits-codex-0").is_some());
    assert!(rt.find("limits-opencode-0").is_none());
    click(&mut rt, "usage-tokens");
    assert!(contains(&rt, "stats-range-trigger", "30 days"));
    assert!(live_mut(&mut rt.state).app.commands().iter().any(|(_, c)| matches!(c,
        Command::Task(Task::Stats { filter, .. }) if filter.provider == Some(caelum_protocol::StatsProvider::Codex)
    )));
}

#[test]
fn project_search_and_range_apply_together_and_escape_dismisses_the_picker() {
    let mut rt = design_runtime("stats", (800., 620.));
    click(&mut rt, "stats-project-trigger");
    fill(&mut rt, "stats-project-search", "rUnE");
    assert!(contains(&rt, "option1", "rune"));
    assert!(rt.find("option2").is_none());
    click(&mut rt, "option1");
    click(&mut rt, "stats-range-trigger");
    click(&mut rt, "option0");
    let now = live(&rt.state).feed.displayed_at();
    assert!(live_mut(&mut rt.state).app.commands().iter().any(|(_, c)| matches!(c,
        Command::Task(Task::Stats { filter, .. })
        if filter.project.as_deref() == Some("/projects/rune") && filter.from == Some(now - 86_400_000)
            && filter.checkouts == ["/worktrees/rune/keyboard"]
    )));
    click(&mut rt, "stats-provider-trigger");
    key(&mut rt, Key::Escape, Mods::default());
    advance(&mut rt, 0.3);
    assert!(element(&rt, "stats-provider-trigger").focused);
    assert!(rt.find("stats-provider-content").is_none());
    assert!(rt.find("workspace-route").is_some());
}

#[test]
fn picker_uses_sidebar_groups_badges_and_keyboard_search_instead_of_raw_history() {
    let mut rt = design_runtime("stats", (800., 620.));
    rt.update(|s, _| {
        let app = &mut live_mut(s).app;
        for path in [
            "/",
            "/Users/oscar",
            "/Users/oscar/.caelum/scratch/general-123-1",
        ] {
            app.services.checkouts.entry(path.into()).or_default().stats =
                Some(OpenCodeStats::default());
        }
        app.projects.push(app.projects[0].clone());
    });
    click(&mut rt, "stats-project-trigger");
    advance(&mut rt, 0.25);
    assert!(element(&rt, "stats-project-search").focused);
    for (i, name) in [
        "All projects",
        "caelum",
        "website",
        "rune",
        "developer-tools",
    ]
    .iter()
    .enumerate()
    {
        let option = element(&rt, &format!("option{i}"));
        assert_eq!(option.label.as_deref(), Some(*name));
        assert!(option.visible[2] >= option.rect[2] - 1.);
        assert_eq!(option.visible[3], 32.);
        let children: Vec<_> = rt
            .elements()
            .into_iter()
            .filter(|e| e.path.starts_with(&option.path))
            .collect();
        if i > 0 {
            assert!(
                children
                    .iter()
                    .any(|e| e.key.as_deref() == Some("project-badge"))
            );
        }
        if *name == "rune" {
            assert!(children.iter().any(|e| e.label.as_deref() == Some("RU")));
        }
        assert!(
            !children
                .iter()
                .any(|e| e.text.as_deref().is_some_and(|t| t.contains('/')))
        );
    }
    assert!(rt.find("option5").is_none());
    fill(&mut rt, "stats-project-search", "rUnE keyBoard");
    assert!(contains(&rt, "option1", "rune"));
    assert!(rt.find("option2").is_none());
    key(&mut rt, Key::Enter, Mods::default());
    advance(&mut rt, 0.2);
    assert!(contains(&rt, "stats-project-trigger", "rune"));
    assert!(live_mut(&mut rt.state).app.commands().iter().any(|(_, c)| matches!(c,
        Command::Task(Task::Stats { filter, .. })
        if filter.project.as_deref() == Some("/projects/rune") && filter.checkouts == ["/worktrees/rune/keyboard"]
    )));
    click(&mut rt, "stats-project-trigger");
    key(&mut rt, Key::Down, Mods::default());
    key(&mut rt, Key::Enter, Mods::default());
    advance(&mut rt, 0.2);
    assert!(contains(&rt, "stats-project-trigger", "caelum"));
    click(&mut rt, "stats-project-trigger");
    key(&mut rt, Key::Escape, Mods::default());
    advance(&mut rt, 0.2);
    assert!(rt.find("stats-project-content").is_none());
    assert!(element(&rt, "stats-project-trigger").focused);
}

#[test]
fn project_choice_is_by_path_even_with_identical_names() {
    let mut rt = design_runtime("stats", (1280., 1000.));
    rt.update(|s, _| {
        live_mut(s).app.projects.push(ProjectInfo {
            path: "/other/rune".into(),
            name: "rune".into(),
        });
    });
    click(&mut rt, "stats-project-trigger");
    fill(&mut rt, "stats-project-search", "rune");
    assert!(contains(&rt, "option1", "/projects/rune"));
    assert!(contains(&rt, "option2", "/other/rune"));
    click(&mut rt, "option2");
    assert!(
        live_mut(&mut rt.state)
            .app
            .commands()
            .iter()
            .any(|(_, c)| matches!(c,
                Command::Task(Task::Stats { filter, .. })
                if filter.project.as_deref() == Some("/other/rune") && filter.checkouts.is_empty()
            ))
    );
    click(&mut rt, "stats-project-trigger");
    click(&mut rt, "option0");
    assert!(contains(&rt, "stats-project-trigger", "All projects"));
    assert!(live_mut(&mut rt.state).app.commands().iter().any(|(_, c)| matches!(c,
        Command::Task(Task::Stats { filter, .. }) if filter.project.is_none() && filter.checkouts.is_empty()
    )));
}

#[test]
fn cost_distinguishes_unpriced_from_free_and_keeps_partial_daily_series() {
    let mut rt = design_runtime("stats", (1280., 1000.));
    rt.update(|s, _| {
        let stats = report(s);
        stats.unpriced = 1;
        stats.cost -= 0.20;
        stats.providers[1].cost = 0.;
        stats.providers[1].unpriced = true;
        let model = stats.models.last_mut().unwrap();
        model.model.id = "unknown".into();
        model.cost = 0.;
        model.unpriced = 1;
        let day = stats.activity.last_mut().unwrap();
        day.cost = 1.25;
        day.estimated_cost = true;
    });
    advance(&mut rt, 0.2);
    assert!(!contains(&rt, "usage-hero", "<0.1% of tokens · $0.00"));
    click(&mut rt, "usage-cost");
    assert!(contains(&rt, "usage-total", "$2,902.70+"));
    assert!(contains(&rt, "usage-hero", "Unpriced · 92.2K tokens"));
    assert!(contains(&rt, "usage-hero", "—"));
    assert!(contains(&rt, "usage-model-4", "—"));
    assert!(!contains(&rt, "usage-model-4", "0%"));
    assert!(contains(&rt, "usage-chart", "Daily cost"));
    click(&mut rt, "stats-sort-Cost");
    click(&mut rt, "stats-sort-Cost");
    assert!(contains(&rt, "usage-model-4", "unknown"));
    click(&mut rt, "breakdown-day");
    assert!(contains(&rt, "usage-day-2026-12-24", "≈$1.25"));
    rt.update(|s, _| {
        let stats = report(s);
        stats.unpriced = 0;
        stats.providers[1].unpriced = false;
        stats.models.last_mut().unwrap().unpriced = 0;
    });
    click(&mut rt, "breakdown-model");
    assert!(contains(&rt, "usage-hero", "$0.00"));
    assert!(contains(&rt, "usage-model-4", "$0.00"));
}

#[test]
fn catalogue_priced_models_populate_all_cost_buckets_and_preserve_unknown_remainder() {
    let mut rt = design_runtime("stats", (1280., 1000.));
    rt.update(|s, _| {
        let stats = report(s);
        stats.models.truncate(1);
        stats.cost = 11.5;
        let model = &mut stats.models[0];
        model.model.id = "private".into();
        model.cost = stats.cost;
        model.rates = Some([1., 0.5, 2., 4., 4.]);
        model.tokens = serde_json::from_value(serde_json::json!({
            "input": 1, "output": 1, "reasoning": 1, "cache": {"read": 1, "write": 1}
        }))
        .unwrap();
    });
    click(&mut rt, "usage-cost");
    for value in [
        "Input",
        "Cache read",
        "Cache write",
        "Reasoning",
        "Output",
        "$1.00",
        "$0.50",
        "$2.00",
        "$4.00",
    ] {
        assert!(contains(&rt, "usage-history", value), "{value}");
    }
    assert!(!contains(&rt, "usage-history", "Unattributed"));
    rt.update(|s, _| report(s).models[0].rates = None);
    advance(&mut rt, 0.2);
    assert!(contains(&rt, "usage-history", "Unattributed"));
}

#[test]
fn wholly_unpriced_usage_never_renders_as_free_or_as_a_zero_cost_chart() {
    let mut rt = design_runtime("stats", (1280., 1000.));
    rt.update(|s, _| {
        let stats = report(s);
        stats.cost = 0.;
        stats.unpriced = stats.prompts;
        for provider in &mut stats.providers {
            provider.cost = 0.;
            provider.unpriced = true;
        }
        for model in &mut stats.models {
            model.model.id = "unknown".into();
            model.cost = 0.;
            model.unpriced = model.steps;
        }
        for day in &mut stats.activity {
            day.cost = 0.;
            day.unpriced = true;
        }
    });
    click(&mut rt, "usage-cost");
    assert!(contains(&rt, "usage-total", "—"));
    assert!(contains(&rt, "usage-chart", "Daily steps"));
    assert!(!contains(&rt, "usage-history", "$0.00"));
    click(&mut rt, "breakdown-day");
    assert!(contains(&rt, "usage-day-2026-12-24", "—"));
    rt.update(|s, _| {
        let day = report(s).activity.last_mut().unwrap();
        day.unpriced = false;
        day.cost = 0.000885;
    });
    advance(&mut rt, 0.2);
    assert!(contains(&rt, "usage-chart", "Daily cost"));
    assert!(contains(&rt, "usage-day-2026-12-24", "<$0.01"));
    assert!(contains(&rt, "usage-day-2026-12-23", "—"));
}

#[test]
fn model_and_daily_breakdowns_sort_without_changing_the_filter() {
    let mut rt = design_runtime("stats", (800., 620.));
    reveal(&mut rt, "usage-model-1");
    click(&mut rt, "stats-sort-Cost");
    assert!(contains(&rt, "usage-model-0", "$1,551.98"));
    click(&mut rt, "stats-sort-Cost");
    assert!(contains(&rt, "usage-model-0", "$0.20"));
    click(&mut rt, "breakdown-day");
    assert!(element(&rt, "breakdown-day").item_selected);
    let first = "usage-day-2026-12-24";
    let peak = "usage-day-2026-12-17";
    assert!(element(&rt, first).rect[1] < element(&rt, peak).rect[1]);
    click(&mut rt, "stats-sort-Steps");
    advance(&mut rt, 0.3);
    assert!(element(&rt, first).rect[1] > element(&rt, peak).rect[1]);
    click(&mut rt, "breakdown-model");
    assert!(contains(&rt, "usage-model-0", "5.2B"));
    assert!(
        live_mut(&mut rt.state)
            .app
            .commands()
            .iter()
            .all(|(_, c)| !matches!(c, Command::Task(Task::Stats { .. })))
    );
}

#[test]
fn chart_supports_pointer_and_keyboard_and_falls_back_to_steps_for_old_history() {
    let mut rt = design_runtime("stats", (800., 620.));
    let readout = |rt: &Runtime<Workspace>| {
        element(rt, "stats-activity-readout")
            .text
            .unwrap_or_default()
    };
    let rect = element(&rt, "stats-activity").rect;
    rt.pointer_move(rect[0] + rect[2] - 1., rect[1] + 12.);
    advance(&mut rt, 0.2);
    assert!(readout(&rt).starts_with("2026-12-24 · "));
    assert!(readout(&rt).ends_with('M'));
    assert_eq!(element(&rt, "stats-activity").rect, rect);
    rt.pointer_move(0., 0.);
    advance(&mut rt, 0.2);
    assert_eq!(readout(&rt), "");
    rt.update(|s, tx| {
        let stats = report(s);
        stats.activity = [("2026-09-01", 1), ("2026-09-03", 30)]
            .map(|(date, steps)| StatsActivity {
                date: date.into(),
                steps,
                ..Default::default()
            })
            .into();
        tx.focus("stats-refresh", true);
    });
    advance(&mut rt, 0.2);
    assert!(contains(&rt, "usage-chart", "Daily steps"));
    for next in ["stats-close", "workspace-trigger"] {
        key(&mut rt, Key::Tab, Mods::default());
        advance(&mut rt, 0.2);
        assert_eq!(rt.presented_focus_key(), Some(next));
    }
    // The docked sidebar participates in tab order before the chart.
    for _ in 0..20 {
        key(&mut rt, Key::Tab, Mods::default());
        if rt.presented_focus_key() == Some("stats-activity") {
            break;
        }
    }
    advance(&mut rt, 0.2);
    assert_eq!(rt.presented_focus_key(), Some("stats-activity"));
    assert_eq!(readout(&rt), "2026-09-01 · 1 step");
    key(&mut rt, Key::End, Mods::default());
    advance(&mut rt, 0.2);
    assert_eq!(readout(&rt), "2026-09-03 · 30 steps");
    key(&mut rt, Key::Left, Mods::default());
    advance(&mut rt, 0.2);
    assert_eq!(readout(&rt), "2026-09-02 · 0 steps");
}
