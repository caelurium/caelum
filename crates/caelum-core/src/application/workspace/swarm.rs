use super::{Pending, Session, Workspace};
use crate::application::{
    swarm::{
        branch, Assignment, AssignmentContents, Model, Operation, Outcome, Phase, Review, Role,
        Run, Setup, Turn, WorkerState,
    },
    Command, Provider, Reply, Scope,
};
use caelum_protocol::{ProjectInfo, SessionOrigin};
use std::sync::Arc;

mod evidence;
mod lifecycle;
mod mail;
mod notebook;
mod pool;
mod workers;

pub(super) enum Step {
    MailSent(usize, String),
    MailRead {
        slot: usize,
        message: String,
        again: bool,
    },
    Evidence(usize, u32),
    Lead,
    Plan,
    Confirm(Role),
    GroupReport(usize, u64),
    Notebook(crate::application::swarm::NotebookPage),
    Worker(usize),
    Reconnect(usize, u32),
    Review,
    Verify(usize),
    LegacyHandoff(usize),
}

pub(super) struct Request {
    index: usize,
    id: String,
    scope: Scope,
    step: Step,
}

impl Request {
    pub(super) fn creating_lead(&self, scope: &Scope) -> bool {
        matches!(self.step, Step::Lead) && &self.scope == scope
    }
    pub(super) fn provisioning(&self, child: &str) -> bool {
        matches!(self.step,Step::Worker(slot) if child==format!("ses_swarm{}w{slot}",self.id))
    }
}

impl Session {
    pub fn swarm_active(&self) -> bool {
        self.swarm.run.as_ref().is_some_and(|r| r.active())
    }

    pub fn swarm_worker(&self) -> bool {
        matches!(self.origin, Some(SessionOrigin::Orchestration { .. }))
    }

    fn run_mut(&mut self) -> &mut Run {
        Arc::make_mut(self.swarm.run.as_mut().expect("verified swarm"))
    }
}

impl Workspace {
    pub fn can_start_swarm(&self, index: usize) -> bool {
        self.sessions.get(index).is_some_and(|s| {
            s.scope.provider == Provider::OpenCode
                && s.scope.provider_available()
                && !s.unbound
                && !s.swarm_worker()
                && s.swarm.run.is_none()
                && s.can_send()
                && !s.control_busy()
                && !s.deleting()
                && !s.commanding()
                && s.queue.is_empty()
                && s.inbox.items.is_empty()
                && !self.needs_input(s)
        })
    }

    pub fn start_swarm(&mut self, index: usize, goal: String, setup: Setup) -> Result<(), String> {
        setup.validate(&goal)?;
        self.validate_runners(index, &setup)?;
        if !self.can_start_swarm(index) {
            return Err("Start a swarm from an idle OpenCode project session.".into());
        }
        let session = &mut self.sessions[index];
        let goal = goal.trim().to_owned();
        let started = crate::application::presentation::now();
        session.record_activity(started);
        if session.remote_id.is_none() {
            session.title = goal
                .lines()
                .next()
                .unwrap_or(&goal)
                .chars()
                .take(64)
                .collect();
        }
        let mut run = Run {
            mailbox: Default::default(),
            notebook: None,
            paused_runners: Default::default(),
            retired_runners: Default::default(),
            handoffs: Vec::new(),
            id: uuid::Uuid::new_v4().simple().to_string(),
            started,
            title: None,
            goal,
            setup,
            phase: Phase::Planning,
            workers: Vec::new(),
            activity: Vec::new(),
            explorer_confirmation: None,
            writer_confirmation: None,
        };
        run.record(None, "Lead is dividing the goal into assignments");
        session.swarm.run = Some(Arc::new(run));
        session.swarm.review = Review::Idle;
        if session.remote_id.is_some() {
            self.plan_swarm(index);
        } else {
            let command = Command::Start(session.scope.clone(), session.options.clone());
            self.swarm_request(index, Step::Lead, command);
        }
        Ok(())
    }

    fn swarm_request(&mut self, index: usize, step: Step, command: Command) -> u64 {
        let s = &self.sessions[index];
        self.request(
            command,
            Pending::Swarm(Request {
                index,
                id: s.swarm.run.as_ref().unwrap().id.clone(),
                scope: s.scope.clone(),
                step,
            }),
        )
    }

