use super::{Pending, Workspace};
use crate::application::{Command, Event, Notification, Provider, Scope, SessionKey, Task};
use serde_json::Value;

impl Workspace {
    fn sync_user_wait_timers(&mut self) {
        let now = crate::application::presentation::now();
        let waiting: Vec<bool> = self
            .sessions
            .iter()
            .map(|session| session.working() && self.needs_input(session))
            .collect();
        for (session, is_waiting) in self.sessions.iter_mut().zip(waiting) {
            session.conversation.set_user_wait(is_waiting, now);
        }
    }

    pub fn apply(&mut self, event: Event) {
        let _trace = crate::diagnostics::event(&event).map(|mark| mark.span());
        match event {
            Event::SideAnswer(key, request, text) => {
                if let Some(Pending::Generate(index)) = self.pending.get(&request) {
                    let session = &mut self.sessions[*index];
                    if !session.forgotten()
                        && session.scope == key.scope
                        && session.remote_id.as_ref() == Some(&key.id)
                    {
                        session.update_side_answer(request, text);
                    }
                }
            }
            Event::UpdateProgress(id, progress) => {
                self.services.updater.progress(id, progress);
            }
            Event::Runner(event) => {
                self.runner.apply(event);
            }
            Event::Branch(update) => self.branch_update(update),
            Event::Checkout(project) => {
                self.templates_changed(crate::templates::Target::Checkout(project.clone()));
                self.checkout_changed(&project);
            }
            Event::Completed(id, result) => {
                self.remote.native_requests.remove(&id);
                if let Some(pending) = self.pending.remove(&id) {
                    let wake_workers = matches!(
                        pending,
                        Pending::History(_)
                            | Pending::Resume(_)
                            | Pending::Inbox(..)
                            | Pending::RemoveQueued(..)
                            | Pending::Send(_)
                            | Pending::Cancel(_)
                    );
                    let activation = matches!(pending, Pending::Load)
                        .then(|| self.notifications.take(self.navigation))
                        .flatten();
                    self.complete(id, pending, result);
                    if self.restored() {
                        if let Some(target) = activation {
                            self.activate_notification(target);
                        }
                    }
                    let ready: Vec<_> = self
                        .deferred_lists
                        .keys()
                        .filter(|scope| !self.creating(scope))
                        .cloned()
                        .collect();
                    for scope in ready {
                        if let Some((request, summaries)) = self.deferred_lists.remove(&scope) {
                            self.apply_summaries(request, &scope, summaries, false);
                        }
                    }
                    for index in 0..self.sessions.len() {
                        self.finish_relocation(index);
                        self.advance_queue(index);
                    }
                    self.schedule_details();
                    if wake_workers {
                        self.wake_swarm_followups();
                    }
                }
            }
            Event::Approvals(prompts) => {
                self.apply_rules(&prompts);
                if let Some(prompt) = prompts.iter().find(|p| {
                    self.preferences.input_needed
                        && !self.scoped_approval_pending(p)
                        && !self.approvals.contains(p)
                        && self.preferences.should_notify(self.visible_request(
                            &p.provider,
                            &p.project_path,
                            p.session_id.as_deref(),
                        ))
                }) {
                    self.request(
                        Command::Notify(Notification {
                            title: "Caelum · Approval needed".into(),
                            body: "A session needs your permission".into(),
                            target: notification_target(
                                &prompt.provider,
                                &prompt.project_path,
                                prompt.session_id.as_deref(),
                            ),
                        }),
                        Pending::Notify,
                    );
                }
                self.approvals = prompts;
                self.sync_user_wait_timers();
                self.wake_swarm_followups();
            }
            Event::Questions(prompts) => {
                if let Some(prompt) = prompts.iter().find(|p| {
                    self.preferences.input_needed
                        && !self.questions.contains(p)
                        && self.preferences.should_notify(self.visible_request(
                            &p.provider,
                            &p.project_path,
                            Some(&p.session_id),
                        ))
                }) {
                    self.request(
                        Command::Notify(Notification {
                            title: "Caelum · Question".into(),
                            body: "A session needs your answer".into(),
                            target: notification_target(
                                &prompt.provider,
                                &prompt.project_path,
                                Some(&prompt.session_id),
                            ),
                        }),
                        Pending::Notify,
                    );
                }
                self.questions = prompts;
                self.sync_user_wait_timers();
                self.wake_swarm_followups();
            }
            Event::Codex(event) => self.provider_event(
                &event.project_path,
                Provider::Codex,
                &event.method,
                &event.params,
            ),
            Event::OpenCode(mut event) => {
                if let Some(data) = event.data.as_object_mut() {
                    if let Some(id) = event.id {
                        data.insert("_event_id".into(), id.into());
                    }
                    if let Some(created) = event.created {
                        data.insert("_created".into(), created.into());
                    }
                }
                self.provider_event(
                    &event.project_path,
                    Provider::OpenCode,
                    &event.event_type,
                    &event.data,
                )
            }
            Event::Antigravity(mut event) => {
                if let Some(data) = event.params.as_object_mut() {
                    if let Some(session_id) = event.session_id.as_deref() {
                        data.entry("sessionId".to_owned())
                            .or_insert_with(|| Value::String(session_id.to_owned()));
                    }
                    data.entry("_projectPath".to_owned())
                        .or_insert_with(|| Value::String(event.project_path.clone()));
                }
                self.provider_event(
                    &event.project_path,
                    Provider::Antigravity,
                    &event.method,
                    &event.params,
                )
            }
        }
    }

