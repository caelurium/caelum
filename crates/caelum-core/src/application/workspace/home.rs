//! A saved, session-independent starting point. Requests never select a conversation.
use super::{Pending, Session, Workspace};
use crate::application::{Attachment, Command, Options, Provider, Reply, Scope, Task, TaskReply};
use serde::{Deserialize, Serialize};

#[cfg(test)]
mod tests;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HomeDraft {
    pub text: String,
    pub attachments: Vec<Attachment>,
    pub project: Option<String>,
    /// None follows the user's new-session defaults until explicitly changed.
    pub provider: Option<Provider>,
    pub options: Options,
}

#[derive(Default)]
enum Target {
    #[default]
    Ready,
    Opening(u64),
}

#[derive(Default)]
pub struct Home {
    pub draft: HomeDraft,
    pub error: Option<String>,
    pub attaching: usize,
    generation: u64,
    target: Target,
}

impl Home {
    /// Captured by native file dialogs so a reply cannot attach to a later draft.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn opening(&self) -> bool {
        matches!(self.target, Target::Opening(_))
    }

    fn has_attachment_room(&mut self) -> bool {
        if self.attaching + self.draft.attachments.len() >= 16 {
            self.error = Some("Attach at most 16 items per message".into());
            return false;
        }
        true
    }

    /// A preview already has the exact file or selection the user saw.
    pub fn attach(&mut self, attachment: Attachment) {
        self.draft.attachments.retain(|a| {
            !(a.kind == attachment.kind
                && a.path == attachment.path
                && a.start_line == attachment.start_line
                && a.end_line == attachment.end_line
                && a.content == attachment.content)
        });
        if self.has_attachment_room() {
            self.draft.attachments.push(attachment);
        }
    }

    pub(super) fn forget_project(&mut self, project: &str) {
        if self.draft.project.as_deref() == Some(project) {
            *self = Self {
                generation: self.generation + 1,
                ..Self::default()
            };
        }
    }

    pub(super) fn restore(&mut self, draft: HomeDraft) {
        if self.draft == HomeDraft::default()
            && self.generation == 0
            && self.attaching == 0
            && !self.opening()
        {
            self.draft = draft;
        }
    }
}

pub(super) enum Request {
    Open,
    Attachment { generation: u64, name: String },
}

impl Workspace {
    /// A navigation barrier for asynchronous project opens and archive restoration.
    pub fn leave_conversation(&mut self) {
        self.remote.saved.selected = None;
        self.navigation += 1;
        self.notifications.cancel();
        if let Some(index) = self.selected.take() {
            self.cancel_mentions(index);
        }
        self.conversation_hidden = true;
    }

    pub fn home_provider(&self) -> Provider {
        let preferred = self.home.draft.provider.unwrap_or_else(|| {
            self.home
                .draft
                .project
                .as_deref()
                .map(|p| self.project_default_provider(p))
                .unwrap_or(self.preferences.default_provider)
        });
        let available = self.available_providers(self.home.draft.project.as_deref());
        if available.is_empty() || available.contains(&preferred) {
            preferred
        } else {
            available[0]
        }
    }

    pub fn home_scope(&self) -> Option<Scope> {
        Some(Scope {
            project: self
                .home
                .draft
                .project
                .clone()
                .unwrap_or_else(super::scratch::home_scratch_path),
            provider: self.home_provider(),
        })
    }

    pub fn home_options(&self) -> Options {
        let provider = self.home_provider();
        if self.home.draft.provider == Some(provider) {
            self.home.draft.options.clone()
        } else if let Some(project) = &self.home.draft.project {
            self.project_options(&Scope {
                project: project.clone(),
                provider,
            })
        } else {
            self.preferences
                .providers
                .get(provider.as_str())
                .cloned()
                .unwrap_or_default()
        }
    }

    pub fn home_set_provider(&mut self, provider: Provider) {
        if let Some(scope) = self.home_ssh_scope(provider) {
            if self.home.draft.project.as_ref() != Some(&scope.project) {
                self.home.draft.options = self.project_options(&scope);
                self.home.draft.provider = Some(provider);
                self.home_select_project(scope.project);
                return;
            }
        }
        let available = self.available_providers(self.home.draft.project.as_deref());
        if !available.is_empty() && !available.contains(&provider) {
            return;
        }
        self.home.draft.options = if self.home_provider() == provider {
            self.home_options()
        } else {
            self.preferences
                .providers
                .get(provider.as_str())
                .cloned()
                .unwrap_or_default()
        };
        self.home.draft.provider = Some(provider);
        if let Some(scope) = self.home_scope() {
            self.refresh_choices_for(scope);
        }
    }

    pub fn home_project_available(&self) -> bool {
        self.home
            .draft
            .project
            .as_deref()
            .is_none_or(|p| self.checkout_available(p))
    }

    fn change_home_project(&mut self, project: Option<String>) {
        if self.home.draft.project == project {
            return;
        }
        self.home.draft.project = project;
        self.reset_home_permissions();
    }

    fn reset_home_permissions(&mut self) {
        if self.home.draft.provider == Some(Provider::Codex) {
            self.home.draft.options.permissions = self
                .home_scope()
                .and_then(|scope| self.provider_options(&scope)?.permissions);
        }
    }

    pub fn home_select_general(&mut self) {
        self.home.generation += 1;
        self.home.attaching = 0;
        self.home.target = Target::Ready;
        self.home.error = None;
        self.change_home_project(None);
        if let Some(scope) = self.home_scope() {
            self.refresh_choices_for(scope);
        }
    }

