use crate::{
    Workspace,
    live::{Live, live_mut},
};
use caelum_core::application::{Event, Provider};
use caelum_protocol::{
    OpenCodeStats, ProjectInfo, StatsActivity, StatsCacheTokens, StatsModelRef, StatsModelUsage,
    StatsProvider, StatsProviderUsage, StatsRange, StatsTokens,
};
use chrono::{DateTime, NaiveDate};
use serde_json::json;

pub(super) fn scene(s: &mut Workspace, project: &str, name: &str) {
    let l = live_mut(s);
    if name == "vercel-stats" {
        l.app.preferences.theme_family = "vercel".into();
        l.app.preferences.accent_color = "theme".into();
    }
    for (path, name) in [
        ("/projects/website", "website"),
        ("/projects/rune", "rune"),
        ("/projects/tools", "developer-tools"),
        ("/worktrees/rune/keyboard", "keyboard"),
    ] {
        l.app.projects.push(ProjectInfo {
            path: path.into(),
            name: name.into(),
        });
    }
    l.app
        .project_roots
        .insert("/worktrees/rune/keyboard".into(), "/projects/rune".into());
    let now = "2026-12-24T23:59:59Z"
        .parse::<DateTime<chrono::Utc>>()
        .unwrap();
    l.feed.set_display_clock(now.timestamp_millis() as u64);
    l.commands.stats.days = Some(30);
    if name.starts_with("usage") {
        l.app.sessions[0].scope.provider = Provider::OpenCode;
        crate::commands::open_session_usage(s, 0);
    } else {
        crate::commands::open_stats(s);
    }
    let l = live_mut(s);
    match name {
        "stats-loading" | "usage-loading" => {}
        "stats-error" => {
            for (id, _) in l.app.commands() {
                l.app.apply(Event::Completed(
                    id,
                    Err("Statistics service is unavailable.".into()),
                ));
            }
        }
        _ => {
            super::finish_fixture_reads(l);
            apply_stats(l, project);
            allowances(l, project);
            if name == "stats-empty" {
                l.app.services.checkouts.get_mut(project).unwrap().stats =
                    Some(OpenCodeStats::default());
            }
        }
    }
}

fn tokens([input, read, write, reasoning, output]: [f64; 5]) -> StatsTokens {
    StatsTokens {
        input,
        output,
        reasoning,
        cache: StatsCacheTokens { read, write },
    }
}

fn model(id: &str, brand: &str, steps: u64, cost: f64, parts: [f64; 5]) -> StatsModelUsage {
    StatsModelUsage {
        model: StatsModelRef {
            id: id.into(),
            provider_id: brand.into(),
            variant: None,
        },
        steps,
        cost,
        tokens: tokens(parts),
        unpriced: 0,
        rates: None,
    }
}

