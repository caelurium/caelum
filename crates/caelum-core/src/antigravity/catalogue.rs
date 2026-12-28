use super::{
    cache_tier, lock, protocol, AcpConnection, AntigravityError, AntigravityProvider, Project,
    ProviderChoices,
};
use crate::opencode::Skill;
use caelum_protocol::OpenCodeCommandInfo;
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet},
    path::Path,
    process::Command,
    sync::{Condvar, Mutex},
    time::Duration,
};

#[derive(Default)]
pub(super) struct Commands {
    projects: Mutex<HashMap<String, Vec<OpenCodeCommandInfo>>>,
    ready: Condvar,
}

impl Commands {
    pub(super) fn update(&self, project: &str, update: &Value) {
        lock(&self.projects).insert(project.into(), protocol::parse_available_commands(update));
        self.ready.notify_all();
    }
}

impl AcpConnection {
    pub(super) fn cache_choices(&self, path: &Path, result: &Value) -> ProviderChoices {
        cache_tier(self, result);
        let choices = protocol::parse_choices(result);
        if !choices.models.is_empty() || !choices.agents.is_empty() {
            lock(&self.choices).insert(path.into(), choices.clone());
        }
        choices
    }

    pub(super) fn close_session(&self, id: &str) {
        let _ = self.request("session/close", json!({"sessionId":id}));
        lock(&self.workers).remove(id);
        lock(&self.session_projects).remove(id);
    }

    fn discover(&self, path: &Path) -> Result<ProviderChoices, AntigravityError> {
        let cwd = path.to_string_lossy();
        // Choices and commands are requested concurrently. One short-lived
        // worker discovers both, including this checkout's customizations.
        let mut choices = lock(&self.choices);
        if let Some(cached) = choices.get(path) {
            if lock(&self.commands.projects).contains_key(cwd.as_ref()) {
                return Ok(cached.clone());
            }
        }
        let result = self.request("session/new", json!({"cwd":cwd, "mcpServers":[]}))?;
        let id = result["sessionId"].as_str().ok_or_else(|| {
            AntigravityError::Protocol("Antigravity did not return a session ID".into())
        })?;
        // agy sends available_commands_update *after* the reply. Closing the
        // probe immediately can suppress the notification entirely. Absence
        // isn't cached; an explicitly empty list, however, is authoritative.
        drop(self.commands.ready.wait_timeout_while(
            lock(&self.commands.projects),
            Duration::from_secs(2),
            |projects| !projects.contains_key(cwd.as_ref()),
        ));
        self.close_session(id);
        cache_tier(self, &result);
        let parsed = protocol::parse_choices(&result);
        choices.insert(path.into(), parsed.clone());
        Ok(parsed)
    }
}

impl AntigravityProvider {
    pub fn choices(&self, path: impl AsRef<Path>) -> Result<ProviderChoices, AntigravityError> {
        let project = Project::open(path)?;
        self.connection(&project)?.discover(project.path())
    }

    pub fn commands(
        &self,
        path: impl AsRef<Path>,
    ) -> Result<Vec<OpenCodeCommandInfo>, AntigravityError> {
        let project = Project::open(path)?;
        let connection = self.connection(&project)?;
        let cwd = project.path().to_string_lossy();
        if !lock(&connection.commands.projects).contains_key(cwd.as_ref()) {
            connection.discover(project.path())?;
        }
        let commands = lock(&connection.commands.projects)
            .get(cwd.as_ref())
            .cloned()
            .unwrap_or_default();
        Ok(commands)
    }

    pub(super) fn print_data(
        &self,
        project: &Project,
        command: &str,
    ) -> Result<Value, AntigravityError> {
        let executable = self.executable()?;
        let output = self.print_output(
            Command::new(&executable)
                .args(["--print", command, "--output-format", "json"])
                .current_dir(project.path())
                .env("PATH", crate::executable::path(&executable)),
        )?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(AntigravityError::Protocol(format!(
                "Antigravity {command} exited with {}: {}",
                output.status,
                stderr.trim()
            )));
        }
        let mut parsed: Value = serde_json::from_slice(&output.stdout).map_err(|e| {
            AntigravityError::Protocol(format!("Invalid Antigravity {command} JSON: {e}"))
        })?;
        parsed
            .pointer_mut("/command/data")
            .filter(|v| v.is_object())
            .map(Value::take)
            .ok_or_else(|| {
                AntigravityError::Protocol(format!(
                    "Antigravity {command} response has no command data"
                ))
            })
    }

    pub(crate) fn skills(&self, path: impl AsRef<Path>) -> Result<Vec<Skill>, AntigravityError> {
        let project = Project::open(path)?;
        // ACP mixes skills, workflows and commands without a type tag. The
        // read-only CLI report resolves aliases, plugins and scope precedence;
        // only offer skills that the ACP agent actually exposes as commands.
        let data = self.print_data(&project, "/skills")?;
        let skills = data["skills"].as_array().ok_or_else(|| {
            AntigravityError::Protocol("Antigravity /skills response has no skills array".into())
        })?;
        let mut available: HashSet<_> = self
            .commands(project.path())?
            .into_iter()
            .map(|c| c.name)
            .collect();
        Ok(skills
            .iter()
            .filter_map(|skill| {
                let name = skill["name"].as_str()?.trim();
                available.remove(name).then(|| Skill {
                    id: name.into(),
                    name: name.into(),
                    description: skill["description"].as_str().unwrap_or_default().into(),
                })
            })
            .collect())
    }
}
