use super::{branch, changes, Operation, Outcome, Role, Setup, Worker, WorkerState};
use crate::application::{Options, Provider, ProviderRuntime, Scope, SessionKey};
use serde::Deserialize;
use std::collections::HashSet;

impl Operation {
    pub(crate) fn owner_mut(&mut self) -> &mut String {
        match self {
            Self::Verify { project, .. } => project,
            Self::Evidence { child, .. }
            | Self::DeliverQuestions { child, .. }
            | Self::InspectMail { child, .. }
            | Self::Handoff { child, .. }
            | Self::Notebook { child, .. }
            | Self::GroupReport { child, .. } => &mut child.scope.project,
            Self::Plan { lead, .. }
            | Self::Create { lead, .. }
            | Self::Reconnect { lead, .. }
            | Self::Confirm { lead, .. } => &mut lead.scope.project,
            Self::Review { project, .. } => project,
        }
    }

    pub(crate) fn map_related(
        &mut self,
        mut map: impl FnMut(&mut String) -> Result<(), String>,
    ) -> Result<(), String> {
        match self {
            Self::Verify { .. }
            | Self::DeliverQuestions { .. }
            | Self::InspectMail { .. }
            | Self::Evidence { .. }
            | Self::Handoff { .. }
            | Self::Confirm { .. }
            | Self::Notebook { .. }
            | Self::GroupReport { .. } => {}
            Self::Reconnect { child, .. } => map(&mut child.scope.project)?,
            Self::Create {
                reader, directory, ..
            } => {
                directory.clear();
                if let Some(p) = reader {
                    map(p)?;
                }
            }
            Self::Plan { directory, .. } => directory.clear(),
            Self::Review { writers, .. } => {
                for (_, p, _) in writers {
                    map(p)?;
                }
            }
        }
        Ok(())
    }
    pub(crate) fn execute(&self, rt: &ProviderRuntime) -> Result<Outcome, String> {
        match self {
            Self::DeliverQuestions {
                child,
                parent,
                attempt,
                revision,
                text,
            } => {
                let message = format!("msg_{}_mail{attempt}v{revision}", child.id);
                rt.opencode
                    .route_handoff(child, parent, Role::Explore, &message, text, false)
                    .map(|_| Outcome::QuestionsSent)
                    .map_err(|e| e.to_string())
            }
            Self::InspectMail {
                child,
                parent,
                role,
                message,
            } => rt
                .opencode
                .inspect_worker_mail(child, parent, *role, message)
                .map(Outcome::Mail)
                .map_err(|e| e.to_string()),
            Self::Evidence {
                child,
                parent,
                role,
                prompt,
            } => rt
                .opencode
                .worker_context_reply(child, parent, *role, prompt)
                .map(Outcome::Evidence)
                .map_err(|e| e.to_string()),
            Self::Notebook {
                child,
                parent,
                attempt,
                revision,
                text,
            } => rt
                .opencode
                .steer_explorer(child, parent, *attempt, *revision, text)
                .map(|()| Outcome::NotebookSent)
                .map_err(|e| e.to_string()),
            Self::GroupReport {
                child,
                parent,
                prompt,
            } => rt
                .opencode
                .explorer_group_report(child, parent, prompt)
                .map(|text| Outcome::Confirmation(Role::Explore, text))
                .map_err(|e| e.to_string()),
            Self::Verify {
                project,
                run,
                base,
                setup,
                index,
            } => super::pool::verify(rt, project, run, base, setup, *index),
            Self::Handoff {
                child,
                parent,
                role,
                message,
                text,
                lookup,
            } => {
                rt.vm
                    .as_ref()
                    .ok_or("A pool handoff requires its remote runner.")?;
                rt.opencode
                    .route_handoff(child, parent, *role, message, text, *lookup)
                    .map(Outcome::Handoff)
                    .map_err(|e| e.to_string())
            }
            Self::Reconnect {
                lead,
                child,
                role,
                slot,
                attempt,
            } => {
                let (turn, report) = rt
                    .opencode
                    .reconnect_swarm_child(lead, child, *role, *slot, *attempt)
                    .map_err(|e| e.to_string())?;
                Ok(Outcome::Reconnected {
                    key: child.clone(),
                    turn,
                    report,
                })
            }
            Self::Plan {
                lead,
                id,
                goal,
                setup,
                directory,
            } => {
                setup.validate(goal)?;
                let project = &lead.scope.project;
                let vm = rt.vm.as_deref();
                if let Some(r) = setup.pool.first() {
                    let origin = changes::read(vm, project, &["remote", "get-url", "origin"])?;
                    if !crate::remote::github_slug(&origin)
                        .is_some_and(|slug| slug.eq_ignore_ascii_case(&r.repository))
                    {
                        return Err(
                            "The orchestrator and pool must use the same repository.".into()
                        );
                    }
                }
                let base = changes::read(vm, project, &["rev-parse", "--verify", "HEAD^{commit}"])?;
                let files = changes::read(vm, project, &["ls-tree", "--name-only", &base])?;
                let readers = setup.workers - setup.writers;
                let prompt = format!(
                    "You are writing assignment briefs for other agents. Do not execute the goal, \
                     call tools or inspect files. Your entire response must be a single JSON object.\n\n\
                     Swarm goal:\n{goal}\n\nRepository entries: {}\n\
                     Give a concise 3–6 word `title` summarizing the swarm goal. Give exactly {} distinct \
                     `assignments`. The first {readers} are read-only explorers; the last {} \
                     are writers. For every assignment give a measurable `acceptance` criterion and \
                     `depends_on`: a JSON array of 1-based assignment numbers whose final evidence it \
                     needs. Use [] for independent work. Avoid cycles. Accepted evidence is passed \
                     to dependents; edits remain in the originating worktree. Caelum provisions \
                     the worktrees before dispatch. Use paths relative to the worker's current directory; \
                     do not tell workers to create worktrees, switch branches, or enter the lead checkout. \
                     Give writers disjoint ownership. Each worker starts with \
                     fresh context. Return only JSON like \
                     {{\"title\":\"Short Swarm Title\",\"assignments\":[{{\"title\":\"...\",\"brief\":\"...\",\"acceptance\":\"...\",\"depends_on\":[]}}]}}.",
                    files.chars().take(8192).collect::<String>(), setup.workers, setup.writers
                );
                let answer = rt
                    .opencode
                    .generate_from_context(project, &lead.id, &prompt)
                    .map_err(|e| e.to_string())?;
                if answer.trim().is_empty() {
                    return Err("The lead returned no assignment text. Choose another lead model or try planning again in a new session.".into());
                }
                let (title, mut workers) = plan_response(&answer, setup)?;
                if !setup.pool.is_empty() {
                    return Ok(Outcome::Plan {
                        title,
                        base,
                        reader: None,
                        workers,
                    });
                }
                let (explorer, writer) = rt
                    .opencode
                    .swarm_models(lead, setup)
                    .map_err(|e| e.to_string())?;
                for w in &mut workers {
                    w.model = if w.role == Role::Write {
                        writer.clone()
                    } else {
                        explorer.clone()
                    };
                }
                let reader = (readers > 0)
                    .then(|| {
                        if let Some(vm) = vm {
                            let path = vm.provision_worker(&branch(id, None), &base)?;
                            return Ok(crate::projects::Project::vm_path(path.as_ref()).info());
                        }
                        rt.worktrees
                            .create(project, &branch(id, None), &base, directory)
                            .map(|t| t.project)
                            .map_err(|e| e.to_string())
                    })
                    .transpose()?;
                Ok(Outcome::Plan {
                    title,
                    base,
                    reader,
                    workers,
                })
            }
            Self::Create {
                lead,
                id,
                slot,
                role,
                model,
                base,
                reader,
                directory,
            } => {
                let path = match role {
                    Role::Explore => {
                        if let Some(vm) = &rt.vm {
                            let path = vm.provision_worker(&branch(id, None), base)?;
                            if reader.as_ref().is_some_and(|r| r != &path) {
                                return Err("Reader checkout changed.".into());
                            }
                            path
                        } else {
                            reader.clone().ok_or("Missing swarm reading checkout")?
                        }
                    }
                    Role::Write => {
                        writer_checkout(rt, lead, &branch(id, Some(*slot)), base, directory)?
                    }
                };
                let child_id = format!("ses_swarm{id}w{slot}");
                let (info, fresh) = rt
                    .opencode
                    .create_swarm_child(lead, &path, &child_id, *role, model)
                    .map_err(|e| {
                        format!(
                            "{} · {e}",
                            branch(id, (*role == Role::Write).then_some(*slot))
                        )
                    })?;
                let child = info.session;
                Ok(Outcome::Created {
                    fresh,
                    key: SessionKey {
                        scope: Scope {
                            provider: Provider::OpenCode,
                            project: info.project.path.clone(),
                        },
                        id: child.id,
                    },
                    project: info.project,
                    options: Options {
                        model: child.model,
                        effort: child.effort,
                        agent: child.agent,
                        permissions: None,
                    },
                })
            }
            Self::Review {
                project,
                base,
                writers,
            } => changes::review_on(rt.vm.as_deref(), project, base, writers).map(Outcome::Changes),
            Self::Confirm {
                lead,
                stage,
                prompt,
            } => {
                let answer = rt
                    .opencode
                    .generate_from_context(&lead.scope.project, &lead.id, prompt)
                    .map_err(|e| e.to_string())?;
                Ok(Outcome::Confirmation(*stage, answer.trim().to_owned()))
            }
        }
    }
}