pub(super) fn apply_stats(l: &mut Live, project: &str) {
    let models = vec![
        model(
            "gpt-6.3-astra",
            "openai",
            26962,
            1551.98,
            [540e6, 4460e6, 80e6, 40e6, 80e6],
        ),
        model(
            "claude-opus-4-6",
            "anthropic",
            12121,
            830.32,
            [220e6, 1840e6, 45e6, 20e6, 35e6],
        ),
        model(
            "gpt-5.4",
            "openai",
            6010,
            316.40,
            [120e6, 1060e6, 25e6, 15e6, 30e6],
        ),
        model(
            "gemini-3.1-pro",
            "google",
            2980,
            204.,
            [58e6, 432e6, 10e6, 8e6, 12e6],
        ),
        model(
            "gpt-5",
            "Codex",
            18,
            0.20,
            [22300., 56400., 0., 5500., 8000.],
        ),
    ];
    let tokens = tokens(std::array::from_fn(|i| {
        models.iter().map(|m| m.tokens.by_type()[i]).sum()
    }));
    let cost = models.iter().map(|m| m.cost).sum();
    let steps = models.iter().map(|m| m.steps).sum();
    let start = NaiveDate::from_ymd_opt(2026, 11, 25).unwrap();
    let weights = [
        9, 18, 14, 7, 24, 32, 16, 4, 11, 28, 31, 13, 52, 26, 19, 8, 12, 24, 37, 18, 13, 29, 63, 55,
        16, 9, 21, 33, 19, 26,
    ];
    let prices = [
        4, 14, 19, 8, 12, 31, 18, 9, 12, 31, 24, 18, 40, 35, 9, 6, 13, 30, 46, 24, 22, 30, 65, 39,
        27, 10, 19, 51, 32, 25,
    ];
    let distribute = |total: f64, weights: &[u32], i: usize| {
        let scale = total / weights.iter().sum::<u32>() as f64;
        let before = weights[..i].iter().sum::<u32>();
        ((before + weights[i]) as f64 * scale).round() - (before as f64 * scale).round()
    };
    let activity = (0..weights.len())
        .map(|i| StatsActivity {
            date: (start + chrono::Duration::days(i as i64)).to_string(),
            steps: distribute(steps as f64, &weights, i) as u64,
            tokens: distribute(tokens.total(), &weights, i),
            cost: distribute(cost * 100., &prices, i) / 100.,
            ..Default::default()
        })
        .collect();
    let checkout = l.app.services.checkouts.get_mut(project).unwrap();
    checkout.stats = Some(OpenCodeStats {
        range: StatsRange {
            from: start
                .and_hms_opt(0, 0, 0)
                .unwrap()
                .and_utc()
                .timestamp_millis() as f64,
            to: l.feed.displayed_at() as f64,
        },
        sessions: 471,
        subagents: 48,
        prompts: 2156,
        steps,
        tokens,
        cost,
        duration_ms: 535_320_000,
        active_days: 30,
        streak: 30,
        activity,
        models,
        providers: vec![
            StatsProviderUsage {
                provider: StatsProvider::OpenCode,
                sessions: 470,
                tokens: 9.13e9,
                cost: 2902.70,
                unpriced: false,
            },
            StatsProviderUsage {
                provider: StatsProvider::Codex,
                sessions: 1,
                tokens: 92200.,
                cost: 0.20,
                unpriced: false,
            },
        ],
        ..Default::default()
    });
    checkout.stats_filter = serde_json::to_string(&l.commands.stats.filter()).unwrap();
}

pub(super) fn allowances(l: &mut Live, project: &str) {
    let now = l.feed.displayed_at();
    let at = |minutes: u64| now + minutes * 60_000;
    let iso = |minutes| {
        DateTime::from_timestamp_millis(at(minutes) as i64)
            .unwrap()
            .to_rfc3339()
    };
    let usage = &mut l.app.services.checkouts.get_mut(project).unwrap().usage;
    usage.insert(
        Provider::OpenCode,
        json!({
            "go": {
                "rolling": {"percent": 24, "resetsAt": at(258)},
                "weekly": {"percent": 41, "resetsAt": at(2760)},
                "monthly": {"percent": 19, "resetsAt": at(26820)}
            }
        }),
    );
    usage.insert(
        Provider::Antigravity,
        json!({"groups": [
            {"name":"Gemini Models","buckets":[
                {"window":"weekly","remaining_fraction":0.86,"reset_time":iso(7560)},
                {"window":"5h","remaining_fraction":0.47,"reset_time":iso(194)}
            ]},
            {"name":"Claude Models","buckets":[
                {"window":"5h","remaining_fraction":0.12,"reset_time":iso(112)}
            ]}
        ]}),
    );
    usage.insert(
        Provider::Codex,
        json!({"rateLimits":{
            "primary":{"usedPercent":35,"windowDurationMins":300,"resetsAt":at(147)/1000},
            "secondary":{"usedPercent":26,"windowDurationMins":10080,"resetsAt":at(6195)/1000}
        }}),
    );
}
