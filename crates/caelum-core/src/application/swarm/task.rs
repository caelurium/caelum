use super::{messages::Admission, Run, Turn, Worker, WorkerState};
use serde::{Deserialize, Serialize};
use std::{collections::VecDeque, fmt::Write, sync::Arc};

pub(crate) fn assignment_id(child: &str, attempt: u32) -> String {
    if attempt == 1 {
        format!("msg_{child}_assignment")
    } else {
        format!("msg_{child}_assignment{attempt}")
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Task {
    pub(super) acceptance: String,
    /// Zero-based worker slots within the same run.
    pub(super) prerequisites: Vec<usize>,
    pub(super) attempt: u32,
    pub(super) result: TaskResult,
    #[serde(default, skip_serializing_if = "VecDeque::is_empty")]
    pub(super) admissions: VecDeque<Admission>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum TaskResult {
    Pending,
    Accepted(Arc<str>),
    Blocked(String),
}

pub(crate) enum Observation {
    Recorded,
    Unchanged,
    Obsolete,
}

impl Task {
    pub(super) fn planned(acceptance: String, numbers: Vec<usize>) -> Result<Self, String> {
        let prerequisites = numbers
            .into_iter()
            .map(|n| n.checked_sub(1))
            .collect::<Option<_>>()
            .ok_or("Prerequisite numbers start at 1.")?;
        Ok(Self {
            acceptance,
            prerequisites,
            attempt: 1,
            result: TaskResult::Pending,
            admissions: VecDeque::new(),
        })
    }

    pub(crate) fn retry(&mut self, attempt: u32) {
        self.attempt = attempt;
        self.result = TaskResult::Pending;
    }

    pub(crate) fn observe(&mut self, slot: usize, report: &str) -> Observation {
        let mut observation = Observation::Unchanged;
        let tag = format!("#{}.", slot + 1);
        for line in report.lines().map(str::trim) {
            let Some((kind, rest)) = line.split_once(' ') else {
                continue;
            };
            let Some((attempt, evidence)) = rest.strip_prefix(&tag).and_then(|s| s.split_once(':'))
            else {
                continue;
            };
            if !matches!(kind, "ACCEPTED" | "BLOCKED") {
                continue;
            }
            if attempt.parse::<u32>().ok() != Some(self.attempt) {
                observation = Observation::Obsolete;
                continue;
            }
            let evidence = evidence.trim();
            if evidence.is_empty() || self.result != TaskResult::Pending {
                return Observation::Unchanged;
            }
            if matches!(evidence, "concrete evidence" | "reason") {
                continue;
            }
            self.result = if kind == "ACCEPTED" {
                TaskResult::Accepted(evidence.into())
            } else {
                TaskResult::Blocked(evidence.to_owned())
            };
            return Observation::Recorded;
        }
        observation
    }
}

impl Worker {
    pub(crate) fn has_prerequisites(&self) -> bool {
        self.task
            .as_ref()
            .is_some_and(|t| !t.prerequisites.is_empty())
    }

    pub(crate) fn attempt(&self) -> u32 {
        self.task.as_ref().map_or(1, |t| t.attempt)
    }

    pub fn evidence_blocker(&self) -> Option<&'static str> {
        match self.task.as_ref()?.result {
            TaskResult::Accepted(_) => None,
            TaskResult::Pending => Some("Missing evidence"),
            TaskResult::Blocked(_) => Some("Blocked"),
        }
    }

    pub(super) fn accepted(&self) -> bool {
        self.task.as_ref().map_or_else(
            || {
                matches!(
                    self.state,
                    WorkerState::Child {
                        turn: Turn::Complete,
                        ..
                    }
                )
            },
            |t| matches!(t.result, TaskResult::Accepted(_)),
        )
    }

    pub fn retryable(&self) -> bool {
        match self.state {
            WorkerState::Failed(_)
            | WorkerState::Child {
                turn: Turn::Failed(_) | Turn::Interrupted | Turn::Undelivered,
                ..
            } => !self.accepted(),
            WorkerState::Child {
                turn: Turn::Complete,
                ..
            } => self.evidence_blocker().is_some(),
            _ => false,
        }
    }
}

pub(super) fn validate(workers: &[Worker]) -> Result<(), String> {
    if workers.iter().all(|w| w.task.is_none()) {
        return Ok(());
    }
    if workers.len() > super::MAX_WORKERS {
        return Err("Too many tasks in the plan.".into());
    }
    for (slot, worker) in workers.iter().enumerate() {
        let Some(task) = &worker.task else {
            return Err(
                "Every assignment in a dependency plan needs an acceptance criterion.".into(),
            );
        };
        if task.acceptance.trim().is_empty() || task.acceptance.len() > 1024 || task.attempt == 0 {
            return Err(format!(
                "Invalid acceptance criterion or attempt for assignment #{}.",
                slot + 1
            ));
        }
        for (i, &n) in task.prerequisites.iter().enumerate() {
            if n >= workers.len() || n == slot || task.prerequisites[..i].contains(&n) {
                return Err(format!(
                    "Invalid prerequisite for assignment #{}.",
                    slot + 1
                ));
            }
        }
    }
    let mut released = vec![false; workers.len()];
    for _ in 0..workers.len() {
        let mut progress = false;
        for (slot, w) in workers.iter().enumerate() {
            if !released[slot]
                && w.task
                    .as_ref()
                    .unwrap()
                    .prerequisites
                    .iter()
                    .all(|&n| released[n])
            {
                released[slot] = true;
                progress = true;
            }
        }
        if !progress {
            break;
        }
    }
    if released.contains(&false) {
        return Err(
            "The plan contains an invalid or circular dependency. No dependent worker can start."
                .into(),
        );
    }
    Ok(())
}

impl Run {
    pub(crate) fn waiting_on(&self, slot: usize) -> impl Iterator<Item = usize> + '_ {
        self.workers[slot]
            .task
            .iter()
            .flat_map(|t| t.prerequisites.iter().copied())
            .filter(|&n| !self.workers.get(n).is_some_and(Worker::accepted))
    }

    pub fn wait_reason(&self, slot: usize) -> Option<&'static str> {
        let w = self.workers.get(slot)?;
        if w.task.is_some() {
            self.waiting_on(slot).next().map(|_| "Waiting for evidence")
        } else {
            (w.role == super::Role::Write && self.explorers_pending())
                .then_some("Waiting on explorers")
        }
    }

    pub(super) fn task_prompt(
        &self,
        slot: usize,
        attempt: u32,
        prompt: &mut String,
        included: &mut Vec<(usize, u32)>,
    ) {
        let Some(t) = &self.workers[slot].task else {
            return;
        };
        let tag = format!("#{}.{attempt}", slot + 1);
        let _ = write!(
            prompt,
            "\n\nAcceptance criterion: {}\nAt the start of your final report, write one line \
             `ACCEPTED {tag}: concrete evidence` if you meet the criterion, or `BLOCKED {tag}: reason` \
             otherwise. Cite actual paths, check results or a commit as appropriate.",
            t.acceptance
        );
        if !t.prerequisites.is_empty() {
            let _ = write!(
                prompt,
                "\n\nAccepted prerequisite reports for run {} at base {}. \
                These are findings; other workers' edits are not present in your checkout.",
                self.id,
                self.base().unwrap_or_default()
            );
        }
        for &n in &t.prerequisites {
            let upstream = &self.workers[n];
            if let Some(Task {
                result: TaskResult::Accepted(evidence),
                attempt,
                ..
            }) = &upstream.task
            {
                included.push((n, *attempt));
                let _ = write!(
                    prompt,
                    "\n#{}.{} {}: {}",
                    n + 1,
                    attempt,
                    upstream.title,
                    evidence
                );
                if upstream.role == super::Role::Write {
                    let _ = write!(
                        prompt,
                        " ({} on {})",
                        super::branch(&self.id, Some(n)),
                        self.setup
                            .placement(n)
                            .map_or("lead runner", |r| r.name.as_str())
                    );
                }
            }
        }
    }
}