    pub(super) fn branch_update(&mut self, update: caelum_protocol::SessionBranchUpdate) {
        let branches: std::collections::BTreeSet<_> = update
            .branch
            .iter()
            .chain(update.branches.iter())
            .cloned()
            .collect();
        if let Some(session) = self.sessions.iter_mut().find(|s| {
            s.scope.project == update.project_path
                && s.scope.provider.as_str() == update.provider
                && s.remote_id.as_ref() == Some(&update.session_id)
        }) {
            session.details = Some(caelum_protocol::SessionDetails {
                branch: update.branch,
                branches: update.branches,
                branch_is_current: false,
                changes: None,
            });
        }
        for branch in branches {
            self.task(Task::Discover {
                project: update.project_path.clone(),
                branch,
            });
        }
    }

    fn visible_request(&self, provider: &str, project: &str, id: Option<&str>) -> bool {
        !self.window_background
            && !self.conversation_hidden
            && self.selected.is_some_and(|i| {
                let session = &self.sessions[i];
                session.scope.project == project
                    && session.scope.provider.as_str() == provider
                    && session.reading < 0.0
                    && id.is_none_or(|id| session.remote_id.as_deref() == Some(id))
            })
    }

    fn provider_event(&mut self, path: &str, provider: Provider, method: &str, data: &Value) {
        if provider == Provider::OpenCode && method == "session.moved" {
            self.opencode_moved(path, data);
            return;
        }
        if method == "filesystem.changed" && self.active_project.as_deref() == Some(path) {
            self.refresh_files();
            return;
        }
        if matches!(method, "session.deleted" | "thread/deleted") {
            let deleted = match provider {
                Provider::Codex => data["threadId"].as_str(),
                Provider::OpenCode => data["sessionID"].as_str(),
                Provider::Antigravity => data["sessionId"].as_str(),
            };
            if let Some(id) = deleted {
                let indices = self
                    .sessions
                    .iter()
                    .enumerate()
                    .filter(|(_, session)| {
                        session.scope.project == path
                            && session.scope.provider == provider
                            && session.remote_id.as_deref() == Some(id)
                    })
                    .map(|(index, _)| index)
                    .collect::<Vec<_>>();
                for index in indices {
                    self.forget_deleted_session(index);
                }
            }
            return;
        }
        let disconnected = matches!(
            method,
            "codex/processExited" | "server.disconnected" | "antigravity/processExited"
        );
        let id = match provider {
            Provider::Codex => data["threadId"].as_str().or(data["thread"]["id"].as_str()),
            Provider::OpenCode => data["sessionID"]
                .as_str()
                .or(data["session"]["id"].as_str()),
            Provider::Antigravity => data["sessionId"].as_str(),
        };
        let mut completed = Vec::new();
        let mut shells_completed = Vec::new();
        let mut titles_completed = Vec::new();
        let mut swarm_turns = Vec::new();
        let mut swarm_model = None;
        let mut notebook_text = None;
        let mut records = Vec::new();
        for (index, session) in self.sessions.iter_mut().enumerate() {
            if session.forgotten()
                || session.scope.project != path
                || session.scope.provider != provider
            {
                continue;
            }
            if disconnected {
                if session.swarm_worker() && session.working() {
                    swarm_turns.push((index, crate::application::swarm::Turn::Unconfirmed));
                }
                session.usage = Default::default();
                session.interrupt_side_question("Provider disconnected.");
                let first_disconnect = !session.disconnected;
                let recover =
                    first_disconnect && (session.working() || self.selected == Some(index));
                if first_disconnect {
                    session.cancel_history_read();
                }
                session.revision += 1;
                session.conversation.set_working(false);
                session.queue_paused = true;
                session.disconnected = true;
                session.error = Some(
                    "Provider disconnected. Refresh this session to reconnect and recover history."
                        .into(),
                );
                if recover && !session.submitting() && !session.loading() {
                    completed.push(index);
                }
                continue;
            }
            if id.is_none() || session.remote_id.as_deref() != id {
                continue;
            }
            if provider == Provider::OpenCode
                && method == "session.execution.failed"
                && session
                    .conversation
                    .failure
                    .is_stale(data["_created"].as_u64())
            {
                continue;
            }
            if let Some(id) = data["_event_id"].as_str() {
                if !session.seen_events.insert(id) {
                    continue;
                }
            }
            let was_working = session.working();
            let activity = session.conversation.activity;
            if method.starts_with("session.inbox.") {
                if let Some(item) = session.inbox.event(method, data) {
                    session.conversation.history(
                        provider,
                        &[serde_json::json!({"id": item.id, "type":"user", "text":item.text})],
                        false,
                    );
                }
            }
            if method == "session.shell.started" {
                session.shell_revision += 1;
                if let (Some(id), Some(command), Some(started_at)) = (
                    data["shell"]["id"].as_str(),
                    data["shell"]["command"].as_str(),
                    data["shell"]["time"]["started"].as_u64(),
                ) {
                    if !session.shells.iter().any(|s| s.id == id)
                        && !session
                            .conversation
                            .entries
                            .iter()
                            .any(|e| e.id == format!("opencode-shell-{id}") && e.complete())
                    {
                        session
                            .shells
                            .push(caelum_protocol::OpenCodeBackgroundShell {
                                id: id.into(),
                                command: command.into(),
                                started_at,
                            });
                    }
                }
            }
            if let Some(shell) =
                crate::application::conversation::shells::completed_id(method, data)
            {
                session.shell_revision += 1;
                let entry_id = format!("opencode-shell-{shell}");
                if session
                    .conversation
                    .entries
                    .iter()
                    .any(|e| e.id == entry_id && !e.complete())
                    || session.shells.iter().any(|s| s.id == shell)
                {
                    shells_completed.push(index);
                }
                session.shells.retain(|s| s.id != shell);
                if let (Some(checkout), Some(remote)) = (
                    self.services.checkouts.get_mut(&session.scope.project),
                    &session.remote_id,
                ) {
                    checkout
                        .shell_output
                        .remove(&(remote.clone(), shell.to_owned()));
                }
            }
            session.revision += 1;
            if matches!(
                method,
                "turn/started" | "session.execution.started" | "antigravity/turnStarted"
            ) {
                let options = session
                    .pending_prompt()
                    .map_or(&session.options, |prompt| &prompt.options);
                let agent = options.agent.clone();
                session.conversation.provider_started_with_agent(
                    agent,
                    crate::application::conversation::provider_started_at(data),
                );
            }
            session.conversation.apply(provider, method, data);
            if session.swarm_worker() {
                use crate::application::swarm::Turn;
                if method == "session.text.ended" {
                    notebook_text = data["text"]
                        .as_str()
                        .filter(|t| t.contains("NOTE #"))
                        .map(|text| (index, text));
                }
                if method == "session.step.started" {
                    if let (Some(provider), Some(id)) = (
                        data["model"]["providerID"].as_str(),
                        data["model"]["id"].as_str(),
                    ) {
                        swarm_model = Some((
                            index,
                            crate::application::swarm::Model {
                                id: Some(format!("{provider}/{id}")),
                                effort: data["model"]["variant"].as_str().map(str::to_owned),
                            },
                        ));
                    }
                }
                let turn = match method {
                    "session.step.started" | "session.inbox.delivered" => Some(Turn::Running),
                    "session.execution.succeeded" => Some(Turn::Complete),
                    "session.execution.interrupted" => Some(Turn::Interrupted),
                    "session.execution.failed" => Some(Turn::Failed(
                        session
                            .conversation
                            .failure
                            .notice()
                            .map_or_else(|| "Execution failed".into(), |n| n.message.clone()),
                    )),
                    _ => None,
                };
                if let Some(turn) = turn {
                    swarm_turns.push((index, turn));
                }
            }
            let model = match method {
                "turn/started" | "antigravity/turnStarted" | "session.execution.started" => session
                    .pending_prompt()
                    .and_then(|p| p.options.model.clone())
                    .or_else(|| session.options.model.clone())
                    .or_else(|| {
                        self.choices
                            .get(&session.scope)
                            .and_then(|c| c.default_model.clone())
                    }),
                _ => None,
            };
            if let Some(row) = session.usage.event(
                &session.scope,
                id.unwrap(),
                model.as_deref(),
                method,
                data,
                &session.conversation,
            ) {
                records.push(row);
            }
            if was_working != session.working() {
                session.record_activity(
                    data["_created"]
                        .as_u64()
                        .unwrap_or_else(crate::application::presentation::now),
                );
            }
            let awaiting_question = provider == Provider::Antigravity
                && method == "antigravity/turnCompleted"
                && data["awaitingQuestion"].as_bool().unwrap_or(false);
            let turn_succeeded = (provider == Provider::OpenCode
                && method == "session.execution.succeeded")
                || (provider == Provider::Codex
                    && method == "turn/completed"
                    && data["turn"]["error"].is_null()
                    && !matches!(
                        data["turn"]["status"].as_str(),
                        Some("failed" | "interrupted" | "cancelled")
                    ))
                || (provider == Provider::Antigravity
                    && method == "antigravity/turnCompleted"
                    && !awaiting_question
                    && data["error"].is_null()
                    && !matches!(
                        data["stopReason"].as_str(),
                        Some("cancelled" | "error" | "disconnected")
                    ));
            if turn_succeeded {
                session.title_state.completed_turn();
                titles_completed.push(index);
            }
            session.unread |= activity != session.conversation.activity;
            if matches!(
                method,
                "session.execution.failed" | "session.execution.interrupted"
            ) || (method == "turn/completed" && !data["turn"]["error"].is_null())
                || (method == "antigravity/turnCompleted" && !data["error"].is_null())
            {
                session.queue_paused = true;
            }
            if was_working && !session.working() && session.loaded() && !awaiting_question {
                completed.push(index);
            }
            if method == "error" || method == "permission.reply.failed" {
                session.error = Some(
                    data["error"]["message"]
                        .as_str()
                        .or(data["message"].as_str())
                        .unwrap_or("Provider request failed")
                        .into(),
                );
            }
            let title = data["thread"]["name"]
                .as_str()
                .or(data["session"]["title"].as_str())
                .or_else(|| {
                    if method == "thread/name/updated" {
                        data["threadName"].as_str()
                    } else if matches!(
                        method,
                        "session.title.updated"
                            | "session.updated"
                            | "session.renamed"
                            | "session_info_update"
                    ) {
                        data["title"].as_str()
                    } else {
                        None
                    }
                });
            if let Some(title) = title
                .and_then(|title| title.lines().map(str::trim).find(|line| !line.is_empty()))
                .filter(|_| !session.title_state.manual())
            {
                session.title = title.into();
                session.title_state.note_live_rename(self.next_request);
            }
        }
        if let Some((i, model)) = swarm_model {
            self.observe_swarm_model(i, model);
        }
        if disconnected && provider == Provider::OpenCode {
            self.disconnect_worker_mail(path);
        }
        if let Some((i, text)) = notebook_text {
            self.observe_explorer_notes(i, text);
        }
        for (i, turn) in swarm_turns {
            if method == "session.inbox.delivered"
                && !self.swarm_lead(i).is_some_and(|(lead, slot)| {
                    let w = &self.sessions[lead].swarm.run.as_ref().unwrap().workers[slot];
                    w.state.key().is_some_and(|key| {
                        data["inboxID"]
                            == crate::application::swarm::assignment_id(&key.id, w.attempt())
                    })
                })
            {
                continue;
            }
            self.swarm_turn(i, turn);
        }
        for row in records {
            self.record_usage(row);
        }
        for index in completed {
            if self.sessions[index].swarm_worker()
                && self.selected != Some(index)
                && !self.sessions[index].disconnected
            {
                continue;
            }
            if self.preferences.should_notify(
                self.selected == Some(index)
                    && !self.window_background
                    && !self.conversation_hidden
                    && self.sessions[index].reading < 0.0,
            ) && !self.sessions[index].disconnected
                && !self.sessions[index].swarm_worker()
            {
                self.request(
                    Command::Notify(Notification {
                        title: "Caelum · Session finished".into(),
                        body: self.sessions[index].title.clone(),
                        target: self.sessions[index].key(),
                    }),
                    Pending::Notify,
                );
            }
            self.refresh(index);
            self.discover_session_pull_requests(index);
        }
        for index in titles_completed {
            self.refresh_title(index);
        }
        if method.starts_with("session.inbox.") {
            self.wake_swarm_followups();
        }
        for index in shells_completed {
            if self.preferences.background_shells
                && self.preferences.should_notify(self.visible_request(
                    provider.as_str(),
                    path,
                    self.sessions[index].remote_id.as_deref(),
                ))
            {
                self.request(
                    Command::Notify(Notification {
                        title: "Caelum · Background command finished".into(),
                        body: self.sessions[index].title.clone(),
                        target: self.sessions[index].key(),
                    }),
                    Pending::Notify,
                );
            }
        }
        if matches!(
            method,
            "item/completed"
                | "turn/completed"
                | "antigravity/turnCompleted"
                | "tool_call_update"
                | "session.shell.ended"
                | "session.execution.succeeded"
                | "session.tool.success"
                | "session.tool.failed"
                | "session.execution.failed"
                | "session.execution.interrupted"
                | "filesystem.changed"
        ) {
            self.checkout_changed(path);
        }
    }
}

fn notification_target(provider: &str, project: &str, session: Option<&str>) -> Option<SessionKey> {
    Some(SessionKey {
        scope: Scope {
            project: project.into(),
            provider: Provider::ALL.into_iter().find(|p| p.as_str() == provider)?,
        },
        id: session?.into(),
    })
}
