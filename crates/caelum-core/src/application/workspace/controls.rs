use super::{Pending, Workspace};
use crate::application::{
    commands::CodexCommand, Command, ExportFormat, Provider, Reply, SessionKey,
};
use std::path::PathBuf;

#[derive(Default)]
pub(super) enum Status {
    #[default]
    Idle,
    Running(&'static str),
    Rewinding,
    Finished(String),
}

pub(super) enum Operation {
    Rename(String),
    Export(PathBuf),
}

pub(super) struct NativeCommand {
    pub(super) request: u64,
    pub(super) prompt: Option<String>,
}

impl super::Session {
    pub fn control_status(&self) -> Option<&str> {
        match &self.controls {
            Status::Idle => None,
            Status::Running(msg) => Some(msg),
            Status::Rewinding => Some("Rewinding conversation…"),
            Status::Finished(msg) => Some(msg),
        }
    }
    pub(super) fn rewinding(&self) -> bool {
        matches!(self.controls, Status::Rewinding)
    }
    pub(super) fn control_busy(&self) -> bool {
        matches!(self.controls, Status::Running(_) | Status::Rewinding)
    }
}

impl Workspace {
    pub fn commands_for(
        &self,
        index: usize,
    ) -> impl Iterator<Item = &caelum_protocol::OpenCodeCommandInfo> {
        let session = &self.sessions[index];
        session
            .acp_commands
            .as_ref()
            .or_else(|| self.provider_commands.get(&session.scope))
            .into_iter()
            .flatten()
            .filter(move |command| {
                // On an empty conversation agy can treat /compact as a literal prompt.
                command.name != "compact"
                    || session.scope.provider != Provider::Antigravity
                    || (session.remote_id.is_some()
                        && session.conversation.entries.iter().any(|entry| {
                            entry.previous_thread.is_none()
                                && entry.kind() == crate::application::EntryKind::User
                        }))
            })
    }

    pub(super) fn require_command(&self, index: usize, name: &str) -> Result<(), String> {
        let scope = &self.sessions[index].scope;
        if self.commands_for(index).any(|c| c.name == name) {
            Ok(())
        } else if self
            .pending
            .values()
            .any(|p| matches!(p, Pending::Commands(s) if s == scope))
        {
            Err("Commands are loading. Try again when discovery finishes.".into())
        } else {
            Err(format!("Unknown command /{name}"))
        }
    }

    pub fn supports_compaction(&self, index: usize) -> bool {
        self.sessions.get(index).is_some_and(|s| {
            s.remote_id.is_some()
                && (s.scope.provider == Provider::Codex
                    || self.commands_for(index).any(|c| c.name == "compact"))
        })
    }

    pub fn compact_session(&mut self, index: usize) -> bool {
        if !self.supports_compaction(index) {
            return false;
        }
        match self.sessions[index].scope.provider {
            Provider::Codex => self.run_codex_command(index, CodexCommand::Compact, None),
            // The context menu action is independent of the draft and attachments.
            Provider::Antigravity => self.send_raw(index, "/compact".into()),
            Provider::OpenCode => self.send(index, "/compact".into()),
        }
    }

    pub(super) fn run_codex_command(
        &mut self,
        index: usize,
        command: CodexCommand,
        prompt: Option<String>,
    ) -> bool {
        let session = &self.sessions[index];
        let Some(key) = session.key() else {
            self.sessions[index].error = Some("Start a Codex conversation first.".into());
            return false;
        };
        if !session.can_send() || session.commanding() || self.needs_input(session) {
            self.sessions[index].error = Some("Wait for the current turn to finish.".into());
            return false;
        }
        if prompt.is_some() && !session.attachments.is_empty() {
            self.sessions[index].error = Some("Codex commands do not accept attachments.".into());
            return false;
        }
        if self.block_pruned_turn(&key.scope.project) || !self.control_owner(index, &key) {
            return false;
        }
        let request = self.request(
            Command::RunCodexCommand(key, command),
            Pending::Control(index),
        );
        let session = &mut self.sessions[index];
        if prompt.is_some() {
            session.draft.clear();
        }
        session.native_command = Some(NativeCommand { request, prompt });
        true
    }

    pub(super) fn complete_native_command(
        &mut self,
        index: usize,
        id: u64,
        result: Result<(), String>,
    ) {
        let session = &mut self.sessions[index];
        let Some(command) = session.native_command.take_if(|c| c.request == id) else {
            return;
        };
        if let Err(error) = result {
            session.error = Some(error);
            if command.prompt.is_some() {
                session.failed_prompt = command.prompt;
            }
        }
    }

    pub fn rename_session(&mut self, index: usize, owner: &SessionKey, title: &str) -> bool {
        self.request_rename(index, owner, title).is_some()
    }

    pub fn request_rename(&mut self, index: usize, owner: &SessionKey, title: &str) -> Option<u64> {
        let title = title.trim();
        if !self.control_owner(index, owner) {
            return None;
        }
        if title.is_empty() || title.chars().count() > 200 || title.chars().any(char::is_control) {
            self.sessions[index].error =
                Some("Use a single-line title of 1–200 characters.".into());
            return None;
        }
        if self.sessions[index].title_state.updating(owner) {
            self.sessions[index].error = Some(
                "An automatic title update is finishing. Retry the rename in a moment.".into(),
            );
            return None;
        }
        self.sessions[index].controls = Status::Running("Saving session title…");
        Some(self.request(
            Command::Rename(owner.clone(), title.into()),
            Pending::ConversationControl(index, owner.clone(), Operation::Rename(title.into())),
        ))
    }

    pub fn export_session(
        &mut self,
        index: usize,
        owner: &SessionKey,
        format: ExportFormat,
        path: PathBuf,
    ) -> bool {
        if !self.control_owner(index, owner) {
            return false;
        }
        let s = &mut self.sessions[index];
        if s.working() {
            s.error = Some("Wait for the current turn to finish before exporting.".into());
            return false;
        }
        s.controls = Status::Running("Exporting full provider history…");
        let command = Command::Export(owner.clone(), s.title.clone(), format, path.clone());
        self.request(
            command,
            Pending::ConversationControl(index, owner.clone(), Operation::Export(path)),
        );
        true
    }

    fn control_owner(&mut self, index: usize, owner: &SessionKey) -> bool {
        let Some(s) = self.sessions.get_mut(index) else {
            return false;
        };
        if s.key().as_ref() != Some(owner) || s.forgotten() {
            return false;
        }
        if !s.interactive()
            || s.control_busy()
            || s.deleting()
            || s.archiving()
            || s.relocation.pending()
            || s.disconnected
        {
            s.error = Some("Wait for the session to finish its current operation and reconnect before retrying.".into());
            return false;
        }
        s.error = None;
        true
    }

    pub(super) fn finish_control(
        &mut self,
        index: usize,
        owner: SessionKey,
        op: Operation,
        result: Result<Reply, String>,
    ) {
        let s = &mut self.sessions[index];
        if s.key().as_ref() != Some(&owner) || s.forgotten() {
            return;
        }
        s.controls = match result {
            Ok(Reply::Done) => Status::Finished(match op {
                Operation::Rename(title) => {
                    s.title = title;
                    s.title_state = super::titles::TitleState::Manual;
                    "Session title saved.".into()
                }
                Operation::Export(path) => format!("Exported conversation to {}", path.display()),
            }),
            other => {
                s.error = Some(
                    other
                        .err()
                        .unwrap_or_else(|| "Unexpected provider response".into()),
                );
                Status::Idle
            }
        };
    }
}
