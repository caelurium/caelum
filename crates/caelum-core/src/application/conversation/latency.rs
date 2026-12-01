use serde::{Deserialize, Serialize};

use super::{Conversation, Entry, EntryKind};

const MAX_SLOWEST_TOOLS: usize = 5;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolLatency {
    pub name: String,
    pub label: String,
    pub duration_ms: u64,
}

/// Phase-level latency breakdown for a completed turn.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnLatencyBreakdown {
    pub total_ms: u64,
    pub active_ms: u64,
    pub thinking_ms: u64,
    pub tools_ms: u64,
    pub user_wait_ms: u64,
    pub generation_ms: u64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub slowest_tools: Vec<ToolLatency>,
}

impl TurnLatencyBreakdown {
    pub fn phase_percent(&self, phase_ms: u64) -> u64 {
        if self.active_ms == 0 {
            0
        } else {
            ((phase_ms as f64 / self.active_ms as f64) * 100.0).round() as u64
        }
    }
}

pub(super) fn compute_breakdown(
    entries: &[Entry],
    turn_start: u64,
    turn_end: u64,
    first_output_at: Option<u64>,
    user_wait_spans: &[(u64, u64)],
) -> TurnLatencyBreakdown {
    let end = turn_end.max(turn_start);
    let total_ms = end.saturating_sub(turn_start);
    let clamped_wait = merge_intervals(
        user_wait_spans
            .iter()
            .filter_map(|&(s, e)| clamp_interval(s, e, turn_start, end)),
    );
    let user_wait_ms = interval_total(&clamped_wait);
    let active_ms = total_ms.saturating_sub(user_wait_ms);

    let mut raw_tool_spans = Vec::new();
    let mut raw_reasoning_spans = Vec::new();
    let mut raw_generation_spans = Vec::new();
    let mut tool_items = Vec::new();

    let mut turn_entries = entries.iter().filter(|e| !e.is_local_reply()).peekable();
    while let Some(entry) = turn_entries.next() {
        let next_start = turn_entries
            .peek()
            .and_then(|next| next.started_at)
            .unwrap_or(end);
        match entry.kind() {
            EntryKind::Tool => {
                if let Some((s, e)) = tool_interval(entry, turn_start, end, next_start) {
                    let duration_ms = e.saturating_sub(s);
                    if duration_ms > 0 {
                        raw_tool_spans.push((s, e));
                        tool_items.push(ToolLatency {
                            name: if entry.name.trim().is_empty() {
                                "tool".into()
                            } else {
                                entry.name.clone()
                            },
                            label: tool_label(entry),
                            duration_ms,
                        });
                    }
                }
            }
            EntryKind::Reasoning => {
                if let Some((s, e)) = entry_interval(entry, turn_start, end, next_start) {
                    if e > s {
                        raw_reasoning_spans.push((s, e));
                    }
                }
            }
            EntryKind::Assistant => {
                let start = entry.started_at.or(first_output_at).unwrap_or(turn_start);
                let stop = entry.metadata["ended"].as_u64().unwrap_or(end);
                if let Some((s, e)) = clamp_interval(start, stop, turn_start, end) {
                    if e > s {
                        raw_generation_spans.push((s, e));
                    }
                }
            }
            _ => {}
        }
    }

    let tool_spans = subtract_intervals(&merge_intervals(raw_tool_spans), &clamped_wait);
    let tools_ms = interval_total(&tool_spans);

    let blocked_for_thinking = merge_intervals(
        clamped_wait
            .iter()
            .copied()
            .chain(tool_spans.iter().copied()),
    );
    let thinking_spans =
        subtract_intervals(&merge_intervals(raw_reasoning_spans), &blocked_for_thinking);
    let mut thinking_ms = interval_total(&thinking_spans);

    let blocked_for_gen = merge_intervals(
        blocked_for_thinking
            .iter()
            .copied()
            .chain(thinking_spans.iter().copied()),
    );
    let generation_spans =
        subtract_intervals(&merge_intervals(raw_generation_spans), &blocked_for_gen);
    let mut generation_ms = interval_total(&generation_spans);

    let accounted = thinking_ms
        .saturating_add(tools_ms)
        .saturating_add(generation_ms);
    if accounted < active_ms {
        let remainder = active_ms - accounted;
        if entries
            .iter()
            .any(|e| e.kind() == EntryKind::Assistant && !e.is_local_reply())
        {
            generation_ms = generation_ms.saturating_add(remainder);
        } else if entries.iter().any(|e| e.kind() == EntryKind::Reasoning) {
            thinking_ms = thinking_ms.saturating_add(remainder);
        } else {
            generation_ms = generation_ms.saturating_add(remainder);
        }
    }

    tool_items.sort_by(|a, b| {
        b.duration_ms
            .cmp(&a.duration_ms)
            .then_with(|| a.label.cmp(&b.label))
    });
    tool_items.truncate(MAX_SLOWEST_TOOLS);

    TurnLatencyBreakdown {
        total_ms,
        active_ms,
        thinking_ms,
        tools_ms,
        user_wait_ms,
        generation_ms,
        slowest_tools: tool_items,
    }
}

