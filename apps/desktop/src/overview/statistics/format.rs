//! Value formatters shared by the Usage chart, totals and table.

pub(super) fn model_name(id: &str) -> String {
    let slug = id.rsplit('/').next().unwrap_or(id);
    let family = match slug.split('-').next() {
        Some("gpt") => "GPT",
        Some("claude") => "Claude",
        Some("gemini") => "Gemini",
        Some("grok") => "Grok",
        Some("deepseek") => "DeepSeek",
        _ => return id.to_owned(),
    };
    let mut name = family.to_owned();
    let mut version = false;
    for part in slug.split('-').skip(1).filter(|part| !part.is_empty()) {
        let digit = part.len() == 1 && part.as_bytes()[0].is_ascii_digit();
        name.push(if version && digit { '.' } else { ' ' });
        version = digit;
        let mut chars = part.chars();
        if let Some(first) = chars.next() {
            name.push(first.to_ascii_uppercase());
            name.push_str(chars.as_str());
        }
    }
    name
}

pub(super) fn dollars(usd: f64) -> String {
    if usd > 0. && usd < 0.01 {
        return "<$0.01".into();
    }
    let amount = format!("{usd:.2}");
    let (whole, cents) = amount.split_once('.').unwrap();
    let mut value = String::with_capacity(1 + amount.len() + whole.len() / 3);
    value.push('$');
    for (i, digit) in whole.chars().enumerate() {
        if i != 0 && (whole.len() - i).is_multiple_of(3) {
            value.push(',');
        }
        value.push(digit);
    }
    value.push('.');
    value.push_str(cents);
    value
}

pub(super) fn cost(usd: f64, unpriced: bool) -> String {
    if unpriced && usd == 0. {
        "—".into()
    } else if unpriced {
        format!("{}+", dollars(usd))
    } else {
        dollars(usd)
    }
}

pub(super) fn daily_cost(day: &caelum_protocol::StatsActivity) -> String {
    let value = cost(day.cost, day.unpriced);
    if day.estimated_cost && day.cost > 0. {
        format!("≈{value}")
    } else {
        value
    }
}

pub(super) fn compact(n: f64) -> String {
    for (scale, unit) in [(1e12, "T"), (1e9, "B"), (1e6, "M"), (1e3, "K")] {
        if n >= scale {
            let value = n / scale;
            let digits = if value < 10. { 2 } else { 1 };
            let number = format!("{value:.digits$}");
            return format!(
                "{}{unit}",
                number.trim_end_matches('0').trim_end_matches('.')
            );
        }
    }
    format!("{n:.0}")
}

pub(super) fn percent(share: f64) -> String {
    if share > 0. && share < 0.001 {
        "<0.1%".into()
    } else if share > 0.999 && share < 1. {
        ">99.9%".into()
    } else if share == 0. || share >= 1. {
        format!("{:.0}%", share.min(1.) * 100.)
    } else {
        format!("{:.1}%", share * 100.)
    }
}

pub(super) fn sessions(count: u64) -> String {
    if count == 1 {
        "1 session".to_owned()
    } else {
        format!("{count} sessions")
    }
}
