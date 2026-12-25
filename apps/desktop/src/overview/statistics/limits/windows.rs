use caelum_core::application::{Provider, presentation::timestamp};
use serde_json::Value;

const MINUTE: u64 = 60_000;
const HOUR: u64 = 60 * MINUTE;
const DAY: u64 = 24 * HOUR;

pub(super) struct Group {
    pub name: String,
    pub windows: Vec<Window>,
    pub link: Option<(&'static str, String)>,
}

pub(super) struct Window {
    pub name: String,
    pub remaining: f64,
    pub limited: bool,
    pub reset: Option<String>,
    pub pace: Option<f32>,
}

fn countdown(ms: u64) -> String {
    let minutes = ms.div_ceil(MINUTE);
    let hours = minutes / 60;
    if hours >= 24 {
        format!("{}d {}h", hours / 24, hours % 24)
    } else if hours > 0 {
        format!("{hours}h {}m", minutes % 60)
    } else {
        format!("{minutes}m")
    }
}

impl Window {
    fn new(
        name: &str,
        remaining: f64,
        limited: bool,
        reset: Option<u64>,
        duration: u64,
        now: u64,
    ) -> Self {
        let until = reset.filter(|t| *t > now).map(|t| t - now);
        // Both the fill and the pacing marker measure the *remaining* fraction.
        let pace = until
            .filter(|ms| *ms < duration)
            .map(|ms| ms as f32 / duration as f32);
        Self {
            name: name.into(),
            remaining: remaining.clamp(0., 1.),
            limited,
            reset: until.map(countdown),
            pace,
        }
    }
}

pub(super) fn groups(provider: Provider, value: &Value, now: u64) -> Vec<Group> {
    match provider {
        Provider::OpenCode => opencode(value, now),
        Provider::Antigravity => antigravity(value, now),
        Provider::Codex => codex(value, now),
    }
}

fn opencode(value: &Value, now: u64) -> Vec<Group> {
    let mut windows = Vec::new();
    for (id, name, duration) in [
        ("rolling", "Go session", 5 * HOUR),
        ("weekly", "Go weekly", 7 * DAY),
        ("monthly", "Go monthly", 30 * DAY),
    ] {
        let item = &value["go"][id];
        if let Some(used) = item["percent"].as_f64() {
            windows.push(Window::new(
                name,
                (100. - used) / 100.,
                item["limited"] == true,
                item["resetsAt"].as_u64(),
                item["durationMs"].as_u64().unwrap_or(duration),
                now,
            ));
        }
    }
    for budget in value["budgets"].as_array().into_iter().flatten() {
        let Some(limit) = budget["limit"].as_f64().filter(|v| *v > 0.) else {
            continue;
        };
        let Some(spent) = budget["spent"].as_f64() else {
            continue;
        };
        let name = budget["name"]
            .as_str()
            .filter(|name| !name.is_empty())
            .unwrap_or("Monthly budget");
        windows.push(Window::new(
            &format!("{name} · ${spent:.2} / ${limit:.2}"),
            1. - spent / limit,
            spent >= limit,
            budget["resetsAt"].as_u64(),
            0,
            now,
        ));
    }
    if windows.is_empty() {
        return vec![];
    }
    let link = value["workspace"]["usageURL"]
        .as_str()
        .filter(|url| !url.is_empty())
        .map(|url| ("Open usage dashboard", url.into()));
    vec![Group {
        name: "OpenCode".into(),
        windows,
        link,
    }]
}

fn description_reset(description: &str) -> Option<String> {
    let mut words = description.split_whitespace();
    while let Some(word) = words.next() {
        let Ok(amount) = word.parse::<u64>() else {
            continue;
        };
        let unit = match words
            .next()?
            .trim_end_matches('.')
            .to_ascii_lowercase()
            .as_str()
        {
            "d" | "day" | "days" => "d",
            "h" | "hr" | "hrs" | "hour" | "hours" => "h",
            "m" | "min" | "mins" | "minute" | "minutes" => "m",
            "w" | "wk" | "wks" | "week" | "weeks" => "w",
            _ => continue,
        };
        return Some(format!("{amount}{unit}"));
    }
    None
}

fn antigravity(value: &Value, now: u64) -> Vec<Group> {
    let mut groups = Vec::new();
    let mut link = value["tier"]["upgradeUri"]
        .as_str()
        .filter(|url| !url.is_empty())
        .map(|url| ("Manage plan", url.into()));
    for group in value["groups"].as_array().into_iter().flatten() {
        let name = group["name"]
            .as_str()
            .filter(|s| !s.is_empty())
            .unwrap_or("Antigravity")
            .trim();
        let name = name
            .strip_suffix(" Models")
            .or_else(|| name.strip_suffix(" models"))
            .unwrap_or(name);
        let mut windows = Vec::new();
        for bucket in group["buckets"].as_array().into_iter().flatten() {
            let Some(left) = bucket["remaining_fraction"].as_f64() else {
                continue;
            };
            let id = bucket["window"].as_str().unwrap_or_default().trim();
            let (label, duration) = match id.to_ascii_lowercase().as_str() {
                "5h" | "five_hour" | "5_hour" => ("5h", 5 * HOUR),
                "daily" | "day" | "24h" => ("Daily", DAY),
                "weekly" | "week" | "7d" => ("Weekly", 7 * DAY),
                "monthly" | "month" | "30d" => ("Monthly", 30 * DAY),
                _ => (
                    bucket["name"]
                        .as_str()
                        .unwrap_or(if id.is_empty() { "Quota" } else { id }),
                    0,
                ),
            };
            let reset = bucket["reset_time"].as_str().and_then(timestamp);
            let mut window =
                Window::new(label, left, bucket["limited"] == true, reset, duration, now);
            if reset.is_none() {
                window.reset = bucket["description"].as_str().and_then(description_reset);
            }
            windows.push((duration, window));
        }
        if !windows.is_empty() {
            windows.sort_by_key(|(duration, _)| *duration);
            groups.push(Group {
                name: name.into(),
                windows: windows.into_iter().map(|(_, window)| window).collect(),
                link: link.take(),
            });
        }
    }
    groups
}

fn codex(value: &Value, now: u64) -> Vec<Group> {
    let mut windows = Vec::new();
    let mut collect = |id: &str, limits: &Value| {
        for (key, fallback) in [("primary", "Session"), ("secondary", "Weekly")] {
            let item = &limits[key];
            let Some(used) = item["usedPercent"].as_f64() else {
                continue;
            };
            let minutes = item["windowDurationMins"].as_u64().unwrap_or_default();
            let window = match minutes {
                0 => fallback.into(),
                1440 => "Daily".into(),
                10080 => "Weekly".into(),
                n if n.is_multiple_of(60) => format!("{}h", n / 60),
                n => format!("{n}m"),
            };
            let name = if id == "codex" {
                window
            } else {
                format!("{} · {window}", limits["limitName"].as_str().unwrap_or(id))
            };
            let reset = item["resetsAt"]
                .as_u64()
                .map(|seconds| seconds.saturating_mul(1000));
            windows.push(Window::new(
                &name,
                (100. - used) / 100.,
                used >= 100.,
                reset,
                minutes.saturating_mul(MINUTE),
                now,
            ));
        }
    };
    // Some servers include the primary snapshot in both representations.
    let primary = value.get("rateLimits").unwrap_or(value);
    let id = primary["limitId"].as_str().unwrap_or("codex");
    let keyed = value["rateLimitsByLimitId"].as_object();
    if keyed.is_none_or(|map| !map.contains_key(id)) {
        collect(id, primary);
    }
    if let Some(map) = keyed {
        for (id, limit) in map {
            collect(id, limit);
        }
    }
    if windows.is_empty() {
        return vec![];
    }
    vec![Group {
        name: "Codex".into(),
        windows,
        link: None,
    }]
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn codex_keeps_distinct_limits_and_converts_epoch_seconds_for_pacing() {
        let now = 1_800_000_000_000;
        let primary = json!({"primary": {
            "usedPercent": 85, "resetsAt": (now + 150 * MINUTE) / 1000, "windowDurationMins": 300
        }});
        let data = json!({
            "rateLimits": primary,
            "rateLimitsByLimitId": {
                "codex": primary,
                "review": {"limitName":"Review", "secondary":{"usedPercent": 102, "windowDurationMins":10080}}
            }
        });
        let groups = groups(Provider::Codex, &data, now);
        let windows = &groups[0].windows;
        assert_eq!(windows.len(), 2);
        let session = windows.iter().find(|w| w.name == "5h").unwrap();
        assert_eq!(session.remaining, 0.15);
        assert_eq!(session.reset.as_deref(), Some("2h 30m"));
        assert_eq!(session.pace, Some(0.5));
        let review = windows
            .iter()
            .find(|w| w.name == "Review · Weekly")
            .unwrap();
        assert_eq!(review.remaining, 0.);
        assert!(review.limited && review.reset.is_none() && review.pace.is_none());
    }

    #[test]
    fn expired_or_description_only_windows_do_not_invent_a_pace() {
        let go = opencode(
            &json!({"go": {
                "rolling": {"percent": 92, "limited": true, "resetsAt": 1000},
                "weekly": {"resetsAt": 10000}
            }}),
            2000,
        );
        assert_eq!(go[0].windows.len(), 1);
        let window = &go[0].windows[0];
        assert_eq!(window.remaining, 0.08);
        assert!(window.limited && window.reset.is_none() && window.pace.is_none());
        let groups = antigravity(
            &json!({"groups": [{"buckets": [
                {"window": "5h", "remaining_fraction": 0.7, "description": "Refreshes in 3 hours."}
            ]}]}),
            2000,
        );
        let window = &groups[0].windows[0];
        assert_eq!(window.reset.as_deref(), Some("3h"));
        assert!(window.pace.is_none());
    }
}
