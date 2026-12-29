//! Renderer-independent labels, outcomes and summaries for both live and restored work.
use super::{Entry, EntryKind};

mod activity;
#[cfg(test)]
mod codex_tests;
mod entry;
mod excerpt;
#[cfg(test)]
mod fetch_tests;
mod github;
mod markdown;
mod overlap;
mod patch;
mod progress;
#[cfg(test)]
mod progress_tests;
#[cfg(test)]
mod tests;
mod time;
mod tool;
mod tool_hint;
mod turn_context;
mod turn_summary;

pub use activity::{activity, Activity, ActivityKind};
pub use entry::{entry_duration, entry_outcome, entry_visible_in_mode, outcome, Outcome};
pub(in crate::application) use excerpt::message_head;
pub use excerpt::{
    excerpt, latest_assistant_message, latest_message, search_pattern, search_ranges,
};
pub use github::{Check, CheckSummary, MergeReadiness};
pub use markdown::{entry_text, entry_visible, markdown_media, media, visible_text, Media};
pub use overlap::{EditOverlap, EditOverlaps};
pub use progress::TurnPreview;
pub use time::{duration, now, relative, timestamp};
pub(super) use tool::tool_label;
pub use tool::{Tool, ToolCall, ToolResult};
pub use tool_hint::{command_action, is_web_fetch, running_step, tool_action, Fetch};
pub(crate) use tool_hint::{fetch_url, tool_detail, tool_diagnostic};
pub use turn_context::{completed_at, steering, turn_prompt, turn_start};
pub use turn_summary::{
    managed_turn_files, turn_files, turn_summary, TurnCheck, TurnFile, TurnSummary,
};
