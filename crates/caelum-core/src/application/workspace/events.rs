use super::{
    subagents::End,
    submission::{QuestionWait, Submission},
    Pending, Workspace,
};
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
                }
            }
            Event::Approvals(prompts) => {
                self.apply_rules(&prompts);
                if let Some(prompt) = prompts.iter().find(|p| {
                    self.preferences.input_needed
                        && !self.silent_request(
                            &p.provider,
                            &p.project_path,
                            p.session_id.as_deref(),
                        )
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
            }
            Event::Questions(prompts) => {
                if let Some(prompt) = prompts.iter().find(|p| {
                    self.preferences.input_needed
                        && !self.silent_request(&p.provider, &p.project_path, Some(&p.session_id))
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
                let previous = std::mem::replace(&mut self.questions, prompts);
                for index in 0..self.sessions.len() {
                    let session = &self.sessions[index];
                    if session.scope.provider != Provider::Antigravity
                        || matches!(session.question_wait, Some(QuestionWait::AnswerTurn(_)))
                    {
                        continue;
                    }
                    if self.has_question(session) {
                        self.sessions[index].question_wait = Some(QuestionWait::Form);
                    } else if previous.iter().any(|p| session.owns_question(p)) {
                        self.sessions[index].question_wait = None;
                        if !self.sessions[index].queue.is_empty() {
                            self.advance_queue(index);
                        }
                    }
                }
                self.sync_user_wait_timers();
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

    fn silent_request(&self, provider: &str, project: &str, id: Option<&str>) -> bool {
        self.sessions.iter().any(|s| {
            !s.interactive()
                && s.scope.provider.as_str() == provider
                && s.scope.project == project
                && s.remote_id.as_deref() == id
        })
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

    pub(super) fn provider_event(
        &mut self,
        path: &str,
        provider: Provider,
        method: &str,
        data: &Value,
    ) {
        if provider == Provider::OpenCode && matches!(method, "shell.exited" | "shell.deleted") {
            self.shell_event(path, method, data);
            return;
        }
        if provider == Provider::OpenCode && method == "agent.updated" {
            self.agents_updated(Scope {
                project: path.into(),
                provider,
            });
            return;
        }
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
        let mut outcome = method.strip_prefix("session.execution.").filter(|state| {
            provider == Provider::OpenCode
                && matches!(*state, "succeeded" | "failed" | "interrupted")
        });
        let mut completed = Vec::new();
        let mut advance = Vec::new();
        let mut shells_completed = Vec::new();
        let mut focus_updates = Vec::new();
        let mut records = Vec::new();
        let mut codex_parent = None;
        for (index, session) in self.sessions.iter_mut().enumerate() {
            if session.forgotten()
                || session.detached()
                || session.scope.project != path
                || session.scope.provider != provider
            {
                continue;
            }
            if disconnected {
                // A draft has no thread to resume. A pending Start resolves
                // through its own completion, including provider failures.
                if session.remote_id.is_none() {
                    continue;
                }
                session.focus.cancel_live();
                session.usage = Default::default();
                session.acp_commands = None;
                if matches!(session.submission, Submission::AwaitingAcpStop) {
                    session.submission = Submission::Idle;
                    session.cancel_priority();
                }
                session.question_wait = None;
                session.interrupt_side_question("Provider disconnected.");
                let first_disconnect = !session.disconnected;
                let recover =
                    first_disconnect && (session.working() || self.selected == Some(index));
                if first_disconnect {
                    session.attaching_events.clear();
                    session.cancel_history_read();
                    if provider == Provider::OpenCode {
                        session.shell_revision += 1;
                        if let Some(owner) = session.key() {
                            for shell in &session.shells {
                                self.services.invalidate_shell(&owner, &shell.id);
                            }
                        }
                    }
                }
                session.revision += 1;
                session.conversation.set_working(false);
                session.pause_queue();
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
            if provider == Provider::Antigravity {
                match method {
                    "available_commands_update" => {
                        session.acp_commands =
                            Some(crate::antigravity::protocol::parse_available_commands(data));
                        continue;
                    }
                    "config_option_update" | "current_mode_update" => {
                        if !session.options_dirty {
                            crate::antigravity::protocol::update_options(
                                &mut session.options,
                                data,
                            );
                        }
                        continue;
                    }
                    _ => {}
                }
            }
            if session.external == Some(super::ExternalSession::Connecting) {
                if session.loading() {
                    session
                        .attaching_events
                        .push((method.to_owned(), data.clone()));
                }
                continue;
            }
            if session.external.is_some() && session.disconnected {
                continue;
            }
            if provider == Provider::Codex && session.conversation.stale_codex_turn(method, data) {
                continue;
            }
            let codex_failure = provider == Provider::Codex
                && method == "turn/completed"
                && !data["turn"]["error"].is_null();
            if (codex_failure
                || outcome == Some("failed")
                || (outcome.is_some() && session.is_subagent()))
                && session
                    .conversation
                    .failure
                    .is_stale(data["_created"].as_u64())
            {
                outcome = None;
                continue;
            }
            if let Some(id) = data["_event_id"].as_str() {
                if !session.seen_events.insert(id) {
                    continue;
                }
            }
            let was_working = session.working();
            let replacing_turn = session.stopping() && session.priority.is_some();
            if method == "antigravity/turnCompleted" {
                if data["stopReason"] == "disconnected" {
                    session.cancel_priority();
                }
                if matches!(session.submission, Submission::AwaitingAcpStop) {
                    session.submission = Submission::Idle;
                    if session.priority.is_some() {
                        advance.push(index);
                    }
                }
            }
            let activity = session.conversation.activity;
            if method.starts_with("session.inbox.") {
                let had_items = !session.inbox.items.is_empty();
                if let Some(item) = session.inbox.event(method, data) {
                    session.conversation.history(
                        provider,
                        &[serde_json::json!({"id": item.id, "type":"user", "text":item.text})],
                        false,
                    );
                }
                if method == "session.inbox.cancelled"
                    && had_items
                    && session.inbox.items.is_empty()
                    && !session.queue.is_empty()
                {
                    advance.push(index);
                }
            }
            if method == "session.shell.started" {
                session.shell_started(&data["shell"]);
            }
            let finished_shell =
                crate::application::conversation::shells::completed_id(method, data);
            if let Some(shell) = finished_shell {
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
                // Retries may report another start for the same running turn.
                if !was_working {
                    session.focus.cancel_live();
                }
                session.focus.saved = None;
                focus_updates.push((index, false));
            }
            session.conversation.apply(provider, method, data);
            if provider == Provider::Codex
                && crate::application::conversation::codex_agent_activity(method, data)
            {
                codex_parent = Some(index);
            }
            if matches!(method, "thread/tokenUsage/updated" | "usage_update") {
                session.conversation.usage_model = session
                    .usage
                    .active_model()
                    .map(str::to_owned)
                    .or_else(|| session.options.model.clone());
            }
            if let Some(id) = finished_shell {
                session.retire_shell(
                    &mut self.services,
                    id,
                    &crate::opencode::ShellEnd::Released,
                    "",
                );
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
            if method == "session.execution.started" && provider == Provider::OpenCode {
                session.usage.execution_enabled = crate::telemetry::execution_enabled(
                    path,
                    self.project_roots.get(path).map(String::as_str),
                );
            }
            if let Some(row) = session.usage.event(
                &session.scope,
                id.unwrap(),
                model.as_deref(),
                method,
                data,
                &session.conversation,
            ) {
                records.push((index, row));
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
            if awaiting_question {
                session.question_wait.get_or_insert(QuestionWait::Form);
            } else if matches!(
                method,
                "antigravity/turnStarted" | "antigravity/turnCompleted"
            ) {
                session.question_wait = None;
            }
            if provider == Provider::OpenCode
                && matches!(
                    method,
                    "session.execution.succeeded"
                        | "session.execution.failed"
                        | "session.execution.interrupted"
                        | "session.tool.success"
                )
            {
                session.background_dirty = true;
            }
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
                focus_updates.push((index, true));
            } else if matches!(
                method,
                "session.execution.failed"
                    | "session.execution.interrupted"
                    | "turn/completed"
                    | "antigravity/turnCompleted"
            ) {
                session.focus.cancel_live();
                if !awaiting_question && !replacing_turn {
                    session.pause_queue();
                }
            } else if method == "session.text.ended"
                || (method == "item/completed" && data["item"]["type"] == "agentMessage")
                || (provider == Provider::Antigravity && method == "tool_call")
            {
                focus_updates.push((index, false));
            }
            session.unread |= activity != session.conversation.activity;
            if was_working
                && !session.working()
                && session.loaded()
                && !awaiting_question
                && !replacing_turn
            {
                completed.push(index);
            }
            // Codex may send the same error just before the terminal turn notice.
            if codex_failure
                && session.error.as_deref() == data["turn"]["error"]["message"].as_str()
            {
                session.error = None;
            }
            if method == "permission.reply.failed"
                || (method == "error"
                    && !(provider == Provider::Codex && data["willRetry"] == true))
            {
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
        if let Some(parent) = codex_parent {
            self.reconcile_codex_children(parent);
        }
        // Cancellation can finish after the local request has already completed.
        for index in advance {
            self.advance_queue(index);
        }
        // A parent can be open even if the child has never been selected.
        if let (Some(child), Some(outcome), Some(at)) = (id, outcome, data["_created"].as_u64()) {
            self.subagent_finished(path, child, End::OpenCode(outcome), at);
        }
        if provider == Provider::Codex && method == "turn/completed" {
            if let Some(child) = id {
                let at = data["_created"]
                    .as_u64()
                    .unwrap_or_else(crate::application::presentation::now);
                self.subagent_finished(path, child, End::Codex(&data["turn"]), at);
            }
        }
        for (index, mut row) in records {
            (row.pr, row.pr_branch) = self.turn_pull_request(&self.sessions[index]);
            self.record_usage(row);
        }
        for index in completed {
            let is_subagent = self.sessions[index].is_subagent();
            let waiting_on_subagents =
                crate::application::subagents::running(&self.sessions[index].conversation.entries)
                    > 0;
            if !is_subagent
                && !waiting_on_subagents
                && self.preferences.should_notify(
                    self.selected == Some(index)
                        && !self.window_background
                        && !self.conversation_hidden
                        && self.sessions[index].reading < 0.0,
                )
                && !self.sessions[index].disconnected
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
        for (index, finished) in focus_updates {
            if self.sessions[index].external.is_some() {
                continue;
            }
            if finished && self.focus_model(&self.sessions[index].scope).is_none() {
                self.refresh_title(index);
            } else {
                self.refresh_focus(index, finished);
            }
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