    pub fn home_select_project(&mut self, project: String) {
        self.home.generation += 1;
        self.home.attaching = 0;
        self.home.target = Target::Ready;
        self.home.error = None;
        self.change_home_project(Some(project.clone()));
        self.refresh_project_config(&project);
        if let Some(scope) = self.home_scope() {
            self.refresh_choices_for(scope);
        }
        self.task(Task::Worktrees {
            project: self.worktree_project(&project).into(),
            directory: self.preferences.worktree_directory.clone(),
        });
    }

    pub fn home_open_project(&mut self, path: String) {
        self.home.error = None;
        let request = self.request(Command::Open(path), Pending::Home(Request::Open));
        self.home.target = Target::Opening(request);
    }

    pub fn home_attach_file(&mut self, path: String) {
        let Some(project) = self
            .home
            .draft
            .project
            .as_deref()
            .filter(|_| self.home_project_available())
        else {
            self.home.error = Some("Choose a project before attaching files".into());
            return;
        };
        let task = Task::file_preview(project, &path);
        self.home_attachment(path, task);
    }

    pub fn home_attach_image(&mut self, name: String, bytes: Vec<u8>) {
        self.home_attachment(
            name,
            Task::EncodeImage {
                project: self.home.draft.project.clone().unwrap_or_default(),
                bytes,
            },
        );
    }

    fn home_attachment(&mut self, name: String, task: Task) {
        if !self.home.has_attachment_room() {
            return;
        }
        self.home.attaching += 1;
        self.home.error = None;
        self.request(
            Command::Task(task),
            Pending::Home(Request::Attachment {
                generation: self.home.generation,
                name,
            }),
        );
    }

    pub(super) fn complete_home(
        &mut self,
        request: u64,
        pending: Request,
        result: Result<Reply, String>,
    ) {
        match pending {
            Request::Open => {
                if !matches!(self.home.target, Target::Opening(id) if id == request) {
                    return;
                }
                self.home.target = Target::Ready;
                match result {
                    Ok(Reply::Project(project)) => {
                        if self.closed_since(&project.path, request) {
                            return;
                        }
                        if !self.projects.iter().any(|p| p.path == project.path) {
                            self.projects.push(project.clone());
                        }
                        self.home_select_project(project.path);
                    }
                    other => {
                        self.home.error = Some(
                            other
                                .err()
                                .unwrap_or_else(|| "Unexpected project response".into()),
                        )
                    }
                }
            }
            Request::Attachment { generation, name } => {
                if generation != self.home.generation {
                    return;
                }
                self.home.attaching = self.home.attaching.saturating_sub(1);
                let attachment = match result {
                    Ok(Reply::Task(TaskReply::File(file))) => {
                        Attachment::new(file.path, file.content, None, file.truncated)
                    }
                    Ok(Reply::Task(TaskReply::Image(data))) => Attachment::image_data(name, data),
                    other => {
                        self.home.error = Some(format!(
                            "Could not attach {name}: {}",
                            other
                                .err()
                                .unwrap_or_else(|| "Unexpected attachment response".into())
                        ));
                        return;
                    }
                };
                self.home.attach(attachment);
            }
        }
    }

    /// Move the Home editor to an unsent project tab for checkout selection.
    pub fn home_project_draft(&mut self) -> Option<usize> {
        if !self.restored()
            || self.home.opening()
            || self.home.attaching > 0
            || !self.home_project_available()
        {
            return None;
        }
        self.home.draft.project.as_ref()?;
        let scope = self.home_scope()?;
        let options = self.home_options();
        let index = self.new_background_session(scope);
        let session = &mut self.sessions[index];
        session.draft_only = true;
        session.options = options;
        session.draft = std::mem::take(&mut self.home.draft.text);
        session.attachments = std::mem::take(&mut self.home.draft.attachments).into();
        self.worktree_lifecycle.guard.protect_draft(session);
        self.reset_home_permissions();
        self.home.generation += 1;
        self.home.error = None;
        self.select(index);
        Some(index)
    }

    pub fn send_home(&mut self) -> Option<usize> {
        if !self.restored()
            || self.home.opening()
            || self.home.attaching > 0
            || (self.home.draft.text.trim().is_empty() && self.home.draft.attachments.is_empty())
        {
            return None;
        }
        if !self.home_project_available() {
            self.home.error =
                Some("Choose an available project or worktree to start a session".into());
            return None;
        }
        let unbound = self.home.draft.project.is_none();
        let mut scope = self.home_scope()?;
        let prompt = self.home.draft.text.clone();
        let skills = match self.resolve_skills(&scope, &prompt) {
            Ok(ids) => ids,
            Err(error) => {
                self.home.error = Some(error);
                return None;
            }
        };
        let mut options = self.home_options();
        if let Some(choices) = self.choices.get(&scope) {
            options.apply_model_defaults(choices);
        }
        if unbound {
            scope.project = super::scratch::new_session_dir();
        }
        let mut session = Session::new(scope);
        session.unbound = unbound;
        session.options = options;
        session.attachments = self.home.draft.attachments.clone().into();
        let index = self.push_session(session);
        if !self.send_draft(index, prompt, skills) {
            self.home.error = self.sessions.pop().and_then(|s| s.error);
            return None;
        }
        self.select(index);
        self.home.draft.text.clear();
        self.home.draft.attachments.clear();
        self.reset_home_permissions();
        self.home.error = None;
        self.home.generation += 1;
        Some(index)
    }
}
