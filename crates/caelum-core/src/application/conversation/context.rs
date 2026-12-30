use serde_json::Value;

use super::{Conversation, Entry, EntryKind};

const MAX_LARGEST_ITEMS: usize = 5;
const IMAGE_ESTIMATED_TOKENS: u64 = 1_000;
const SUMMARY_MAX_BYTES: usize = 4_000;
const SUMMARY_MAX_TURNS: usize = 8;

/// Exact provider-reported token counts for the latest model request.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TokenUsage {
    pub total: u64,
    pub input: Option<u64>,
    pub cached_input: Option<u64>,
    pub cache_write: Option<u64>,
    pub output: Option<u64>,
    pub reasoning: Option<u64>,
}

impl TokenUsage {
    pub fn has_breakdown(&self) -> bool {
        self.input.is_some()
            || self.cached_input.is_some()
            || self.cache_write.is_some()
            || self.output.is_some()
            || self.reasoning.is_some()
    }
}

/// Configurable percentage thresholds for context meter warning states.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ContextThresholds {
    pub warning_percent: u8,
    pub critical_percent: u8,
}

impl Default for ContextThresholds {
    fn default() -> Self {
        Self {
            warning_percent: 75,
            critical_percent: 90,
        }
    }
}

impl ContextThresholds {
    pub fn normalized(self) -> Self {
        let warning = self.warning_percent.clamp(1, 99);
        let critical = self.critical_percent.clamp(warning, 100);
        Self {
            warning_percent: warning,
            critical_percent: critical,
        }
    }

