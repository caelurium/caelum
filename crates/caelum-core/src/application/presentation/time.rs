//! Durations and service timestamps on the application clock.
pub fn duration(ms: u64) -> String {
    let seconds = ms / 1000;
    if seconds >= 3600 {
        format!("{}h {}m", seconds / 3600, seconds % 3600 / 60)
    } else if seconds >= 60 {
        format!("{}m {}s", seconds / 60, seconds % 60)
    } else {
        format!("{:.1}s", ms as f64 / 1000.0)
    }
}

pub fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

/// RFC 3339 service timestamp, in milliseconds on the application clock.
pub fn timestamp(value: &str) -> Option<u64> {
    let at =
        time::OffsetDateTime::parse(value, &time::format_description::well_known::Rfc3339).ok()?;
    u64::try_from(at.unix_timestamp_nanos() / 1_000_000).ok()
}

/// A quiet, honest age for a recorded timestamp.
pub fn relative(at: u64, now: u64) -> String {
    let elapsed = now.saturating_sub(at);
    let minutes = elapsed / 60_000;
    match minutes {
        0 => "now".into(),
        1..=59 => format!("{minutes}m ago"),
        60..=1_439 => format!("{}h ago", minutes / 60),
        1_440..=10_079 => format!("{}d ago", minutes / 1_440),
        10_080..=43_199 => format!("{}w ago", minutes / 10_080),
        43_200..=525_599 => format!("{}mo ago", minutes / 43_200),
        _ => format!("{}y ago", minutes / 525_600),
    }
}