    fn plan_swarm(&mut self, index: usize) {
        let s = &self.sessions[index];
        let r = s.swarm.run.as_ref().unwrap();
        let op = Operation::Plan {
            lead: s.key().unwrap(),
            id: r.id.clone(),
            goal: r.goal.clone(),
            setup: r.setup.clone(),
            directory: self.preferences.worktree_directory.clone(),
        };
        self.swarm_request(index, Step::Plan, Command::Swarm(Box::new(op)));
    }

    pub(super) fn dispatch_swarm(&mut self, index: usize) {
        if self.sessions[index]
            .swarm
            .run
            .as_ref()
            .unwrap()
            .queued_mail()
        {
            self.sessions[index].run_mut().settle_offers();
        }
        self.request_group_report(index);
        let s = &self.sessions[index];
        let Some(lead) = s.key() else { return };
        let run = s.swarm.run.as_ref().unwrap();
        if !matches!(run.phase, Phase::Ready { .. }) {
            return;
        }
        let rate_limited = self
            .swarm_children(index)
            .into_iter()
            .enumerate()
            .filter_map(|(slot, child)| child.filter(|_| !run.worker_retired(slot)))
            .any(|c| self.sessions[c].conversation.retrying());
        if rate_limited {
            return;
        }
        self.dispatch_evidence(index, &lead);
        let run = self.sessions[index].swarm.run.as_ref().unwrap();
        let Phase::Ready { base, reader } = &run.phase else {
            return;
        };
        let slots_free = run.free_slots();
        if slots_free == 0 {
            return;
        }
        let brief_due = run.brief_due();
        let mut eligible: Vec<_> = run
            .workers
            .iter()
            .enumerate()
            .filter(|(slot, w)| {
                w.state == WorkerState::Queued
                    && run.wait_reason(*slot).is_none()
                    && !(brief_due && w.task.is_none())
                    && run
                        .setup
                        .placement(*slot)
                        .is_none_or(|r| !run.paused_runners.contains(&r.project))
            })
            .collect();
        eligible.sort_by_key(|(_, w)| !w.has_prerequisites());
        let jobs: Vec<_> = eligible
            .into_iter()
            .take(slots_free)
            .filter_map(|(slot, w)| {
                Some((
                    slot,
                    Operation::Create {
                        lead: run.owner(slot, &lead)?,
                        id: run.id.clone(),
                        slot,
                        role: w.role,
                        model: w.model.clone(),
                        base: base.clone(),
                        reader: if run.setup.pool.is_empty() {
                            reader.clone()
                        } else {
                            None
                        },
                        directory: self.preferences.worktree_directory.clone(),
                    },
                ))
            })
            .collect();
        if brief_due {
            self.request_stage_confirmation(index, Role::Explore);
        }
        for (slot, op) in jobs {
            self.sessions[index].run_mut().workers[slot].state = WorkerState::Preparing;
            self.swarm_request(index, Step::Worker(slot), Command::Swarm(Box::new(op)));
        }
        self.dispatch_mail(index, &lead);
    }