impl Conversation {
    /// Returns the latency breakdown for a completed assistant entry, falling back to history spans.
    pub fn turn_latency_for_entry(&self, entry_id: &str) -> Option<TurnLatencyBreakdown> {
        let pos = self.entries.iter().position(|e| e.id == entry_id)?;
        let entry = &self.entries[pos];
        if let Some(stored) = entry.metadata.get("turnLatency") {
            if let Ok(parsed) = serde_json::from_value::<TurnLatencyBreakdown>(stored.clone()) {
                return Some(parsed);
            }
        }
        let total_ms = entry.metadata["outputDurationMs"].as_u64()?;
        let turn_end = entry.metadata["ended"]
            .as_u64()
            .or(entry.metadata["outputEndedAt"].as_u64())
            .or_else(|| entry.started_at.map(|s| s.saturating_add(total_ms)))?;
        let turn_start = entry.metadata["outputStartedAt"]
            .as_u64()
            .unwrap_or_else(|| turn_end.saturating_sub(total_ms));
        let start_idx = self.entries[..pos]
            .iter()
            .rposition(|e| e.kind() == EntryKind::User)
            .map_or(0, |i| i + 1);
        let slice = &self.entries[start_idx..=pos];
        Some(compute_breakdown(
            slice,
            turn_start,
            turn_end,
            entry.started_at,
            &[],
        ))
    }
}

fn tool_interval(
    entry: &Entry,
    turn_start: u64,
    turn_end: u64,
    fallback_end: u64,
) -> Option<(u64, u64)> {
    let explicit_dur = entry.metadata["durationMs"].as_u64();
    let start = entry.started_at;
    let end = entry.metadata["ended"].as_u64();
    match (start, end, explicit_dur) {
        (Some(s), Some(e), _) if e >= s => clamp_interval(s, e, turn_start, turn_end),
        (Some(s), None, Some(d)) => clamp_interval(s, s.saturating_add(d), turn_start, turn_end),
        (None, Some(e), Some(d)) => clamp_interval(e.saturating_sub(d), e, turn_start, turn_end),
        (Some(s), None, None) => clamp_interval(s, fallback_end, turn_start, turn_end),
        (None, None, Some(d)) => clamp_interval(
            turn_start,
            turn_start.saturating_add(d),
            turn_start,
            turn_end,
        ),
        _ => None,
    }
}

fn entry_interval(
    entry: &Entry,
    turn_start: u64,
    turn_end: u64,
    fallback_end: u64,
) -> Option<(u64, u64)> {
    let start = entry.started_at?;
    let end = entry.metadata["ended"].as_u64().unwrap_or(fallback_end);
    clamp_interval(start, end, turn_start, turn_end)
}

fn clamp_interval(start: u64, end: u64, min: u64, max: u64) -> Option<(u64, u64)> {
    let s = start.clamp(min, max);
    let e = end.clamp(min, max);
    (e > s).then_some((s, e))
}

fn merge_intervals(intervals: impl IntoIterator<Item = (u64, u64)>) -> Vec<(u64, u64)> {
    let mut sorted: Vec<(u64, u64)> = intervals.into_iter().filter(|(s, e)| e > s).collect();
    if sorted.is_empty() {
        return sorted;
    }
    sorted.sort_unstable_by_key(|&(s, e)| (s, e));
    let mut merged: Vec<(u64, u64)> = Vec::with_capacity(sorted.len());
    for (s, e) in sorted {
        if let Some(last) = merged.last_mut() {
            if s <= last.1 {
                last.1 = last.1.max(e);
                continue;
            }
        }
        merged.push((s, e));
    }
    merged
}

fn subtract_intervals(base: &[(u64, u64)], cut: &[(u64, u64)]) -> Vec<(u64, u64)> {
    if base.is_empty() || cut.is_empty() {
        return base.to_vec();
    }
    let mut out = Vec::new();
    for &(mut s, e) in base {
        for &(cs, ce) in cut {
            if ce <= s {
                continue;
            }
            if cs >= e {
                break;
            }
            if cs > s {
                out.push((s, cs));
            }
            s = ce.min(e);
            if s >= e {
                break;
            }
        }
        if s < e {
            out.push((s, e));
        }
    }
    out
}

fn interval_total(intervals: &[(u64, u64)]) -> u64 {
    intervals
        .iter()
        .fold(0u64, |sum, &(s, e)| sum.saturating_add(e.saturating_sub(s)))
}

fn tool_label(entry: &Entry) -> String {
    let name = if entry.name.trim().is_empty() {
        "tool"
    } else {
        entry.name.trim()
    };
    let hint = entry
        .input
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("");
    if hint.is_empty() || hint.starts_with('{') || hint.starts_with('[') {
        name.to_owned()
    } else {
        let mut chars = hint.chars();
        let short: String = chars.by_ref().take(36).collect();
        if chars.next().is_some() {
            format!("{name} · {short}…")
        } else {
            format!("{name} · {short}")
        }
    }
}
