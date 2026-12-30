use super::{submission::QuestionWait, Pending, Session, Workspace};
use crate::application::{Attachment, FeedSession, Provider, Reply, Scope, TaskReply};

impl Workspace {
    pub(super) fn complete(
        &mut self,
        request: u64,
        pending: Pending,
        result: Result<Reply, String>,
    ) {
        // A page thumbnail or a byte prefix isn't an attachment of the original file.
        let result = match result {
            Ok(Reply::Task(TaskReply::Binary { .. } | TaskReply::PdfPage(_)))
                if !matches!(pending, Pending::Task(_)) =>
            {
                Err("Only text and image files can be attached".into())
            }
            other => other,
        };
        if let Pending::SshProbe(probe) = pending {
            probe.complete(self, result);
            return;
        }
        if matches!(pending, Pending::Templates) {
            self.complete_templates(request, result);
            return;
        }
        if let Pending::ScopedApproval(attempt) = pending {
            self.finish_scoped(attempt, result);
            return;
        }
        if let Pending::PreviousHistory(index, segment) = pending {
            self.complete_previous_history(index, segment, request, result);
            return;
        }
        if let Pending::CheckHandoff(i) = pending {
            self.complete_handoff_check(i, request, result);
            return;
        }
        if let Pending::Remote(lane) = pending {
            self.complete_remote(request, lane, result);
            return;
        }
        if let Pending::ConversationControl(i, owner, operation) = pending {
            self.finish_control(i, owner, operation, result);
            return;
        }
        if let Pending::Fork(pending) = pending {
            self.complete_fork(request, pending, result);
            return;
        }
        if let Pending::Home(pending) = pending {
            self.complete_home(request, pending, result);
            return;
        }
        if let Pending::VerifyOpenCodeMove(index) = pending {
            self.finish_move_check(request, index, result);
            return;
        }
        if let Pending::RegenerateTitle(index) = pending {
            self.finish_title_update(index, request, matches!(result, Ok(Reply::Done)));
            return;
        }
        if let Pending::SessionFocus(index) = pending {
            self.finish_focus(index, request, result);
            return;
        }
        if let Pending::HydratePaste(index) = pending {
            self.finish_paste(index, request, result);
            return;
        }
        if let Pending::Attachment(index, name) = pending {
            self.sessions[index].attaching = self.sessions[index].attaching.saturating_sub(1);
            let attachment = match result {
                Ok(Reply::Task(TaskReply::File(file))) => {
                    Attachment::new(file.path, file.content, None, file.truncated)
                }
                Ok(Reply::Task(TaskReply::Image(data))) => Attachment::image_data(name, data),
                result => {
                    self.sessions[index].attachment_error(
                        name,
                        result
                            .err()
                            .unwrap_or_else(|| "Unexpected attachment response".into()),
                    );
                    return;
                }
            };
            self.attach(index, attachment);
            return;
        }
        if let Pending::Mention {
            index,
            side,
            name,
            generation,
            draft,
            token,
            replacement,
        } = pending
        {
            let session = &mut self.sessions[index];
            session.attaching = session.attaching.saturating_sub(1);
            if session.archived()
                || generation != session.completion_generation
                || draft
                    != (if side {
                        &session.side_draft
                    } else {
                        &session.draft
                    })
                    .as_str()
            {
                return;
            }
            let attachment = match result {
                Ok(Reply::Task(TaskReply::File(file))) => {
                    Attachment::new(file.path, file.content, None, file.truncated)
                }
                Ok(Reply::Task(TaskReply::Details(details))) => Attachment::pull_request(&details),
                Ok(Reply::Task(TaskReply::Image(data))) => {
                    Attachment::image_data(name.clone(), data)
                }
                result => {
                    let error = result
                        .err()
                        .unwrap_or_else(|| "Unexpected context response".into());
                    if side {
                        session.set_side_context_error(Some(error));
                    } else {
                        session.attachment_error(name, error);
                    }
                    return;
                }
            };
            let attached = if side {
                let attachments = &mut self.sessions[index].side_attachments;
                attachments.retain(|a| !(a.kind == attachment.kind && a.path == attachment.path));
                if attachments.len() < 16 {
                    attachments.push(attachment);
                    true
                } else {
                    self.sessions[index]
                        .set_side_context_error(Some("Attach at most 16 items".into()));
                    false
                }
            } else {
                self.attach(index, attachment)
            };
            if attached {
                let (text, caret) = token.replace(&draft, &replacement);
                if side {
                    self.sessions[index].side_draft = text;
                    self.sessions[index].side_completion_caret = Some(caret);
                } else {
                    self.sessions[index].draft = text;
                    self.sessions[index].completion_caret = Some(caret);
                }
            }
            return;
        }
        if let Pending::Open(provider, navigation) = pending {
            self.complete_project_open(request, provider, navigation, result);
            return;
        }
        if let Pending::Generate(index) = pending {
            let result = result.and_then(|reply| match reply {
                Reply::Generated(text) => Ok(text),
                _ => Err("Unexpected side question response".into()),
            });
            self.sessions[index].finish_side_question(request, result);
            return;
        }
        if let Pending::Task(task) = pending {
            self.complete_task(request, task, result);
            return;
        }
        let reply = match result {
            Ok(reply) => reply,
            Err(error) => {
                match pending {
                    Pending::Inbox(index, _) => self.sessions[index].error = Some(error),
                    Pending::Enqueue(index, id) | Pending::RemoveQueued(index, id) => {
                        self.sessions[index]
                            .inbox
                            .complete_mutation(&id, request, Err(error));
                    }
                    Pending::Control(index) => {
                        self.complete_native_command(index, request, Err(error))
                    }
                    Pending::Notify => {}
                    Pending::RunCommand(project, run_id) => {
                        // Submission can fail before the runner observes the launch.
                        self.runner.apply(crate::runner::RunnerEvent::Failed {
                            project,
                            run_id,
                            error,
                        });
                    }
                    Pending::StopCommand(project, run_id) => {
                        if self.runner.running_id(&project) == Some(run_id) {
                            self.runner.stop_errors.insert(run_id, error);
                        }
                    }
                    Pending::Load => {
                        self.store_loaded(request, Err(error));
                    }
                    Pending::Save => self.store_saved(request, Err(error)),
                    Pending::Templates
                    | Pending::SshProbe(_)
                    | Pending::ScopedApproval(_)
                    | Pending::Remote(_)
                    | Pending::PreviousHistory(..)
                    | Pending::CheckHandoff(..)
                    | Pending::Home(_)
                    | Pending::ConversationControl(..)
                    | Pending::Fork(_)
                    | Pending::VerifyOpenCodeMove(_)
                    | Pending::Task(_)
                    | Pending::Open(..)
                    | Pending::Generate(_)
                    | Pending::SessionFocus(_)
                    | Pending::Mention { .. }
                    | Pending::HydratePaste(_)
                    | Pending::Attachment(..)
                    | Pending::RegenerateTitle(..) => {
                        unreachable!()
                    }
                    Pending::Commands(scope) => {
                        self.notices.insert(scope, error);
                    }
                    Pending::Skills(scope) => {
                        self.skills.insert(scope, Err(error));
                    }
                    Pending::Shells(index, read) => self.complete_shells(index, read, Err(error)),
                    Pending::ShellHistory(index, read) => {
                        self.complete_shell_history(index, read, &[])
                    }
                    Pending::BackgroundTasks(..) => {}
                    Pending::Archive(index) => self.complete_archive(index, request, Err(error)),
                    Pending::DeleteSession(index) => {
                        self.complete_delete(index, request, Err(error))
                    }
                    Pending::Details(_) => {}
                    Pending::List(scope)
                    | Pending::ListArchived(scope)
                    | Pending::Choices { scope, .. } => {
                        self.notices.insert(scope, error);
                    }
                    Pending::Resume(index) | Pending::History(index) => {
                        self.fail_history(index, request, error);
                    }
                    Pending::Start(index) => self.complete_creation(index, request, Err(error)),
                    Pending::Send(index) => self.complete_admission(index, request, Err(error)),
                    Pending::Steer(index) => self.complete_steer(index, request, Err(error)),
                    Pending::Cancel(index) => self.complete_stop(index, request, Err(error)),
                    Pending::Request {
                        approval_attempt,
                        provider,
                        project,
                        session,
                    } => {
                        if let Some(token) = approval_attempt {
                            self.clear_failed_approval(&token);
                        }
                        for target in self.sessions.iter_mut().filter(|target| {
                            target.scope.project == project
                                && target.scope.provider.as_str() == provider
                                && session
                                    .as_ref()
                                    .is_none_or(|id| target.remote_id.as_ref() == Some(id))
                        }) {
                            if target.question_wait == Some(QuestionWait::AnswerTurn(request)) {
                                target.question_wait = self
                                    .questions
                                    .iter()
                                    .any(|p| target.owns_question(p))
                                    .then_some(QuestionWait::Form);
                            }
                            target.error = Some(error.clone());
                        }
                        if let Some(provider) =
                            Provider::ALL.into_iter().find(|p| p.as_str() == provider)
                        {
                            self.notices.insert(Scope { project, provider }, error);
                        }
                    }
                }
                return;
            }
        };
        match (pending, reply) {
            (Pending::Inbox(index, revision), Reply::Inbox(items)) => {
                let session = &mut self.sessions[index];
                if session.inbox.revision != revision {
                    // A live update invalidates this read, but it may be our only
                    // evidence of older work. Reconcile before advancing local prompts.
                    if !items.is_empty() && !session.disconnected {
                        self.refresh_inbox(index);
                    }
                    return;
                }
                if session.shell_controls_available() {
                    for item in &items {
                        if item["sessionID"]
                            .as_str()
                            .is_none_or(|id| session.remote_id.as_deref() == Some(id))
                        {
                            session.conversation.inbox_result(item, None, None);
                        }
                    }
                    session.reconcile_shell_history(&mut self.services);
                }
                session.inbox.snapshot(revision, &items)
            }
            (Pending::Enqueue(index, id) | Pending::RemoveQueued(index, id), reply) => {
                self.sessions[index]
                    .inbox
                    .complete_mutation(&id, request, done(reply));
            }
            (Pending::Control(index), reply) => {
                self.complete_native_command(index, request, done(reply));
            }
            (Pending::Notify | Pending::RunCommand(..) | Pending::StopCommand(..), Reply::Done) => {
            }
            (Pending::Details(index), Reply::Details(details)) => {
                self.sessions[index].details = Some(details);
                self.discover_session_pull_requests(index);
            }
            (Pending::Load, Reply::Snapshot(snapshot)) => {
                if !self.store_loaded(request, Ok(snapshot.as_deref())) {
                    return;
                }
                if let Some(snapshot) = snapshot {
                    let mut snapshot = *snapshot;
                    snapshot.repair_ssh_checkout_parents();
                    self.home.restore(snapshot.home);
                    self.remote.saved = snapshot.remote;
                    self.managed_worktrees = snapshot.managed_worktrees;
                    self.preferences = snapshot.preferences;
                    for (project, saved) in &self.preferences.files {
                        let c = self.services.checkouts.entry(project.clone()).or_default();
                        c.tabs = saved
                            .tabs
                            .iter()
                            .filter(|p| {
                                !p.is_empty()
                                    && !std::path::Path::new(p).is_absolute()
                                    && !std::path::Path::new(p)
                                        .components()
                                        .any(|c| matches!(c, std::path::Component::ParentDir))
                            })
                            .take(40)
                            .cloned()
                            .collect();
                        c.selected_file = saved
                            .selected
                            .clone()
                            .filter(|p| c.tabs.contains(p))
                            .or_else(|| c.tabs.first().cloned());
                    }
                    self.project_roots = snapshot.project_roots;
                    if self.sessions.is_empty() {
                        self.projects = snapshot.projects;
                        let mut ids = std::collections::HashSet::new();
                        self.sessions = snapshot
                            .sessions
                            .into_iter()
                            .map(|saved| {
                                let mut session = Session::new(saved.scope);
                                if !saved.local_id.is_nil() && ids.insert(saved.local_id) {
                                    session.local_id = saved.local_id;
                                }
                                session
                                    .restore_threads(saved.previous_threads, saved.needs_context);
                                session.native_handoff = saved.native_handoff;
                                if let Some(h) = &session.native_handoff {
                                    session.conversation.handoff(&h.chat);
                                }
                                session.vm_link = saved.vm_link;
                                if saved.remote_id.is_some() {
                                    session.invalidate_history();
                                }
                                session.remote_id = saved.remote_id;
                                if saved.external
                                    && session.scope.provider == Provider::OpenCode
                                    && session.remote_id.is_some()
                                {
                                    session.external = Some(super::ExternalSession::Detached);
                                }
                                session.title = saved.title;
                                session.focus.saved = saved.brief;
                                session.last_activity = saved.last_activity;
                                session.title_state = super::titles::TitleState::restored(
                                    saved.manual_title,
                                    saved.title_refresh_turns,
                                );
                                session.options = saved.options;
                                session.projects = saved.projects;
                                session.options_dirty = true;
                                session.draft = saved.draft;
                                session.attachments = saved.attachments;
                                session.failed_prompt = saved.failed_prompt;
                                session.queue = saved.queue;
                                session.inbox.items = saved
                                    .inbox
                                    .into_iter()
                                    .map(super::super::SavedInboxPrompt::restore)
                                    .collect();
                                if let Some(pending) = saved.pending_submission {
                                    session.queue.insert(0, pending);
                                }
                                session.queue_state = match saved.auto_resume {
                                    // Pause recovered work, not prompts added after startup.
                                    _ if session.queue.is_empty() => super::QueueState::Active,
                                    super::AutoResume::Waiting(waiting) => {
                                        super::QueueState::Waiting(waiting)
                                    }
                                    super::AutoResume::Idle => super::QueueState::Paused,
                                };
                                session.restore_archive(saved.archived, 0);
                                session.local_visibility = saved.local_visibility;
                                session.reading = saved.reading;
                                session.unread = saved.unread;
                                session.origin = saved.origin;
                                session.pinned = saved.pinned;
                                session.unbound = saved.unbound;
                                session.draft_only = saved.draft_only;
                                session.bookmarked_entries = saved.bookmarked_entries;
                                session.checkpoints = saved.checkpoints;
                                session
                            })
                            .collect();
                        self.repair_codex_origins();
                        for index in 0..self.sessions.len() {
                            self.reconcile_relocated_chat(index, request);
                        }
                        // Older snapshots recorded subagent visits as ordinary tabs.
                        snapshot.open_tabs.retain(|tab| match tab {
                            FeedSession::Local(i) => {
                                self.sessions.get(*i).is_some_and(Session::can_open_tab)
                            }
                            FeedSession::Vm(_) => true,
                        });
                        self.open_tabs = snapshot.open_tabs;
                        let project_session = |s: &Session| !s.unbound && s.can_open_tab();
                        for (i, s) in self
                            .sessions
                            .iter()
                            .enumerate()
                            .filter(|(_, s)| project_session(s))
                        {
                            self.remembered.insert(s.scope.project.clone(), i);
                            self.remembered_checkouts.insert(s.scope.project.clone(), i);
                        }
                        self.remembered.extend(
                            snapshot.remembered.into_iter().filter(|(_, i)| {
                                self.sessions.get(*i).is_some_and(project_session)
                            }),
                        );
                        self.remembered_checkouts.extend(
                            self.remembered
                                .iter()
                                .filter(|(path, i)| self.sessions[**i].scope.project == **path)
                                .map(|(path, i)| (path.clone(), *i)),
                        );
                        self.remembered_checkouts.extend(
                            snapshot
                                .remembered_checkouts
                                .into_iter()
                                .filter(|(path, i)| {
                                    self.sessions.get(*i).is_some_and(|s| {
                                        s.scope.project == *path && project_session(s)
                                    })
                                }),
                        );
                        if snapshot.recovered {
                            // Leave all links dormant until the user selects a session.
                            return;
                        }
                        let details: Vec<_> = self
                            .sessions
                            .iter()
                            .enumerate()
                            .filter(|(_, s)| self.project_is_open(&s.scope.project))
                            .filter(|(_, s)| {
                                crate::remote::native::checkout_id(&s.scope.project).is_none()
                            })
                            .filter_map(|(i, s)| s.remote_id.as_ref().map(|_| i))
                            .collect();
                        self.detail_queue.extend(details);
                        if let Some(index) = snapshot.selected.and_then(|i| self.tab_owner(i)) {
                            let navigation = self.navigation;
                            self.select(index);

                            self.navigation = navigation;
                            self.refresh_project();
                        }
                    }
                }
            }
            (Pending::Save, Reply::Done) => self.store_saved(request, Ok(())),
            (Pending::Commands(scope), Reply::Commands(commands)) => {
                self.provider_commands.insert(scope, commands);
            }
            (Pending::Skills(scope), Reply::Skills(skills)) => {
                self.skills.insert(scope, Ok(skills));
            }
            (Pending::BackgroundTasks(index, owner), Reply::BackgroundTasks(tasks)) => {
                let session = &mut self.sessions[index];
                if session.shell_controls_available() && session.key().as_ref() == Some(&owner) {
                    session.background_tasks = tasks;
                }
            }
            (Pending::Shells(index, read), Reply::Shells(shells)) => {
                self.complete_shells(index, read, Ok(shells));
            }
            (Pending::ShellHistory(index, read), Reply::History(page)) => {
                self.complete_shell_history(index, read, &page.data);
            }
            (Pending::Archive(index), reply) => self.complete_archive(index, request, done(reply)),
            (Pending::DeleteSession(index), reply) => {
                self.complete_delete(index, request, done(reply))
            }
            (Pending::List(scope), Reply::Sessions(summaries)) => {
                if self.creating(&scope) {
                    self.deferred_lists.insert(scope, (request, summaries));
                } else {
                    self.apply_summaries(request, &scope, summaries, false);
                }
            }
            (Pending::ListArchived(scope), Reply::Sessions(summaries)) => {
                self.apply_summaries(request, &scope, summaries, true);
            }
            (Pending::Choices { scope, stale }, Reply::Choices(choices)) => {
                for session in self
                    .sessions
                    .iter_mut()
                    .filter(|s| s.scope == scope && s.remote_id.is_none() && !s.submitting())
                {
                    session.options.apply_model_defaults(&choices);
                }
                self.choices.insert(scope.clone(), choices);
                if stale {
                    self.agents_updated(scope);
                }
            }
            (
                Pending::Resume(index),
                Reply::Attached {
                    summary,
                    history,
                    interactive,
                },
            ) => {
                self.complete_attachment(request, index, summary, *history, interactive);
            }
            (Pending::Resume(index), Reply::Session(summary)) => {
                self.complete_resume(request, index, summary, None);
            }
            (Pending::Resume(index), Reply::Resumed(summary, page)) => {
                self.complete_resume(request, index, summary, Some(*page));
            }
            (Pending::Resume(index), Reply::SessionMoved(change)) => {
                self.resume_moved(request, index, change);
            }
            (Pending::History(index), Reply::History(page)) => {
                self.complete_history(index, request, page);
            }
            (Pending::Resume(index) | Pending::History(index), _) => {
                self.fail_history(index, request, "Unexpected history response".into());
            }
            (Pending::Start(index), reply) => {
                let result = match reply {
                    Reply::Session(summary) => Ok(summary),
                    _ => Err("Unexpected session creation response".into()),
                };
                self.complete_creation(index, request, result);
            }
            (Pending::Send(index), Reply::Sent(checkpoint)) => {
                if let Some(cp) = checkpoint {
                    self.sessions[index].record_checkpoint(cp);
                }
                self.complete_admission(index, request, Ok(()));
            }
            (Pending::Send(index), reply) => self.complete_admission(index, request, done(reply)),
            (Pending::Steer(index), reply) => self.complete_steer(index, request, done(reply)),
            (Pending::Cancel(index), reply) => self.complete_stop(index, request, done(reply)),
            (Pending::Request { .. }, Reply::Done) => {}
            _ => self.error = Some("Unexpected application response".into()),
        }
    }
}

fn done(reply: Reply) -> Result<(), String> {
    match reply {
        Reply::Done => Ok(()),
        _ => Err("Unexpected application response".into()),
    }
}
