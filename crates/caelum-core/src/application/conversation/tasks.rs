use serde_json::Value;

use super::{Conversation, Entry, EntryKind};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskStepStatus {
    Pending,
    InProgress,
    Done,
    Skipped,
    Failed,
}

impl TaskStepStatus {
    pub fn is_terminal(self) -> bool {
        matches!(self, Self::Done | Self::Skipped | Self::Failed)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Pending => "Pending",
            Self::InProgress => "In progress",
            Self::Done => "Done",
            Self::Skipped => "Skipped",
            Self::Failed => "Failed",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskStep {
    pub id: String,
    pub title: String,
    pub status: TaskStepStatus,
    pub started_at: Option<u64>,
    pub ended_at: Option<u64>,
}

impl TaskStep {
    /// Returns elapsed duration in milliseconds for an active or completed step.
    pub fn elapsed_ms(&self, now: u64, active: bool) -> Option<u64> {
        let start = self.started_at?;
        if let Some(end) = self.ended_at {
            Some(end.saturating_sub(start))
        } else if active && self.status == TaskStepStatus::InProgress {
            Some(now.saturating_sub(start))
        } else {
            None
        }
    }
}

/// Provider-independent multi-step plan and todo state owned by a session conversation.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TaskRail {
    pub steps: Vec<TaskStep>,
    pub updated_at: u64,
    pub dismissed_at: Option<u64>,
}

impl TaskRail {
    pub fn is_empty(&self) -> bool {
        self.steps.is_empty()
    }

    pub fn is_visible(&self) -> bool {
        !self.steps.is_empty() && self.dismissed_at.is_none()
    }

    pub fn done_count(&self) -> usize {
        self.steps
            .iter()
            .filter(|s| s.status == TaskStepStatus::Done)
            .count()
    }

    pub fn total_count(&self) -> usize {
        self.steps.len()
    }

    pub fn all_finished(&self) -> bool {
        !self.steps.is_empty() && self.steps.iter().all(|s| s.status.is_terminal())
    }

    pub fn has_running_step(&self) -> bool {
        self.steps
            .iter()
            .any(|s| s.status == TaskStepStatus::InProgress)
    }

    pub fn active_step(&self) -> Option<&TaskStep> {
        self.steps
            .iter()
            .find(|s| s.status == TaskStepStatus::InProgress)
            .or_else(|| {
                self.steps
                    .iter()
                    .find(|s| s.status == TaskStepStatus::Pending)
            })
    }

    pub fn dismiss(&mut self, at: u64) {
        self.dismissed_at = Some(at);
    }

    pub fn steering_skip_prompt(step: &TaskStep) -> String {
        format!(
            "Skip the planned step \"{}\" and continue with the remaining steps.",
            step.title.trim()
        )
    }

    pub fn steering_note_prompt(step: &TaskStep, note: &str) -> String {
        format!(
            "For the upcoming planned step \"{}\": {}",
            step.title.trim(),
            note.trim()
        )
    }

    /// Replaces the current step list while preserving transition timestamps for matching steps.
    pub fn replace_steps(
        &mut self,
        incoming: Vec<(Option<String>, String, TaskStepStatus)>,
        at: u64,
    ) {
        self.replace_steps_at(incoming, Some(at));
    }

    fn replace_steps_at(
        &mut self,
        incoming: Vec<(Option<String>, String, TaskStepStatus)>,
        at: Option<u64>,
    ) {
        let at = at.filter(|&at| at != 0);
        let mut next = Vec::with_capacity(incoming.len());
        let mut changed = incoming.len() != self.steps.len();

        for (index, (explicit_id, raw_title, status)) in incoming.into_iter().enumerate() {
            let title = raw_title.trim().to_owned();
            if title.is_empty() {
                continue;
            }
            let id = explicit_id
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| format!("step-{}", index + 1));

            let prev = self
                .steps
                .iter()
                .find(|s| s.id == id || s.title.eq_ignore_ascii_case(&title));

            if prev.is_none_or(|p| p.title != title || p.status != status) {
                changed = true;
            }

            let started_at = prev.and_then(|s| s.started_at);
            let ended_at = prev.and_then(|s| s.ended_at);
            let (started_at, ended_at) = match status {
                TaskStepStatus::Pending => (started_at, None),
                TaskStepStatus::InProgress => {
                    let end = prev
                        .filter(|s| at.is_none() && s.status == status)
                        .and_then(|s| s.ended_at);
                    (started_at.or(at), end)
                }
                TaskStepStatus::Done | TaskStepStatus::Skipped | TaskStepStatus::Failed => {
                    let end = if prev.is_some_and(|s| s.status.is_terminal()) {
                        ended_at.or(at)
                    } else {
                        at.or(ended_at)
                    };
                    (started_at, end)
                }
            };

            next.push(TaskStep {
                id,
                title,
                status,
                started_at,
                ended_at,
            });
        }