    pub fn level(self, percent: Option<f64>) -> ContextLevel {
        let Some(percent) = percent.filter(|p| p.is_finite()) else {
            return ContextLevel::Normal;
        };
        let t = self.normalized();
        if percent >= f64::from(t.critical_percent) {
            ContextLevel::Critical
        } else if percent >= f64::from(t.warning_percent) {
            ContextLevel::Warning
        } else {
            ContextLevel::Normal
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ContextLevel {
    #[default]
    Normal,
    Warning,
    Critical,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ContextCategory {
    Conversation,
    Tools,
    Reasoning,
    Attachments,
    System,
}

impl ContextCategory {
    pub const ALL: [Self; 5] = [
        Self::Conversation,
        Self::Tools,
        Self::Reasoning,
        Self::Attachments,
        Self::System,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Conversation => "Conversation turns",
            Self::Tools => "Tool outputs & diffs",
            Self::Reasoning => "Reasoning",
            Self::Attachments => "Attachments & images",
            Self::System => "System & overhead",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ContextCategoryShare {
    pub category: ContextCategory,
    pub estimated_tokens: u64,
    pub fraction_of_used: f64,
    pub fraction_of_window: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContextItem {
    pub entry_id: String,
    pub kind: EntryKind,
    pub category: ContextCategory,
    pub title: String,
    pub preview: String,
    pub estimated_tokens: u64,
}

/// Combined exact provider usage and estimated per-category context breakdown.
#[derive(Debug, Clone, PartialEq)]
pub struct ContextBreakdown {
    pub reported: Option<TokenUsage>,
    pub context_window: Option<u64>,
    pub total_tokens: u64,
    pub estimated_visible_tokens: u64,
    pub percent: Option<f64>,
    pub level: ContextLevel,
    pub categories: Vec<ContextCategoryShare>,
    pub largest_items: Vec<ContextItem>,
    pub active_entries: usize,
    pub compacted_entries: usize,
}

impl Conversation {
    pub(super) fn clear_context_usage(&mut self, at: u64) {
        self.used_tokens = None;
        self.token_usage = None;
        self.usage_at = at;
    }

    pub(super) fn codex_history_usage(&mut self, turns: &[Value], older: bool) {
        // A turn may include compaction followed by more live requests. Only
        // backfill missing usage; the first page on resume is also prepended.
        if self.used_tokens.is_some() || (older && !self.entries.is_empty()) {
            return;
        }
        for turn in turns.iter().rev() {
            let at = turn["completedAt"]
                .as_u64()
                .or(turn["startedAt"].as_u64())
                .or(turn["createdAt"].as_u64())
                .map(super::timestamp_ms)
                .unwrap_or(0);
            if at < self.usage_at {
                return;
            }
            let items = super::array(&turn["items"]);
            for part in std::iter::once(turn).chain(items.iter().rev()) {
                if part
                    .get("tokenUsage")
                    .is_some_and(|usage| self.apply_codex_usage(usage))
                {
                    self.usage_model = turn["model"].as_str().map(str::to_owned);
                    return;
                }
                if part["type"] == "contextCompaction"
                    && super::codex::item(part, turn["status"] != "inProgress")
                        .as_ref()
                        .is_some_and(successful_compaction)
                {
                    self.clear_context_usage(at);
                    return;
                }
            }
        }
    }

    pub(super) fn apply_codex_usage(&mut self, usage: &Value) -> bool {
        // Thread totals are cumulative; only the last request occupies the window.
        let last = usage.get("last").unwrap_or(usage);
        if let Some(used) = last["totalTokens"].as_u64() {
            let cache_write = last["cacheWriteInputTokens"]
                .as_u64()
                .or(last["cachedWriteTokens"].as_u64());
            self.set_usage(last, used, cache_write);
            self.context_window = usage["modelContextWindow"].as_u64().filter(|n| *n > 0);
            return true;
        }
        false
    }

    pub(super) fn set_usage(&mut self, data: &Value, used: u64, cache_write: Option<u64>) {
        let cached_input = data["cachedInputTokens"]
            .as_u64()
            .or(data["cachedReadTokens"].as_u64());
        let input = data["inputTokens"].as_u64().map(|n| {
            n.saturating_sub(cached_input.unwrap_or(0))
                .saturating_sub(cache_write.unwrap_or(0))
        });
        let reasoning = data["reasoningOutputTokens"]
            .as_u64()
            .or(data["thoughtTokens"].as_u64());
        let output = data["outputTokens"]
            .as_u64()
            .map(|n| n.saturating_sub(reasoning.unwrap_or(0)));
        self.used_tokens = Some(used);
        self.token_usage = Some(TokenUsage {
            total: used,
            input,
            cached_input,
            cache_write,
            output,
            reasoning,
        });
    }

    /// Computes exact provider totals alongside estimated per-category shares and largest items.
    pub fn context_breakdown(
        &self,
        context_window: Option<u64>,
        thresholds: ContextThresholds,
    ) -> ContextBreakdown {
        self.context_breakdown_for_limit(self.context_window.or(context_window), thresholds)
    }

    /// Use the capacity of the next model, which may differ from the last request.
    pub fn context_breakdown_for_limit(
        &self,
        context_window: Option<u64>,
        thresholds: ContextThresholds,
    ) -> ContextBreakdown {
        let limit = context_window.filter(|&n| n > 0);
        let reported = self.token_usage.or_else(|| {
            self.used_tokens.map(|total| TokenUsage {
                total,
                ..Default::default()
            })
        });
        let start = active_window_start(&self.entries);
        let active = &self.entries[start..];

        let mut raw_conversation = 0u64;
        let mut raw_tools = 0u64;
        let mut raw_reasoning = 0u64;
        let mut raw_attachments = 0u64;
        let mut candidates: Vec<(usize, u64, ContextCategory)> = Vec::new();

        for (offset, entry) in active.iter().enumerate() {
            if entry.kind() == EntryKind::Status {
                continue;
            }
            let est = estimate_entry(entry);
            raw_conversation = raw_conversation.saturating_add(est.conversation);
            raw_tools = raw_tools.saturating_add(est.tools);
            raw_reasoning = raw_reasoning.saturating_add(est.reasoning);
            raw_attachments = raw_attachments.saturating_add(est.attachments);
            let total = est.total();
            if total > 0 {
                candidates.push((offset, total, est.primary_category(entry.kind())));
            }
        }

        candidates.sort_by(|a, b| {
            b.1.cmp(&a.1)
                .then_with(|| active[a.0].id.cmp(&active[b.0].id))
        });
        candidates.truncate(MAX_LARGEST_ITEMS);

        let items: Vec<ContextItem> = candidates
            .into_iter()
            .map(|(offset, estimated_tokens, category)| {
                let entry = &active[offset];
                let (title, preview) = item_labels(entry);
                ContextItem {
                    entry_id: entry.id.clone(),
                    kind: entry.kind(),
                    category,
                    title,
                    preview,
                    estimated_tokens,
                }
            })
            .collect();

        let estimated_visible_tokens = raw_conversation
            .saturating_add(raw_tools)
            .saturating_add(raw_reasoning)
            .saturating_add(raw_attachments);

        let (total_tokens, counts) = match reported {
            Some(usage) => {
                let exact = usage.total;
                if exact >= estimated_visible_tokens {
                    let system = exact - estimated_visible_tokens;
                    (
                        exact,
                        [
                            raw_conversation,
                            raw_tools,
                            raw_reasoning,
                            raw_attachments,
                            system,
                        ],
                    )
                } else {
                    let scaled = scale_buckets(
                        [raw_conversation, raw_tools, raw_reasoning, raw_attachments],
                        exact,
                    );
                    (exact, [scaled[0], scaled[1], scaled[2], scaled[3], 0])
                }
            }
            None => (
                estimated_visible_tokens,
                [
                    raw_conversation,
                    raw_tools,
                    raw_reasoning,
                    raw_attachments,
                    0,
                ],
            ),
        };

        let percent = if reported.is_some() || total_tokens > 0 {
            limit.map(|max| (total_tokens as f64 / max as f64) * 100.0)
        } else {
            None
        };
        let level = thresholds.level(percent);

        let categories = ContextCategory::ALL
            .into_iter()
            .zip(counts)
            .filter(|&(_, tokens)| tokens > 0)
            .map(|(category, estimated_tokens)| ContextCategoryShare {
                category,
                estimated_tokens,
                fraction_of_used: if total_tokens > 0 {
                    estimated_tokens as f64 / total_tokens as f64
                } else {
                    0.0
                },
                fraction_of_window: limit
                    .map(|max| (estimated_tokens as f64 / max as f64).min(1.0)),
            })
            .collect();

        ContextBreakdown {
            reported,
            context_window: limit,
            total_tokens,
            estimated_visible_tokens,
            percent,
            level,
            categories,
            largest_items: items,
            active_entries: active.len(),
            compacted_entries: start,
        }
    }

    /// Builds a concise carry-over summary suitable for starting a fresh session.
    pub fn fresh_session_summary(&self) -> String {
        let start = active_window_start(&self.entries);
        let active = &self.entries[start..];
        let mut sections = Vec::new();
        sections.push("Continue from the previous session summary below.".to_owned());

        if let Some(compaction) = active
            .iter()
            .rev()
            .find(|e| e.kind() == EntryKind::Compaction && !e.text.trim().is_empty())
        {
            sections.push(format!(
                "### Prior summary\n{}",
                truncate_chars(compaction.text.trim(), 1_400)
            ));
        }

        let mut turns = Vec::new();
        for entry in active {
            match entry.kind() {
                EntryKind::User => {
                    let (prompt, _) = crate::application::split_context(&entry.text);
                    let trimmed = prompt.trim();
                    if !trimmed.is_empty() {
                        turns.push(format!("- **User:** {}", single_line_excerpt(trimmed, 220)));
                    }
                }
                EntryKind::Assistant => {
                    let trimmed = entry.text.trim();
                    if !trimmed.is_empty() {
                        turns.push(format!(
                            "- **Assistant:** {}",
                            single_line_excerpt(trimmed, 260)
                        ));
                    }
                }
                _ => {}
            }
        }
        if turns.len() > SUMMARY_MAX_TURNS {
            turns = turns.split_off(turns.len() - SUMMARY_MAX_TURNS);
        }
        if !turns.is_empty() {
            sections.push(format!("### Recent context\n{}", turns.join("\n")));
        }

        let mut out = sections.join("\n\n");
        if out.len() > SUMMARY_MAX_BYTES {
            out.truncate(out.floor_char_boundary(SUMMARY_MAX_BYTES - '…'.len_utf8()));
            out.push('…');
        }
        out
    }
}

struct EntryEstimate {
    conversation: u64,
    tools: u64,
    reasoning: u64,
    attachments: u64,
}

impl EntryEstimate {
    fn total(&self) -> u64 {
        self.conversation
            .saturating_add(self.tools)
            .saturating_add(self.reasoning)
            .saturating_add(self.attachments)
    }

    fn primary_category(&self, kind: EntryKind) -> ContextCategory {
        match kind {
            EntryKind::Tool => ContextCategory::Tools,
            EntryKind::Reasoning => ContextCategory::Reasoning,
            EntryKind::User if self.attachments > self.conversation => ContextCategory::Attachments,
            _ => ContextCategory::Conversation,
        }
    }
}

fn estimate_entry(entry: &Entry) -> EntryEstimate {
    let media_tokens = (entry.media.len() as u64).saturating_mul(IMAGE_ESTIMATED_TOKENS);
    match entry.kind() {
        EntryKind::User => {
            let (prompt, files) = crate::application::split_context(&entry.text);
            let file_bytes: usize = files
                .iter()
                .map(|file| file.path.len() + file.content.len())
                .sum();
            EntryEstimate {
                conversation: approx_tokens(prompt.len()),
                tools: 0,
                reasoning: 0,
                attachments: approx_tokens(file_bytes).saturating_add(media_tokens),
            }
        }
        EntryKind::Assistant | EntryKind::Compaction => EntryEstimate {
            conversation: approx_tokens(entry.text.len()),
            tools: 0,
            reasoning: 0,
            attachments: media_tokens,
        },
        EntryKind::Reasoning => EntryEstimate {
            conversation: 0,
            tools: 0,
            reasoning: approx_tokens(entry.text.len()),
            attachments: media_tokens,
        },
        EntryKind::Tool => {
            let bytes =
                entry.name.len() + entry.input.len() + entry.output.len() + entry.error.len();
            EntryEstimate {
                conversation: 0,
                tools: approx_tokens(bytes),
                reasoning: 0,
                attachments: media_tokens,
            }
        }
        EntryKind::Status => EntryEstimate {
            conversation: 0,
            tools: 0,
            reasoning: 0,
            attachments: 0,
        },
    }
}

fn approx_tokens(bytes: usize) -> u64 {
    if bytes == 0 {
        0
    } else {
        bytes.div_ceil(4) as u64
    }
}

pub(super) fn successful_compaction(e: &Entry) -> bool {
    e.kind() == EntryKind::Compaction
        && e.complete()
        && e.error.is_empty()
        && !matches!(e.status(), "failed" | "error" | "interrupted" | "cancelled")
}

fn active_window_start(entries: &[Entry]) -> usize {
    entries.iter().rposition(successful_compaction).unwrap_or(0)
}

fn scale_buckets(raw: [u64; 4], target: u64) -> [u64; 4] {
    let sum: u64 = raw.iter().copied().sum();
    if sum == 0 || target == 0 {
        return [0; 4];
    }
    let mut scaled = [0u64; 4];
    let mut assigned = 0u64;
    let mut largest_idx = 0usize;
    for (i, &val) in raw.iter().enumerate() {
        if val > raw[largest_idx] {
            largest_idx = i;
        }
        let share = ((val as u128 * target as u128) / sum as u128) as u64;
        scaled[i] = share;
        assigned = assigned.saturating_add(share);
    }
    if assigned < target {
        scaled[largest_idx] = scaled[largest_idx].saturating_add(target - assigned);
    }
    scaled
}

fn item_labels(entry: &Entry) -> (String, String) {
    match entry.kind() {
        EntryKind::User => {
            let (prompt, files) = crate::application::split_context(&entry.text);
            let snippet = single_line_excerpt(prompt.trim(), 64);
            let preview = if snippet.is_empty() && !files.is_empty() {
                format!("{} attached file(s)", files.len())
            } else if snippet.is_empty() && !entry.media.is_empty() {
                format!("{} image(s)", entry.media.len())
            } else {
                snippet
            };
            ("User prompt".into(), preview)
        }
        EntryKind::Assistant => (
            "Assistant reply".into(),
            single_line_excerpt(entry.text.trim(), 64),
        ),
        EntryKind::Reasoning => (
            "Reasoning".into(),
            single_line_excerpt(entry.text.trim(), 64),
        ),
        EntryKind::Compaction => (
            "Compaction summary".into(),
            single_line_excerpt(entry.text.trim(), 64),
        ),
        EntryKind::Tool => {
            let heading = crate::application::presentation::Tool::heading(entry);
            let summary = single_line_excerpt(heading.summary.trim(), 64);
            let preview = if !summary.is_empty() {
                summary
            } else {
                single_line_excerpt(entry.output.trim(), 64)
            };
            (heading.name, preview)
        }
        EntryKind::Status => ("Status".into(), single_line_excerpt(entry.text.trim(), 64)),
    }
}

fn single_line_excerpt(text: &str, max_chars: usize) -> String {
    let line = text
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("");
    truncate_chars(line, max_chars)
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    let mut chars = text.chars();
    let prefix: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{prefix}…")
    } else {
        prefix
    }
}
