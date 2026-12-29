use super::{tool_hint, tool_label};
use crate::application::{EntryKind, Session};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActivityKind {
    Working,
    Thinking,
    Responding,
    Tool,
    Retrying,
    Input,
    Background,
    Stopping,
}

pub struct Activity {
    pub kind: ActivityKind,
    pub label: String,
    /// Short verb for a session row, when the full label needs more space.
    pub compact: Option<&'static str>,
}

/// Activity belongs to a session, not to the most recently painted output chunk.
pub fn activity(session: &Session, needs_input: bool) -> Option<Activity> {
    if session.disconnected {
        return None;
    }
    let mut compact = None;
    let (kind, label) = if session.stopping() {
        (ActivityKind::Stopping, "Stopping…".into())
    } else if needs_input {
        (ActivityKind::Input, "Waiting for input".into())
    } else if session.submitting() {
        (ActivityKind::Working, "Working…".into())
    } else if session.conversation.working() {
        if session.conversation.retrying() {
            (ActivityKind::Retrying, "Retrying…".into())
        } else if let Some(entry) = session.conversation.foreground_entry() {
            match entry.kind() {
                EntryKind::Reasoning => (ActivityKind::Thinking, "Thinking…".into()),
                EntryKind::Assistant => {
                    compact = Some("Replying…");
                    (ActivityKind::Responding, "Responding…".into())
                }
                EntryKind::Tool => {
                    let name = tool_label(entry);
                    compact = Some(match name {
                        "Run" | "Code" => "Running…",
                        "Patch" => "Editing…",
                        "Read" => "Reading…",
                        "Search" => "Searching…",
                        "Fetch" => "Fetching…",
                        "Plan" => "Planning…",
                        "MCP" => "Calling…",
                        _ => "Using tool…",
                    });
                    let label = match (entry.name.as_str(), name) {
                        ("commandExecution" | "mcpToolCall" | "imageView" | "webSearch", _)
                        | (_, "Fetch") => {
                            let input = tool_hint::preview_input(entry);
                            let mut action = tool_hint::entry_action(
                                entry,
                                input.as_ref(),
                                &session.scope.project,
                            );
                            action.truncate(action.trim_end_matches('…').len());
                            action.push('…');
                            action
                        }
                        (_, "Run") => "Running a command…".into(),
                        (_, "Code") => "Running code…".into(),
                        (_, "Plan") => "Planning…".into(),
                        _ => format!("{name}…"),
                    };
                    (ActivityKind::Tool, label)
                }
                EntryKind::Compaction => {
                    compact = Some("Compacting…");
                    (ActivityKind::Working, "Compacting context…".into())
                }
                _ => (ActivityKind::Working, "Working…".into()),
            }
        } else if !session.shells.is_empty() {
            (
                ActivityKind::Background,
                "Waiting for background commands".into(),
            )
        } else {
            (ActivityKind::Working, "Working…".into())
        }
    } else if !session.shells.is_empty() {
        (
            ActivityKind::Background,
            "Waiting for background commands".into(),
        )
    } else {
        return None;
    };
    if kind == ActivityKind::Background {
        compact = Some("Waiting on commands");
    }
    Some(Activity {
        kind,
        label,
        compact,
    })
}