        if next.is_empty() {
            return;
        }
        if changed {
            self.dismissed_at = None;
            if let Some(at) = at {
                self.updated_at = at;
            }
        }
        self.steps = next;
    }

    pub(super) fn settle(&mut self, at: u64) {
        for step in &mut self.steps {
            if step.status == TaskStepStatus::InProgress && step.ended_at.is_none() {
                step.ended_at = Some(at);
            }
        }
    }
}

impl Conversation {
    pub(super) fn apply_task_entry(&mut self, entry: &Entry, at: Option<u64>) {
        if entry.kind() != EntryKind::Tool {
            return;
        }
        let name = entry.name.trim().to_ascii_lowercase();
        let is_plan_tool = matches!(
            name.as_str(),
            "plan"
                | "update_plan"
                | "update_steps"
                | "todowrite"
                | "todo_write"
                | "write_todos"
                | "todos"
        );
        if !is_plan_tool {
            return;
        }
        if let Ok(parsed) = serde_json::from_str::<Value>(&entry.input) {
            let candidates = [
                &parsed["steps"],
                &parsed["plan"],
                &parsed["todos"],
                &parsed["entries"],
                &parsed,
            ];
            for candidate in candidates {
                let items = parse_plan_array(candidate);
                if !items.is_empty() {
                    self.apply_steps(items, at);
                    return;
                }
            }
        }
        self.apply_steps(parse_checklist_text(&entry.output), at);
    }

    pub(super) fn apply_plan_value(&mut self, value: &Value, at: u64) {
        self.apply_steps(parse_plan_array(value), Some(at));
    }

    fn apply_steps(
        &mut self,
        items: Vec<(Option<String>, String, TaskStepStatus)>,
        at: Option<u64>,
    ) {
        if !items.is_empty() {
            self.tasks.replace_steps_at(items, at);
            self.task_revision += 1;
        }
    }
}

fn parse_plan_array(value: &Value) -> Vec<(Option<String>, String, TaskStepStatus)> {
    let Some(array) = value.as_array() else {
        return Vec::new();
    };
    array
        .iter()
        .filter_map(|item| {
            let title = item["title"]
                .as_str()
                .or(item["step"].as_str())
                .or(item["content"].as_str())
                .or(item["description"].as_str())
                .or(item["text"].as_str())?
                .trim();
            if title.is_empty() {
                return None;
            }
            let id = item["id"].as_str().map(str::to_owned);
            let status = parse_status(item["status"].as_str().unwrap_or("pending"));
            Some((id, title.to_owned(), status))
        })
        .collect()
}

fn parse_checklist_text(text: &str) -> Vec<(Option<String>, String, TaskStepStatus)> {
    text.lines()
        .filter_map(|line| {
            let trimmed = line.trim().trim_start_matches('-').trim();
            let (status, rest) = if let Some(rest) = trimmed
                .strip_prefix("[x]")
                .or_else(|| trimmed.strip_prefix("[X]"))
            {
                (TaskStepStatus::Done, rest)
            } else if let Some(rest) = trimmed
                .strip_prefix("[-]")
                .or_else(|| trimmed.strip_prefix("[*]"))
            {
                (TaskStepStatus::InProgress, rest)
            } else if let Some(rest) = trimmed.strip_prefix("[~]") {
                (TaskStepStatus::Skipped, rest)
            } else if let Some(rest) = trimmed.strip_prefix("[!]") {
                (TaskStepStatus::Failed, rest)
            } else {
                (TaskStepStatus::Pending, trimmed.strip_prefix("[ ]")?)
            };
            let title = rest.trim();
            (!title.is_empty()).then(|| (None, title.to_owned(), status))
        })
        .collect()
}

fn parse_status(raw: &str) -> TaskStepStatus {
    match raw.trim().to_ascii_lowercase().as_str() {
        "in_progress" | "inprogress" | "in-progress" | "running" | "active" => {
            TaskStepStatus::InProgress
        }
        "done" | "completed" | "complete" | "finished" | "success" => TaskStepStatus::Done,
        "skipped" | "cancelled" | "canceled" => TaskStepStatus::Skipped,
        "failed" | "error" => TaskStepStatus::Failed,
        _ => TaskStepStatus::Pending,
    }
}
