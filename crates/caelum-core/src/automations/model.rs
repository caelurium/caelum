//! Public automation definitions and the durable run shapes shared with the UI.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::schedule::CronSchedule;

pub const MAX_AUTOMATIONS_PER_PROJECT: usize = 100;
pub const MAX_RUNS_PER_DEFINITION: usize = 100;
pub const MAX_TERMINAL_RUNS: usize = 200;
pub const MAX_EVENT_LEDGER: usize = 2_048;
pub const MAX_NAME_BYTES: usize = 200;
pub const MAX_PROMPT_BYTES: usize = 256 * 1024;
pub const MAX_CONTEXT_BYTES: usize = 64 * 1024;
pub const MAX_DETAIL_BYTES: usize = 16 * 1024;
pub const MAX_MODEL_BYTES: usize = 200;
pub const MAX_EFFORT_BYTES: usize = 64;

/// Provider used for one automation run.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AutomationProvider {
    #[default]
    Codex,
    OpenCode,
    Antigravity,
}

impl AutomationProvider {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Codex => "codex",
            Self::OpenCode => "opencode",
            Self::Antigravity => "antigravity",
        }
    }
}

/// Where a run gets its isolated checkout.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExecutionTarget {
    #[default]
    LocalWorktree,
    FreshVm,
}

impl ExecutionTarget {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::LocalWorktree => "local_worktree",
            Self::FreshVm => "fresh_vm",
        }
    }
}

/// Permission bound requested for an unattended run.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Policy {
    #[default]
    ReadOnly,
    WorktreeWrite,
}

pub use super::schedule::CronError;

/// What causes an automation to launch.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Trigger {
    Manual,
    Cron(String),
    CheckFailure,
    ReviewComment,
    IssueLabeled(String),
}

impl Trigger {
    pub fn is_event(&self) -> bool {
        matches!(
            self,
            Self::CheckFailure | Self::ReviewComment | Self::IssueLabeled(_)
        )
    }

    pub fn label(&self) -> String {
        match self {
            Self::Manual => "Manual".into(),
            Self::Cron(schedule) => format!("Cron {schedule}"),
            Self::CheckFailure => "Check failure".into(),
            Self::ReviewComment => "Review comment".into(),
            Self::IssueLabeled(label) => format!("Issue labeled {label}"),
        }
    }
}

/// A saved automation. New fields default to Codex on a local worktree so
/// older persisted definitions remain readable.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutomationSpec {
    pub name: String,
    pub prompt: String,
    pub trigger: Trigger,
    #[serde(default)]
    pub policy: Policy,
    #[serde(default)]
    pub provider: AutomationProvider,
    #[serde(default)]
    pub target: ExecutionTarget,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub effort: Option<String>,
}

