//! Automation form ownership and fail-closed availability checks.
use caelum_core::{
    automations::{
        AutomationProvider, AutomationSpec, AutomationView, ExecutionTarget, Policy, Trigger,
    },
    remote::Connection,
};
use rune::TextEdit;

use crate::live::Live;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum TriggerKind {
    Manual,
    Cron,
    CheckFailure,
    ReviewComment,
    IssueLabeled,
}

impl TriggerKind {
    pub const ALL: [Self; 5] = [
        Self::Manual,
        Self::Cron,
        Self::CheckFailure,
        Self::ReviewComment,
        Self::IssueLabeled,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Manual => "Manual",
            Self::Cron => "Cron schedule",
            Self::CheckFailure => "Check failure",
            Self::ReviewComment => "Review comment",
            Self::IssueLabeled => "Issue label",
        }
    }

    pub fn detail(self) -> &'static str {
        match self {
            Self::Manual => "Runs only when you choose Run now.",
            Self::Cron => "Runs on a recurring five-field UTC schedule.",
            Self::CheckFailure => "Runs when a CI check fails on one of your pull requests.",
            Self::ReviewComment => "Runs when a new review comment arrives on a pull request.",
            Self::IssueLabeled => "Runs when a new issue receives the label below.",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PolicyChoice {
    ReadOnly,
    WorktreeWrite,
}

impl PolicyChoice {
    pub fn label(self) -> &'static str {
        match self {
            Self::ReadOnly => "Read only",
            Self::WorktreeWrite => "Write worktree",
        }
    }

    pub fn detail(self) -> &'static str {
        match self {
            Self::ReadOnly => "Inspect files without changing the checkout.",
            Self::WorktreeWrite => "Edit only the run's isolated checkout.",
        }
    }

    fn policy(self) -> Policy {
        match self {
            Self::ReadOnly => Policy::ReadOnly,
            Self::WorktreeWrite => Policy::WorktreeWrite,
        }
    }

    fn from_policy(policy: &Policy) -> Self {
        match policy {
            Policy::ReadOnly => Self::ReadOnly,
            Policy::WorktreeWrite => Self::WorktreeWrite,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Menu {
    Trigger,
    Provider,
    Target,
    Policy,
}

pub struct Editor {
    pub id: Option<String>,
    pub name: TextEdit,
    pub prompt: TextEdit,
    pub trigger: TriggerKind,
    pub cron: TextEdit,
    pub label: TextEdit,
    pub provider: AutomationProvider,
    pub target: ExecutionTarget,
    pub policy: PolicyChoice,
    pub model: TextEdit,
    pub effort: TextEdit,
}

impl Editor {
    pub fn new() -> Self {
        let mut name = TextEdit::new("");
        name.focused = true;
        Self {
            id: None,
            name,
            prompt: TextEdit::new(""),
            trigger: TriggerKind::Manual,
            cron: TextEdit::new(""),
            label: TextEdit::new(""),
            provider: AutomationProvider::Codex,
            target: ExecutionTarget::LocalWorktree,
            policy: PolicyChoice::ReadOnly,
            model: TextEdit::new(""),
            effort: TextEdit::new(""),
        }
    }

    pub fn from_view(view: &AutomationView) -> Self {
        let (trigger, cron, label) = match &view.spec.trigger {
            Trigger::Manual => (TriggerKind::Manual, "", ""),
            Trigger::Cron(value) => (TriggerKind::Cron, value.as_str(), ""),
            Trigger::CheckFailure => (TriggerKind::CheckFailure, "", ""),
            Trigger::ReviewComment => (TriggerKind::ReviewComment, "", ""),
            Trigger::IssueLabeled(value) => (TriggerKind::IssueLabeled, "", value.as_str()),
        };
        let mut prompt = TextEdit::new(&view.spec.prompt);
        prompt.focused = true;
        Self {
            id: Some(view.id.clone()),
            name: TextEdit::new(&view.spec.name),
            prompt,
            trigger,
            cron: TextEdit::new(cron),
            label: TextEdit::new(label),
            provider: view.spec.provider,
            target: view.spec.target,
            policy: PolicyChoice::from_policy(&view.spec.policy),
            model: TextEdit::new(view.spec.model.as_deref().unwrap_or("")),
            effort: TextEdit::new(view.spec.effort.as_deref().unwrap_or("")),
        }
    }

    pub fn spec(&self) -> AutomationSpec {
        let trigger = match self.trigger {
            TriggerKind::Manual => Trigger::Manual,
            TriggerKind::Cron => Trigger::Cron(self.cron.text.trim().to_owned()),
            TriggerKind::CheckFailure => Trigger::CheckFailure,
            TriggerKind::ReviewComment => Trigger::ReviewComment,
            TriggerKind::IssueLabeled => Trigger::IssueLabeled(self.label.text.trim().to_owned()),
        };
        AutomationSpec {
            name: self.name.text.trim().to_owned(),
            prompt: self.prompt.text.trim().to_owned(),
            trigger,
            policy: self.policy.policy(),
            provider: self.provider,
            target: self.target,
            model: optional(&self.model.text),
            effort: optional(&self.effort.text),
        }
    }

    pub fn select_trigger(&mut self, kind: TriggerKind) {
        if kind == TriggerKind::Cron && self.cron.text.trim().is_empty() {
            self.cron.replace_text("0 9 * * 1-5");
        }
        self.trigger = kind;
    }
}

fn optional(value: &str) -> Option<String> {
    let value = value.trim();
    (!value.is_empty()).then(|| value.to_owned())
}

pub struct Barrier {
    pub message: String,
    pub danger: bool,
    pub validation: bool,
}

pub fn barrier(l: &Live, project: &str, editor: &Editor) -> Option<Barrier> {
    validation(editor).or_else(|| availability(l, project, editor))
}

fn validation(editor: &Editor) -> Option<Barrier> {
    let danger = |message: &str| {
        Some(Barrier {
            message: message.into(),
            danger: true,
            validation: true,
        })
    };
    if editor.name.text.trim().is_empty() {
        return danger("Give this automation a name.");
    }
    if editor.prompt.text.trim().is_empty() {
        return danger("Add the prompt this automation should run.");
    }
    match editor.trigger {
        TriggerKind::Cron if editor.cron.text.trim().is_empty() => {
            return danger("Add a five-field UTC cron schedule.");
        }
        TriggerKind::IssueLabeled if editor.label.text.trim().is_empty() => {
            return danger("Add the issue label that starts this automation.");
        }
        _ => {}
    }
    let model = editor.model.text.trim();
    let effort = editor.effort.text.trim();
    if editor.provider == AutomationProvider::OpenCode {
        if !effort.is_empty() && model.is_empty() {
            return danger("OpenCode reasoning effort requires a provider/model selection.");
        }
        if !model.is_empty() && !model.contains('/') {
            return danger("OpenCode model must use the provider/model form.");
        }
    }
    for (value, label, limit) in [(model, "Model", 200), (effort, "Reasoning effort", 64)] {
        if value.len() > limit {
            return danger(&format!("{label} must be at most {limit} bytes."));
        }
        if value.contains(['\n', '\r', '\t']) {
            return danger(&format!("{label} must be a single line."));
        }
    }
    None
}

fn availability(l: &Live, project: &str, editor: &Editor) -> Option<Barrier> {
    if l.automations.fixture {
        return None;
    }
    match editor.target {
        ExecutionTarget::LocalWorktree => {
            if l.app.services.installed_providers.is_none() {
                return Some(Barrier {
                    message: "Checking installed providers…".into(),
                    danger: false,
                    validation: false,
                });
            }
            let provider = super::application_provider(editor.provider);
            if l.app.available_providers(Some(project)).contains(&provider) {
                None
            } else {
                Some(Barrier {
                    message: format!(
                        "{} is not installed. Choose an installed provider or install {}.",
                        provider.name(),
                        provider.name()
                    ),
                    danger: true,
                    validation: false,
                })
            }
        }
        ExecutionTarget::FreshVm => {
            if l.app.remote.inventory.is_some() {
                return None;
            }
            Some(match &l.app.remote.connection {
                Connection::Loading(_) => Barrier {
                    message: "Checking your Boat account…".into(),
                    danger: false,
                    validation: false,
                },
                Connection::Failed(error) => Barrier {
                    message: format!("Boat connection failed: {error}"),
                    danger: true,
                    validation: false,
                },
                Connection::Idle | Connection::SignedOut => Barrier {
                    message: "Connect Boat in Settings → Remote machines to use a new VM.".into(),
                    danger: false,
                    validation: false,
                },
            })
        }
    }
}

pub fn provider_label(provider: AutomationProvider) -> &'static str {
    match provider {
        AutomationProvider::Codex => "Codex",
        AutomationProvider::OpenCode => "OpenCode",
        AutomationProvider::Antigravity => "Antigravity",
    }
}

pub fn target_label(target: ExecutionTarget) -> &'static str {
    match target {
        ExecutionTarget::LocalWorktree => "Local worktree",
        ExecutionTarget::FreshVm => "New VM for each run",
    }
}

pub fn provider_choices() -> [AutomationProvider; 3] {
    [
        AutomationProvider::Codex,
        AutomationProvider::OpenCode,
        AutomationProvider::Antigravity,
    ]
}