    pub(super) fn request_stage_confirmation(&mut self, index: usize, stage: Role) {
        let Some(s) = self.sessions.get(index) else {
            return;
        };
        let Some(lead) = s.key() else { return };
        let Some(run) = s.swarm.run.as_ref() else {
            return;
        };
        if self.pending.values().any(|p| {
            matches!(
                p,
                Pending::Swarm(req) if req.index == index && req.id == run.id && matches!(req.step, Step::Confirm(st) if st == stage)
            )
        }) {
            return;
        }
        let mut reports = String::new();
        for (slot, w) in run.workers.iter().enumerate() {
            if w.role != stage || w.report.trim().is_empty() {
                continue;
            }
            let snippet: String = w.report.trim().chars().take(1_000).collect();
            reports.push_str(&format!("\n\n### #{:02} {}\n{snippet}", slot + 1, w.title));
        }
        if reports.is_empty() {
            return;
        }
        let prompt = match stage {
            Role::Explore => {
                let writers = run
                    .workers
                    .iter()
                    .enumerate()
                    .filter(|(_, w)| w.role == Role::Write)
                    .map(|(n, w)| format!("- #{:02} {}: {}", n + 1, w.title, w.brief))
                    .collect::<Vec<_>>()
                    .join("\n");
                format!(
                    "You are the lead orchestrator reviewing completed explorer reports. \
                     Do not call tools or edit files. Confirm which findings are actionable, drop weak/duplicate claims, \
                     and write concise, concrete implementation guidance for the writers (file paths, root causes, and priorities).\n\n\
                     Swarm goal: {}\n\nPlanned writers:\n{writers}\n\nExplorer reports:{reports}",
                    run.goal
                )
            }
            Role::Write => format!(
                "You are the lead orchestrator reviewing completed writer reports at the end of a swarm run. \
                 Do not call tools or edit files. Confirm what was completed, call out any remaining gaps, risks, \
                 or overlapping changes, and summarize next steps concisely.\n\n\
                 Swarm goal: {}\n\nWriter reports:{reports}",
                run.goal
            ),
        };
        let notice = match stage {
            Role::Explore => "Orchestrator reviewing explorer findings",
            Role::Write => "Orchestrator reviewing completed writer changes",
        };
        self.sessions[index].run_mut().record(None, notice);
        self.swarm_request(
            index,
            Step::Confirm(stage),
            Command::Swarm(Box::new(Operation::Confirm {
                lead,
                stage,
                prompt,
            })),
        );
    }

    fn finish_stage_confirmation(&mut self, i: usize, stage: Role, result: Result<Reply, String>) {
        let text = match result {
            Ok(Reply::Swarm(out)) => match *out {
                Outcome::Confirmation(returned, text) if returned == stage => text,
                _ => String::new(),
            },
            Err(e) => {
                self.sessions[i]
                    .run_mut()
                    .record(None, format!("Orchestrator confirmation skipped: {e}"));
                String::new()
            }
            _ => String::new(),
        };
        let session = &mut self.sessions[i];
        let run = Arc::make_mut(session.swarm.run.as_mut().expect("verified swarm"));
        run.finish_confirmation(stage, text, &mut session.conversation);
        if stage == Role::Explore {
            self.dispatch_swarm(i);
            self.review_settled_swarm(i);
        }
    }

    pub(super) fn review_settled_swarm(&mut self, i: usize) {
        let run = self.sessions[i].swarm.run.as_ref().unwrap();
        if !run.active()
            && matches!(run.phase, Phase::Ready { .. } | Phase::Paused { .. })
            && run.writer_confirmation.is_none()
            && run
                .workers
                .iter()
                .any(|w| w.role == Role::Write && !w.report.trim().is_empty())
        {
            let stage = if run.brief_due() {
                Role::Explore
            } else {
                Role::Write
            };
            self.request_stage_confirmation(i, stage);
        }
    }

    fn register_swarm_checkout(&mut self, index: usize, project: ProjectInfo) {
        if crate::remote::native::runner_project(&project.path) {
            return;
        }
        let root = self
            .group_path(&self.sessions[index].scope.project)
            .to_owned();
        self.project_roots.insert(project.path.clone(), root);
        self.managed_worktrees.insert(project.path);
    }

