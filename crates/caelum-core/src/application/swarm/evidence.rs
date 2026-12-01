use super::{task::TaskResult, Phase, Role, Run, Turn, Worker, WorkerState};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

const REPORT_CHARS: usize = 1600;

/// The saved excerpt and the current attempt's receipt are bounded independently.
#[derive(Clone, Debug)]
pub struct FinalReport {
    pub(crate) excerpt: String,
    receipt: Receipt,
}

#[derive(Clone, Debug)]
enum Receipt {
    Missing,
    Obsolete,
    Accepted(Arc<str>),
    Blocked(String),
}

impl FinalReport {
    pub(crate) fn read(slot: usize, attempt: u32, text: &str) -> Self {
        Self::read_parts(slot, attempt, std::iter::once(text))
    }

    pub(crate) fn read_parts<'a>(
        slot: usize,
        attempt: u32,
        parts: impl Iterator<Item = &'a str> + Clone,
    ) -> Self {
        let tag = format!("#{}.", slot + 1);
        let mut receipt = Receipt::Missing;
        let mut excerpt = String::new();
        let mut remaining = REPORT_CHARS;
        for part in parts.clone().filter(|s| !s.is_empty()) {
            if remaining == 0 {
                break;
            }
            if !excerpt.is_empty() {
                excerpt.push('\n');
                remaining -= 1;
            }
            for c in part.chars().take(remaining) {
                excerpt.push(c);
                remaining -= 1;
            }
        }
        for line in parts.flat_map(str::lines).map(str::trim) {
            let Some((kind @ ("ACCEPTED" | "BLOCKED"), rest)) = line.split_once(' ') else {
                continue;
            };
            let Some((v, evidence)) = rest.strip_prefix(&tag).and_then(|s| s.split_once(':'))
            else {
                continue;
            };
            if v.parse::<u32>().ok() != Some(attempt) {
                receipt = Receipt::Obsolete;
                continue;
            }
            let evidence = evidence.trim();
            if !matches!(evidence, "" | "concrete evidence" | "reason") {
                let evidence: String = evidence.chars().take(REPORT_CHARS).collect();
                receipt = if kind == "ACCEPTED" {
                    Receipt::Accepted(evidence.into())
                } else {
                    Receipt::Blocked(evidence)
                };
                break;
            }
        }
        Self { excerpt, receipt }
    }

    pub(crate) fn obsolete(&self) -> bool {
        matches!(self.receipt, Receipt::Obsolete)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Recovery {
    Queued,
    Checking,
    Attention(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum WorkerAction {
    Retry,
    Recover,
    Wait(&'static str),
}

impl Worker {
    pub fn recovery(&self) -> Option<&Recovery> {
        match &self.task.as_ref()?.result {
            TaskResult::Recovery(r) => Some(r),
            _ => None,
        }
    }

    pub(super) fn recovering(&self) -> bool {
        matches!(self.recovery(), Some(Recovery::Queued | Recovery::Checking))
    }

    pub(crate) fn missing_receipt(&self) -> bool {
        self.task
            .as_ref()
            .is_some_and(|t| t.result == TaskResult::Pending)
            && matches!(
                self.state,
                WorkerState::Child {
                    turn: Turn::Complete,
                    ..
                }
            )
    }

    pub(crate) fn recover(&mut self, state: Recovery) {
        self.task
            .as_mut()
            .expect("evidence belongs to a task")
            .result = TaskResult::Recovery(state);
    }

    pub(super) fn interrupt_recovery(&mut self, reason: &str) {
        if self.recovering() {
            self.recover(Recovery::Attention(reason.into()));
        }
    }

    pub(crate) fn observe_receipt(&mut self, report: &FinalReport) -> bool {
        let Some(t) = self.task.as_mut() else {
            return false;
        };
        if !matches!(t.result, TaskResult::Pending | TaskResult::Recovery(_)) {
            return false;
        }
        t.result = match &report.receipt {
            Receipt::Accepted(e) => TaskResult::Accepted(e.clone()),
            Receipt::Blocked(e) => TaskResult::Blocked(e.clone()),
            _ => return false,
        };
        true
    }

    pub fn evidence_detail(&self) -> Option<&str> {
        match &self.task.as_ref()?.result {
            TaskResult::Accepted(s) => Some(s),
            TaskResult::Blocked(s) | TaskResult::Recovery(Recovery::Attention(s)) => Some(s),
            _ => None,
        }
    }

    pub(crate) fn recovery_prompt(&self, slot: usize) -> String {
        let t = self.task.as_ref().unwrap();
        let tag = format!("#{}.{}", slot + 1, t.attempt);
        format!("Recover the missing evidence for your finished assignment {tag}: {}.\n\
            Acceptance criterion: {}\nOriginal report: {}\n\nUse only evidence already established in this session. \
            Do not repeat the assignment, edit files or invent a check. Return one line: \
            `ACCEPTED {tag}:` followed by the actual path, check result or commit that meets the criterion, \
            or `BLOCKED {tag}:` followed by what could not be verified.", self.title, t.acceptance, self.report)
    }
}

impl Run {
    pub(crate) fn queue_evidence(&mut self, slot: usize) -> bool {
        if !matches!(self.phase, Phase::Ready { .. } | Phase::Paused { .. })
            || self.worker_retired(slot)
            || !self.workers[slot].missing_receipt()
        {
            return false;
        }
        self.workers[slot].recover(Recovery::Queued);
        if self.workers[slot].role == Role::Explore {
            if let Some(book) = &mut self.notebook {
                book.round += 1;
            }
        }
        self.record(Some(slot), "Queued evidence request");
        true
    }

    pub(crate) fn free_slots(&self) -> usize {
        let active = self
            .workers
            .iter()
            .enumerate()
            .filter(|(slot, w)| {
                self.mailbox.get(*slot).is_some()
                    || matches!(
                        w.state,
                        WorkerState::Preparing
                            | WorkerState::Child {
                                turn: Turn::Assigned | Turn::Running,
                                ..
                            }
                    )
                    || w.recovery() == Some(&Recovery::Checking)
            })
            .count();
        self.setup.effective_concurrency().saturating_sub(active)
    }
}