fn writer_checkout(
    rt: &ProviderRuntime,
    lead: &SessionKey,
    branch: &str,
    base: &str,
    directory: &str,
) -> Result<String, String> {
    if let Some(vm) = &rt.vm {
        return vm.provision_worker(branch, base);
    }
    let project = &lead.scope.project;
    let list = rt
        .worktrees
        .list(project, directory)
        .map_err(|e| e.to_string())?
        .ok_or("Swarm needs a Git repository")?;
    if let Some(t) = list
        .worktrees
        .into_iter()
        .find(|t| t.branch.as_deref() == Some(branch))
    {
        if !t.available || changes::git(&t.project.path, &["rev-parse", "HEAD"])? != base {
            return Err(format!("Previously provisioned worktree {branch} has changed; inspect it before continuing."));
        }
        return Ok(t.project.path);
    }
    rt.worktrees
        .create(project, branch, base, directory)
        .map(|t| t.project.path)
        .map_err(|e| e.to_string())
}

pub(super) fn plan_response(
    answer: &str,
    setup: &Setup,
) -> Result<(Option<String>, Vec<Worker>), String> {
    #[derive(Deserialize)]
    struct Assignment {
        title: String,
        brief: String,
        acceptance: String,
        depends_on: Vec<usize>,
    }
    #[derive(Deserialize)]
    struct PlanObject {
        #[serde(default)]
        title: Option<String>,
        assignments: Vec<Assignment>,
    }
    let text = answer.trim();
    let text = text
        .strip_prefix("```json")
        .or_else(|| text.strip_prefix("```"))
        .and_then(|s| s.strip_suffix("```"))
        .unwrap_or(text)
        .trim();
    let invalid = || {
        format!("The lead must return {} distinct assignments, each with a title, brief, acceptance criterion and depends_on list. No workers were started.", setup.workers)
    };
    if text.len() > 256 * 1024 {
        return Err(invalid());
    }
    let (raw_title, items): (Option<String>, Vec<Assignment>) =
        if let Ok(plan) = serde_json::from_str::<PlanObject>(text) {
            (plan.title, plan.assignments)
        } else {
            (None, serde_json::from_str(text).map_err(|_| invalid())?)
        };
    let swarm_title = raw_title
        .map(|t| t.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|t| !t.is_empty() && t.len() <= 120);
    if items.len() != setup.workers {
        return Err(invalid());
    }
    let mut names = HashSet::new();
    let workers = items
        .into_iter()
        .enumerate()
        .map(|(i, a)| {
            let title = a.title.trim();
            let brief = a.brief.trim();
            if title.is_empty()
                || title.len() > 240
                || brief.is_empty()
                || brief.len() > 4096
                || !names.insert(title.to_lowercase())
            {
                return Err(invalid());
            }
            let role = if i < setup.workers - setup.writers {
                Role::Explore
            } else {
                Role::Write
            };
            Ok(Worker {
                task: Some(super::Task::planned(a.acceptance, a.depends_on)?),
                title: title.into(),
                brief: brief.into(),
                role,
                model: setup.model(role).clone(),
                state: WorkerState::Queued,
                report: String::new(),
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    super::task::validate(&workers)?;
    Ok((swarm_title, workers))
}

#[cfg(test)]
pub(super) fn assignments(answer: &str, setup: &Setup) -> Result<Vec<Worker>, String> {
    plan_response(answer, setup).map(|(_, workers)| workers)
}
