use crate::{
    Workspace,
    live::{live, live_mut},
    panels::Screen,
    tests::{advance, click, design_runtime, element, fill, key, reveal},
};
use caelum_core::application::{Command, Provider, Task};
use caelum_protocol::StatsActivity;
use rune::{Key, Mods, Runtime};

fn contains(rt: &Runtime<Workspace>, key: &str, text: &str) -> bool {
    let path = element(rt, key).path;
    rt.elements()
        .iter()
        .any(|e| !e.exiting && e.path.starts_with(&path) && e.text.as_deref() == Some(text))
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
fn usage_modes_share_history_and_limits_load_each_provider() {
    let mut rt = design_runtime("stats", (1280., 1000.));
    assert!(contains(&rt, "usage-hero", "9.13B"));
    assert!(contains(&rt, "usage-chart", "Daily processed tokens"));
    assert!(contains(&rt, "usage-history", "Tokens by type"));
    click(&mut rt, "usage-cost");
    assert!(contains(&rt, "usage-hero", "$2,902.90"));
    assert!(contains(&rt, "usage-chart", "Daily cost"));
    assert!(contains(&rt, "usage-history", "Cost by type"));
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
    assert!(contains(&rt, "option1", "Rune · /projects/rune"));
    assert!(rt.find("option2").is_none());
    click(&mut rt, "option1");
    click(&mut rt, "stats-range-trigger");
    click(&mut rt, "option0");
    let now = live(&rt.state).feed.displayed_at();
    assert!(live_mut(&mut rt.state).app.commands().iter().any(|(_, c)| matches!(c,
        Command::Task(Task::Stats { filter, .. })
        if filter.project.as_deref() == Some("/projects/rune") && filter.from == Some(now - 86_400_000)
    )));
    click(&mut rt, "stats-provider-trigger");
    key(&mut rt, Key::Escape, Mods::default());
    advance(&mut rt, 0.3);
    assert!(element(&rt, "stats-provider-trigger").focused);
    assert!(rt.find("stats-provider-content").is_none());
    assert!(rt.find("workspace-route").is_some());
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
        let l = live_mut(s);
        let owner = l.commands.stats.target.as_ref().unwrap();
        let stats = l
            .app
            .services
            .checkouts
            .get_mut(owner)
            .unwrap()
            .stats
            .as_mut()
            .unwrap();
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