    pub(super) fn complete_swarm(&mut self, n: u64, req: Request, result: Result<Reply, String>) {
        let i = req.index;
        let session = &self.sessions[i];
        if session.forgotten()
            || session.scope != req.scope
            || session.swarm.run.as_ref().is_none_or(|r| r.id != req.id)
        {
            return;
        }
        if matches!(req.step, Step::Review) {
            if matches!(&self.sessions[i].swarm.review,Review::Gathering(g) if g.pending.contains_key(&n))
            {
                self.finish_pool_review(i, n, result);
                return;
            }
            if matches!(session.swarm.review, Review::Loading(id) if id == n) {
                self.sessions[i].swarm.review = match result {
                    Ok(Reply::Swarm(out)) => match *out {
                        Outcome::Changes(c) => Review::Loaded(c),
                        _ => Review::Failed("Unexpected review response".into()),
                    },
                    other => Review::Failed(
                        other
                            .err()
                            .unwrap_or_else(|| "Unexpected review response".into()),
                    ),
                };
            }
            return;
        }
        if matches!(
            session.swarm.run.as_ref().unwrap().phase,
            Phase::Stopped { .. }
        ) {
            return;
        }
        match req.step {
            Step::MailSent(slot, message) => self.finish_mail_send(i, slot, &message, result),
            Step::MailRead {
                slot,
                message,
                again,
            } => self.finish_mail_read(i, slot, &message, again, result),
            Step::Evidence(slot, attempt) => self.finish_evidence(i, slot, attempt, result),
            Step::Notebook(page) => self.finish_notebook_page(i, page, result),
            Step::GroupReport(slot, round) => self.finish_group_report(i, slot, round, result),
            Step::Verify(index) => self.finish_runner(i, index, result),
            Step::LegacyHandoff(index) => self.finish_handoff(i, index, result),
            Step::Reconnect(slot, attempt) => {
                if session
                    .swarm
                    .run
                    .as_ref()
                    .unwrap()
                    .workers
                    .get(slot)
                    .is_some_and(|w| w.attempt() == attempt)
                {
                    self.finish_swarm_reconnect(i, slot, result);
                }
            }
            Step::Confirm(stage) => self.finish_stage_confirmation(i, stage, result),
            Step::Lead | Step::Plan => {
                if session.swarm.run.as_ref().unwrap().phase != Phase::Planning {
                    return;
                }
                match (req.step, result) {
                    (Step::Lead, Ok(Reply::Session(s)))
                        if s.key.scope == req.scope && session.remote_id.is_none() =>
                    {
                        self.sessions[i].remote_id = Some(s.key.id);
                        self.plan_swarm(i);
                        return;
                    }
                    (Step::Plan, Ok(Reply::Swarm(out))) => {
                        if let Outcome::Plan {
                            title,
                            base,
                            reader,
                            workers,
                        } = *out
                        {
                            if let Some(ref title) = title {
                                let current = self.sessions[i].title.trim();
                                if current.is_empty()
                                    || current == "OpenCode session"
                                    || current == "New session"
                                {
                                    self.sessions[i].title = title.clone();
                                }
                            }
                            let run = self.sessions[i].run_mut();
                            run.title = title;
                            run.notebook = crate::application::swarm::Notebook::for_plan(&workers);
                            run.workers = workers;
                            if !run.setup.pool.is_empty() {
                                self.verify_pool(i, base);
                                return;
                            }
                            run.phase = Phase::Ready {
                                base,
                                reader: reader.as_ref().map(|p| p.path.clone()),
                            };
                            run.record(None, format!("Assigned {} tasks", run.workers.len()));
                            if let Some(p) = reader {
                                self.register_swarm_checkout(i, p);
                            }
                            self.dispatch_swarm(i);
                            return;
                        }
                    }
                    (_, Err(e)) => {
                        self.sessions[i].run_mut().phase = Phase::Failed(e);
                        return;
                    }
                    _ => {}
                }
                self.sessions[i].run_mut().phase =
                    Phase::Failed("Unexpected swarm planning response".into());
            }
            Step::Worker(slot) => {
                let run = session.swarm.run.as_ref().unwrap();
                if !matches!(run.phase, Phase::Ready { .. } | Phase::Paused { .. })
                    || run
                        .workers
                        .get(slot)
                        .is_none_or(|w| w.state != WorkerState::Preparing)
                {
                    return;
                }
                let w = &run.workers[slot];
                let attempt = w.attempt();
                let role = w.role;
                let prompt = run.assignment(slot);
                let expected = run.setup.placement(slot).map(|r| {
                    format!(
                        "{}/{}/{}",
                        r.project,
                        run.id,
                        if w.role == Role::Explore {
                            "explore".to_owned()
                        } else {
                            format!("worker-{:02}", slot + 1)
                        }
                    )
                });
                let prepared = result.and_then(|reply| match reply {
                    Reply::Swarm(out) => match *out {
                        Outcome::Created {
                            fresh,
                            project,
                            key,
                            options,
                        } if key.scope.provider == Provider::OpenCode
                            && key.scope.project == project.path
                            && expected.as_ref().is_none_or(|p| p == &project.path)
                            && key.id == format!("ses_swarm{}w{slot}", req.id) =>
                        {
                            Ok((project, key, options, fresh))
                        }
                        _ => Err("Unexpected worker identity".into()),
                    },
                    _ => Err("Unexpected worker response".into()),
                });
                match prepared {
                    Ok((project, key, options, fresh)) => {
                        let title = w.title.clone();
                        let run = self.sessions[i].run_mut();
                        run.workers[slot].model = Model {
                            id: options.model.clone(),
                            effort: options.effort.clone(),
                        };
                        run.workers[slot].state = WorkerState::Child {
                            key: key.clone(),
                            turn: if fresh {
                                Turn::Assigned
                            } else {
                                Turn::Unconfirmed
                            },
                        };
                        run.record(Some(slot), "Assigned to OpenCode");
                        self.register_swarm_checkout(i, project);
                        let child = self
                            .sessions
                            .iter()
                            .position(|s| s.key().as_ref() == Some(&key))
                            .unwrap_or_else(|| {
                                let mut s = Session::new(key.scope.clone());
                                s.remote_id = Some(key.id.clone());
                                self.sessions.push(s);
                                self.sessions.len() - 1
                            });
                        let s = &mut self.sessions[child];
                        if fresh && !s.working() {
                            s.history = Default::default();
                        }
                        s.title = title;
                        s.options = options;
                        s.origin = Some(SessionOrigin::Orchestration {
                            orchestration_id: req.id,
                            task_id: slot.to_string(),
                        });
                        if !fresh {
                            self.reconnect_swarm(i);
                        } else if !self.assign_swarm_worker(child, prompt, role, attempt) {
                            self.swarm_turn(
                                child,
                                Turn::Failed("Worker could not accept its assignment".into()),
                            );
                        } else if let Some(book) = self.sessions[i]
                            .run_mut()
                            .notebook
                            .as_mut()
                            .filter(|_| role == Role::Explore)
                        {
                            book.seed(slot);
                        }
                    }
                    Err(e) => {
                        let run = self.sessions[i].run_mut();
                        run.workers[slot].state = WorkerState::Failed(e.clone());
                        run.record(Some(slot), e);
                    }
                }
                self.dispatch_swarm(i);
            }
            Step::Review => unreachable!(),
        }
    }

