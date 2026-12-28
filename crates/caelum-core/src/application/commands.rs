use super::Provider;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum CodexCommand {
    Compact,
    Review(String),
}

impl CodexCommand {
    pub(crate) fn catalog() -> Vec<caelum_protocol::OpenCodeCommandInfo> {
        [
            ("compact", "Compact conversation context"),
            (
                "review",
                "Review uncommitted changes or give review instructions",
            ),
        ]
        .into_iter()
        .map(|(name, description)| caelum_protocol::OpenCodeCommandInfo {
            name: name.into(),
            description: Some(description.into()),
        })
        .collect()
    }

    pub(super) fn parse(command: &str) -> Result<Self, String> {
        let (name, args) = command
            .split_once(char::is_whitespace)
            .unwrap_or((command, ""));
        match name {
            "compact" if args.trim().is_empty() => Ok(Self::Compact),
            "compact" => Err("/compact does not take arguments.".into()),
            "review" => Ok(Self::Review(args.trim().to_owned())),
            _ => Err(format!("Unknown command /{name}")),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LocalCommand {
    New,
    Fork,
    Edit,
    Export,
    Handoff,
    Rename,
    Rewind,
    Checkpoints,
    Sessions,
    Models,
    Variants,
    Effort,
    Timeline,
    Files,
    Changes,
    Settings,
    Usage,
    Stats,
    SideQuestion,
}

pub const COMMANDS: &[(&str, &str, LocalCommand)] = &[
    ("new", "Start a new session", LocalCommand::New),
    (
        "sessions",
        "Browse earlier provider sessions",
        LocalCommand::Sessions,
    ),
    (
        "models",
        "Choose a model for this session",
        LocalCommand::Models,
    ),
    (
        "variants",
        "Choose a model effort variant",
        LocalCommand::Variants,
    ),
    (
        "effort",
        "Set the model effort for the next message",
        LocalCommand::Effort,
    ),
    ("timeline", "Find a prompt or reply", LocalCommand::Timeline),
    ("files", "Browse project files", LocalCommand::Files),
    ("changes", "Review local changes", LocalCommand::Changes),
    ("settings", "Open Settings", LocalCommand::Settings),
    ("usage", "View subscription allowances", LocalCommand::Usage),
    (
        "stats",
        "View tokens, cost and activity",
        LocalCommand::Stats,
    ),
    (
        "btw",
        "Ask an independent side question",
        LocalCommand::SideQuestion,
    ),
    (
        "fork",
        "Branch this conversation at a chosen turn",
        LocalCommand::Fork,
    ),
    (
        "rename",
        "Set a persistent session title",
        LocalCommand::Rename,
    ),
    (
        "edit",
        "Edit an earlier prompt in a new branch",
        LocalCommand::Edit,
    ),
    (
        "rewind",
        "Preview a checkpoint before rewinding",
        LocalCommand::Rewind,
    ),
    (
        "checkpoints",
        "Inspect and restore pre-turn Git checkpoints",
        LocalCommand::Checkpoints,
    ),
    (
        "export",
        "Save full provider history as Markdown or JSON",
        LocalCommand::Export,
    ),
    (
        "handoff",
        "Review context for a new session",
        LocalCommand::Handoff,
    ),
];

impl LocalCommand {
    pub fn workspace_command(self) -> bool {
        matches!(
            self,
            Self::Models | Self::Files | Self::Changes | Self::Settings | Self::Stats
        )
    }

    pub fn available(self, provider: Provider) -> bool {
        match self {
            Self::Usage => matches!(
                provider,
                Provider::Codex | Provider::OpenCode | Provider::Antigravity
            ),
            _ => true,
        }
    }
    pub fn parse(input: &str, provider: Provider) -> Result<Option<(Self, &str)>, String> {
        let Some(input) = input.trim().strip_prefix('/') else {
            return Ok(None);
        };
        let (name, args) = input.split_once(char::is_whitespace).unwrap_or((input, ""));
        let name = if name == "ask" { "btw" } else { name };
        let Some((_, _, command)) = COMMANDS.iter().find(|(n, _, _)| *n == name) else {
            return Ok(None);
        };
        if !command.available(provider) {
            return Err(format!(
                "/{name} is not available with {}.",
                provider.name()
            ));
        }
        if !matches!(
            *command,
            Self::SideQuestion | Self::Effort | Self::Rename | Self::Export
        ) && !args.trim().is_empty()
        {
            return Err(format!("/{name} does not take arguments."));
        }
        Ok(Some((*command, args.trim())))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn models_command_opens_the_picker_for_both_providers() {
        for provider in [Provider::Codex, Provider::OpenCode] {
            assert_eq!(
                LocalCommand::parse("/models", provider),
                Ok(Some((LocalCommand::Models, "")))
            );
            assert!(LocalCommand::parse("/models fast", provider).is_err());
        }
    }

    #[test]
    fn sessions_command_browses_both_provider_histories_without_arguments() {
        for provider in [Provider::Codex, Provider::OpenCode] {
            assert_eq!(
                LocalCommand::parse("/sessions", provider),
                Ok(Some((LocalCommand::Sessions, "")))
            );
            assert!(LocalCommand::parse("/sessions archived", provider).is_err());
        }
    }

    #[test]
    fn variants_and_effort_commands_are_available_for_both_providers() {
        for provider in [Provider::Codex, Provider::OpenCode] {
            assert_eq!(
                LocalCommand::parse("/variants", provider),
                Ok(Some((LocalCommand::Variants, "")))
            );
            assert_eq!(
                LocalCommand::parse("/effort", provider),
                Ok(Some((LocalCommand::Effort, "")))
            );
            assert_eq!(
                LocalCommand::parse("/effort xhigh", provider),
                Ok(Some((LocalCommand::Effort, "xhigh")))
            );
            assert!(LocalCommand::parse("/variants xhigh", provider).is_err());
        }
    }

    #[test]
    fn usage_command_is_available_for_all_providers_without_arguments() {
        for provider in Provider::ALL {
            assert!(LocalCommand::Usage.available(provider));
            assert_eq!(
                LocalCommand::parse("/usage", provider),
                Ok(Some((LocalCommand::Usage, "")))
            );
            assert!(LocalCommand::parse("/usage extra", provider).is_err());
        }
    }
}