impl AutomationSpec {
    /// Check a draft with the same rules as the store, without saving it.
    pub fn validate(&self) -> Result<(), String> {
        validate_spec(self)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AutomationView {
    pub project: String,
    pub id: String,
    pub spec: AutomationSpec,
    pub paused: bool,
    pub next_due_ms: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunView {
    pub project: String,
    pub definition_id: String,
    pub timestamp_ms: i64,
    pub read: bool,
    pub archived: bool,
    pub id: String,
    pub name: String,
    pub status: String,
    pub detail: String,
    pub checkout: Option<PathBuf>,
    pub session_id: Option<String>,
    pub terminal: bool,
    pub provider: AutomationProvider,
    pub target: ExecutionTarget,
    pub model: Option<String>,
    pub effort: Option<String>,
}

#[derive(Clone, Debug)]
pub(crate) struct Definition {
    pub id: String,
    pub project: String,
    pub spec: AutomationSpec,
    pub paused: bool,
    pub next_due_ms: Option<i64>,
    pub cursor_ms: Option<i64>,
    pub cursor_initialized: bool,
    pub event_floor_ms: Option<i64>,
    pub updated_ms: i64,
    pub last_error: Option<String>,
}

impl Definition {
    pub fn view(&self) -> AutomationView {
        AutomationView {
            project: self.project.clone(),
            id: self.id.clone(),
            spec: self.spec.clone(),
            paused: self.paused,
            next_due_ms: self.next_due_ms,
        }
    }
}

/// A trigger event with a stable key for deduplication across polls and restarts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Occurrence {
    pub key: String,
    pub at_ms: i64,
    pub context: String,
    pub repository: Option<String>,
    pub pull_request: Option<u64>,
    pub base_oid: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Run {
    pub read: bool,
    pub archived: bool,
    pub id: String,
    pub definition_id: String,
    pub project: String,
    pub name: String,
    pub prompt: String,
    pub policy: Policy,
    pub provider: AutomationProvider,
    pub target: ExecutionTarget,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub repository: Option<String>,
    pub pull_request: Option<u64>,
    pub trigger: String,
    pub event_key: Option<String>,
    pub base_oid: Option<String>,
    pub status: String,
    pub detail: String,
    pub checkout: Option<PathBuf>,
    pub session_id: Option<String>,
    pub terminal: bool,
    pub manual: bool,
    pub created_ms: i64,
    pub started_ms: Option<i64>,
    pub finished_ms: Option<i64>,
}

impl Run {
    pub fn view(&self) -> RunView {
        RunView {
            project: self.project.clone(),
            definition_id: self.definition_id.clone(),
            timestamp_ms: self.finished_ms.unwrap_or(self.created_ms),
            read: self.read,
            archived: self.archived,
            id: self.id.clone(),
            name: self.name.clone(),
            status: self.status.clone(),
            detail: self.detail.clone(),
            checkout: self.checkout.clone(),
            session_id: self.session_id.clone(),
            terminal: self.terminal,
            provider: self.provider,
            target: self.target,
            model: self.model.clone(),
            effort: self.effort.clone(),
        }
    }
}

pub(crate) const STATUS_QUEUED: &str = "queued";
pub(crate) const STATUS_RUNNING: &str = "running";
pub(crate) const STATUS_SUCCEEDED: &str = "succeeded";
pub(crate) const STATUS_FAILED: &str = "failed";

pub(crate) fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis().min(i64::MAX as u128) as i64)
        .unwrap_or(0)
}

pub(crate) fn project_key(project: &Path) -> String {
    let resolved = project.canonicalize().unwrap_or_else(|_| {
        if project.is_absolute() {
            project.to_path_buf()
        } else {
            std::env::current_dir().unwrap_or_default().join(project)
        }
    });
    resolved.to_string_lossy().into_owned()
}

fn validate_choice(
    value: Option<&str>,
    label: &str,
    limit: usize,
    allow_path: bool,
) -> Result<(), String> {
    let Some(value) = value else {
        return Ok(());
    };
    if value.trim().is_empty() {
        return Err(format!("{label} cannot be blank."));
    }
    if value.len() > limit {
        return Err(format!("{label} must be at most {limit} bytes."));
    }
    if !value.bytes().all(|byte| {
        byte.is_ascii_alphanumeric()
            || matches!(byte, b'-' | b'_' | b'.' | b'+')
            || (allow_path && matches!(byte, b'/' | b':' | b'@'))
    }) {
        return Err(format!(
            "{label} may only use ASCII letters, digits, '-', '_', '.'{}.",
            if allow_path {
                ", '+', '/', ':' or '@'"
            } else {
                " or '+'"
            }
        ));
    }
    Ok(())
}

pub(crate) fn validate_spec(spec: &AutomationSpec) -> Result<(), String> {
    let name = spec.name.trim();
    if name.is_empty() {
        return Err("Automation name cannot be empty.".into());
    }
    if name.len() > MAX_NAME_BYTES {
        return Err(format!(
            "Automation name must be at most {MAX_NAME_BYTES} bytes."
        ));
    }
    if spec.prompt.trim().is_empty() {
        return Err("Automation prompt cannot be empty.".into());
    }
    if spec.prompt.len() > MAX_PROMPT_BYTES {
        return Err(format!(
            "Automation prompt must be at most {MAX_PROMPT_BYTES} bytes."
        ));
    }
    validate_choice(spec.model.as_deref(), "Model", MAX_MODEL_BYTES, true)?;
    validate_choice(
        spec.effort.as_deref(),
        "Reasoning effort",
        MAX_EFFORT_BYTES,
        false,
    )?;
    match &spec.trigger {
        Trigger::Cron(value) => {
            let schedule = CronSchedule::parse(value)?;
            if schedule.next_after_ms(now_ms()).is_none() {
                return Err("Cron schedule has no future occurrence.".into());
            }
        }
        Trigger::IssueLabeled(label) if label.trim().is_empty() => {
            return Err("Issue label cannot be empty.".into());
        }
        Trigger::IssueLabeled(label) if label.len() > MAX_NAME_BYTES => {
            return Err(format!(
                "Issue label must be at most {MAX_NAME_BYTES} bytes."
            ));
        }
        _ => {}
    }
    Ok(())
}

pub(crate) fn bounded(value: &str, limit: usize) -> String {
    const ELLIPSIS: &str = "…";
    if value.len() <= limit {
        return value.to_owned();
    }
    let mut cut = limit.saturating_sub(ELLIPSIS.len());
    while cut > 0 && !value.is_char_boundary(cut) {
        cut -= 1;
    }
    format!("{}{ELLIPSIS}", &value[..cut])
}

pub(crate) fn prompt_with_context(
    prompt: &str,
    context: &str,
    name: &str,
    trigger: &Trigger,
    project: &str,
) -> String {
    let context = bounded(context.trim(), MAX_CONTEXT_BYTES);
    let trigger_label = trigger.label();
    let placeholders = [
        ("{{automation}}", name),
        ("{{trigger}}", trigger_label.as_str()),
        ("{{project}}", project),
        ("{{event}}", context.as_str()),
        ("{{event_context}}", context.as_str()),
    ];
    // Scan only the template. A review comment can itself quote placeholders.
    let mut rendered = String::with_capacity(prompt.len());
    let mut rest = prompt;
    while let Some(start) = rest.find("{{") {
        rendered.push_str(&rest[..start]);
        rest = &rest[start..];
        let (key, value) = placeholders
            .iter()
            .copied()
            .find(|(key, _)| rest.starts_with(key))
            .unwrap_or(("{", "{"));
        rendered.push_str(value);
        if rendered.len() > MAX_PROMPT_BYTES {
            return bounded(&rendered, MAX_PROMPT_BYTES);
        }
        rest = &rest[key.len()..];
    }
    rendered.push_str(rest);
    if !context.is_empty() && !prompt.contains("{{event}}") && !prompt.contains("{{event_context}}")
    {
        rendered.push_str("\n\nAutomation event context:\n");
        rendered.push_str(&context);
    }
    bounded(&rendered, MAX_PROMPT_BYTES)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_provider_and_target_are_local_codex() {
        let spec: AutomationSpec = serde_json::from_str(
            r#"{"name":"daily","prompt":"check","trigger":{"cron":"0 9 * * *"}}"#,
        )
        .unwrap();

        assert_eq!(spec.provider, AutomationProvider::Codex);
        assert_eq!(spec.target, ExecutionTarget::LocalWorktree);
        assert_eq!(spec.policy, Policy::ReadOnly);
    }

    #[test]
    fn validation_rejects_impossible_cron_and_empty_fields() {
        let mut spec = AutomationSpec {
            name: "audit".into(),
            prompt: "check".into(),
            trigger: Trigger::Cron("0 0 31 2 *".into()),
            policy: Policy::ReadOnly,
            provider: AutomationProvider::Codex,
            target: ExecutionTarget::LocalWorktree,
            model: None,
            effort: None,
        };

        assert!(validate_spec(&spec).is_err());
        spec.trigger = Trigger::Manual;
        spec.prompt.clear();
        assert!(validate_spec(&spec).is_err());
        spec.prompt = "check".into();
        spec.name.clear();
        assert!(validate_spec(&spec).is_err());
    }

    #[test]
    fn context_is_appended_and_bounded() {
        let trigger = Trigger::Manual;
        let prompt = prompt_with_context(
            "base",
            &"x".repeat(MAX_CONTEXT_BYTES + 10),
            "audit",
            &trigger,
            "/repo",
        );

        assert!(prompt.starts_with("base\n\nAutomation event context:\n"));
        assert!(
            prompt.len() <= "base\n\nAutomation event context:\n".len() + MAX_CONTEXT_BYTES + 4
        );
    }

    #[test]
    fn placeholders_render_bounded_context_without_duplication() {
        let trigger = Trigger::CheckFailure;
        let prompt = prompt_with_context(
            "{{automation}} from {{trigger}} in {{project}}: {{event}}",
            "check failed",
            "audit",
            &trigger,
            "/repo",
        );

        assert_eq!(prompt, "audit from Check failure in /repo: check failed");
    }

    #[test]
    fn placeholder_values_are_literal_and_only_the_template_selects_event_placement() {
        let prompt = prompt_with_context(
            "{{automation}}: {{event}} / {{event_context}} / {{unknown}}",
            "review {{event_context}}",
            "audit {{trigger}}",
            &Trigger::ReviewComment,
            "/repo",
        );
        assert_eq!(
            prompt,
            "audit {{trigger}}: review {{event_context}} / review {{event_context}} / {{unknown}}"
        );

        let prompt = prompt_with_context(
            "Check {{project}}",
            "new comment",
            "audit",
            &Trigger::ReviewComment,
            "/repo/{{event}}",
        );
        assert_eq!(
            prompt,
            "Check /repo/{{event}}\n\nAutomation event context:\nnew comment"
        );
    }

    #[test]
    fn repeated_event_placeholders_respect_the_prompt_byte_limit() {
        let context = "é".repeat(MAX_CONTEXT_BYTES / 2);
        let prompt = prompt_with_context(
            &"{{event}}".repeat(10),
            &context,
            "audit",
            &Trigger::ReviewComment,
            "/repo",
        );
        assert_eq!(prompt, bounded(&context.repeat(10), MAX_PROMPT_BYTES));
    }

    #[test]
    fn model_and_effort_reject_unsafe_values() {
        let trigger = Trigger::Manual;
        let mut spec = AutomationSpec {
            name: "audit".into(),
            prompt: "check".into(),
            trigger,
            policy: Policy::ReadOnly,
            provider: AutomationProvider::OpenCode,
            target: ExecutionTarget::LocalWorktree,
            model: Some("provider/model".into()),
            effort: Some("high".into()),
        };
        assert!(validate_spec(&spec).is_ok());
        spec.model = Some("bad model".into());
        assert!(validate_spec(&spec).is_err());
        spec.model = Some("provider/model".into());
        spec.effort = Some("high; rm -rf".into());
        assert!(validate_spec(&spec).is_err());
    }
}