    fn assign_swarm_worker(
        &mut self,
        child: usize,
        assignment: Assignment,
        role: Role,
        attempt: u32,
    ) -> bool {
        let prompt = crate::application::QueuedPrompt {
            text: assignment.text,
            options: self.sessions[child].options.clone(),
            provider_command: false,
        };
        self.submit_prompt(
            child,
            prompt,
            super::submission::Origin::Swarm(role, attempt, assignment.contents),
        )
    }

    pub(super) fn swarm_assignment_accepted(
        &mut self,
        child: usize,
        attempt: u32,
        contents: AssignmentContents,
    ) {
        if let Some((i, slot)) = self.swarm_lead(child) {
            self.sessions[i]
                .run_mut()
                .assignment_accepted(slot, attempt, contents);
        }
    }

    pub fn review_swarm(&mut self, i: usize) {
        let Some(s) = self.sessions.get(i) else {
            return;
        };
        let Some(run) = &s.swarm.run else { return };
        let Some(base) = run.base() else { return };
        if s.swarm.review.loading() {
            return;
        }
        if !run.setup.pool.is_empty() {
            self.review_pool(i);
            return;
        }
        let writers = run
            .workers
            .iter()
            .enumerate()
            .filter(|(_, w)| w.role == Role::Write)
            .filter_map(|(n, w)| {
                Some((
                    n,
                    w.state.key()?.scope.project.clone(),
                    branch(&run.id, Some(n)),
                ))
            })
            .collect();
        let op = Operation::Review {
            project: s.scope.project.clone(),
            base: base.into(),
            writers,
        };
        let req = self.swarm_request(i, Step::Review, Command::Swarm(Box::new(op)));
        self.sessions[i].swarm.review = Review::Loading(req);
    }
}
