use super::{Command, Provider, ProviderRuntime, Reply};
use crate::{opencode::Delivery, projects::Project};
use std::mem;

impl ProviderRuntime {
    // Workers keep the command identity for diagnostics, but can move payloads into replies.
    pub(super) fn execute(&self, command: &mut Command) -> Result<Reply, String> {
        if let Some(result) = self
            .vm
            .as_ref()
            .and_then(|vm| vm.checkout_command(command, &self.branches))
        {
            return result;
        }

        match command {
            Command::Load(store) => {
                store.migrate_default()?;
                let snapshot = store.load_workspace()?;
                self.open_metadata(&store.0)?;
                return Ok(Reply::Snapshot(snapshot.map(Box::new)));
            }
            Command::Save(store, state) => store.save(state)?,
            Command::Open(path) => {
                return Project::open(path)
                    .map(|project| Reply::Project(project.info()))
                    .map_err(|e| e.to_string());
            }
            Command::RunCommand {
                project,
                run_id,
                command,
            } => self.runner.start(project, *run_id, command)?,
            Command::StopCommand { project, run_id } => self.runner.stop(project, *run_id),
            Command::RecordUsage(_) => return Err("Turn usage requires its local writer.".into()),
            Command::Remote(op) => return self.remote.execute(op).map(Reply::Remote),
            Command::Task(task) => return task.execute(self).map(Reply::Task),
            Command::Sound(volume) => play_sound(*volume)?,
            Command::Notify(_) => {
                return Err("Desktop notifications require a desktop handler".into())
            }

            Command::Commands(scope) => return self.commands(scope),
            Command::Skills(scope) => return self.skills(scope),
            Command::Choices(scope) => return self.choices(scope).map(Reply::Choices),
            Command::SetSubagentModel {
                scope,
                agent,
                model,
                effort,
            } => {
                if scope.provider != Provider::OpenCode {
                    return Err("Subagent model routing is only supported for OpenCode.".into());
                }
                return self
                    .opencode
                    .set_subagent_model(&scope.project, agent, model.as_deref(), effort.as_deref())
                    .map(Reply::Choices)
                    .map_err(|e| e.to_string());
            }
            Command::SetOrchestratorPreset { scope, enabled } => {
                if scope.provider != Provider::OpenCode {
                    return Err("Orchestrator preset is only supported for OpenCode.".into());
                }
                return self
                    .opencode
                    .set_orchestrator_preset(&scope.project, *enabled)
                    .map(Reply::Choices)
                    .map_err(|e| e.to_string());
            }

            Command::List(scope) => return self.list_sessions(scope, false).map(Reply::Sessions),
            Command::ListArchived(scope) => {
                return self.list_sessions(scope, true).map(Reply::Sessions)
            }
            Command::Start(scope, options) => {
                return self
                    .start_session(scope, mem::take(options))
                    .map(Reply::Session)
            }
            Command::Resume(key) => return self.resume_session(key),
            Command::Attach(key) => return self.attach_opencode(key),
            Command::VerifyOpenCodeMove { from, destination } => {
                return self.verify_opencode_move(from, destination)
            }
            Command::Details(key) => return self.session_details(key).map(Reply::Details),
            Command::Archive(key, archived) => self.archive(key, *archived)?,
            Command::DeleteSession(key) => self.delete_session(key)?,
            Command::Rename(key, title) => self.rename(key, title)?,
            Command::RegenerateTitle(key) => self.regenerate_title(key)?,
            Command::SessionFocus(key, model, prompt) => {
                return self
                    .session_focus(key, mem::take(model), mem::take(prompt))
                    .map(Reply::Generated)
            }
            Command::Export(key, title, format, path) => self.export(key, title, *format, path)?,
            Command::History(key, cursor) => {
                return self
                    .history_page(key, cursor.as_deref())
                    .map(Reply::History)
            }
            Command::HandoffChat(key) => return self.handoff_chat(key).map(Reply::HandoffChat),
            Command::Fork(key, boundary) => return self.fork(key, boundary),
            Command::EditBranch(key, boundary, text, attachments) => {
                return self.edit_branch(key, boundary, mem::take(text), mem::take(attachments))
            }
            Command::Rewind {
                key,
                before,
                tip,
                files,
            } => self.rewind(key, before, tip, *files)?,
            Command::CheckpointFiles(key, from, to) => return self.checkpoint_files(key, from, to),

            Command::SideTurn(key, turn) => {
                return crate::side_questions::run(self, key, turn, &self.side_output)
                    .map(Reply::Generated)
            }
            Command::Generate(key, prompt) => {
                return self
                    .opencode
                    .generate_from_context(&key.scope.project, &key.id, prompt)
                    .map(Reply::Generated)
                    .map_err(|e| e.to_string())
            }
            Command::Inbox(key) => {
                return self
                    .opencode
                    .inbox(&key.scope.project, &key.id)
                    .map(Reply::Inbox)
                    .map_err(|e| e.to_string())
            }
            Command::BackgroundTasks(key) => {
                return self
                    .opencode
                    .background_tasks(&key.scope.project, &key.id)
                    .map(Reply::BackgroundTasks)
                    .map_err(|e| e.to_string())
            }
            Command::Shells(key) => {
                return self
                    .opencode
                    .background_shells(&key.scope.project, &key.id)
                    .map(Reply::Shells)
                    .map_err(|e| e.to_string())
            }
            Command::Enqueue(key, id, text, skills) => {
                self.deliver_opencode(key, id, text, skills, Delivery::Queue)?
            }
            Command::RemoveQueued(key, id) => self
                .opencode
                .cancel_queued_prompt(&key.scope.project, &key.id, id)
                .map_err(|e| e.to_string())?,
            Command::Steer(key, text, target) => self.steer(key, text, target)?,
            Command::CodexControlHistory(key, _) | Command::RunCodexCommand(key, _)
                if key.scope.provider != Provider::Codex =>
            {
                return Err("Expected a Codex session".into())
            }
            Command::CodexControlHistory(key, action) => {
                self.codex
                    .check_history_action(&key.scope.project, &key.id, *action)
                    .map_err(|e| e.to_string())?;
                return self.history_page(key, None).map(Reply::History);
            }
            Command::RunCodexCommand(key, command) => self
                .codex
                .run_command(&key.scope.project, &key.id, command)
                .map_err(|e| e.to_string())?,
            Command::RunOpenCodeCommand(key, prompt, options, projects) => {
                self.project_context(key, projects)?;
                self.run_opencode_command(key, prompt, options)?;
            }
            Command::Send(key, prompt, options, skills, message_id, projects) => {
                return self.send_prompt(
                    key,
                    prompt,
                    options,
                    skills,
                    message_id.as_deref(),
                    projects,
                )
            }
            Command::Cancel(key) => self.cancel(key)?,
            Command::Approve(prompt, decision) => self
                .approvals
                .resolve_prompt(prompt, *decision)
                .map_err(|e| e.to_string())?,
            Command::Answer(prompt, answer) => self.questions.resolve(
                &prompt.provider,
                &prompt.project_path,
                &prompt.session_id,
                &prompt.request_id,
                answer.take(),
            )?,
        }
        Ok(Reply::Done)
    }
}

fn play_sound(volume: u8) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    if volume > 0 {
        std::process::Command::new("/usr/bin/afplay")
            .args([
                "-v",
                &(f32::from(volume).min(100.0) / 100.0).to_string(),
                "/System/Library/Sounds/Glass.aiff",
            ])
            .status()
            .map_err(|e| e.to_string())?;
    }
    #[cfg(not(target_os = "macos"))]
    let _ = volume;
    Ok(())
}
