use serde::{Deserialize, Serialize};

use super::Workspace;

pub const MIN_BACKOFF_MS: u64 = 15_000;
pub const MAX_BACKOFF_MS: u64 = 15 * 60_000;
pub const MAX_AUTO_RETRIES: u8 = 8;

/// Why a session's queue is waiting before automatically resuming.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AutoResumeReason {
    RateLimited {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reset_at_ms: Option<u64>,
    },
    Offline,
}

/// Active waiting phase for rate-limited or offline queued turns.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WaitingResume {
    pub attempt: u64,
    pub reason: AutoResumeReason,
    pub resume_at_ms: u64,
    pub retries: u8,
    pub detail: String,
}

impl WaitingResume {
    pub fn remaining_ms(&self, now_ms: u64) -> u64 {
        self.resume_at_ms.saturating_sub(now_ms)
    }

    pub fn is_rate_limited(&self) -> bool {
        matches!(self.reason, AutoResumeReason::RateLimited { .. })
    }
}

/// Mutually exclusive lifecycle phases for automatic queue resumption (persisted wire form).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AutoResume {
    #[default]
    Idle,
    Waiting(WaitingResume),
}

impl AutoResume {
    pub fn is_idle(&self) -> bool {
        matches!(self, Self::Idle)
    }

    pub fn waiting(&self) -> Option<&WaitingResume> {
        match self {
            Self::Waiting(waiting) => Some(waiting),
            Self::Idle => None,
        }
    }
}

/// Type-safe queue & auto-resume controller state.
/// Makes illegal combinations (waiting while unpaused, stale retry counters) unrepresentable.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum QueueState {
    #[default]
    Active,
    Paused,
    Waiting(WaitingResume),
    Retrying {
        retries: u8,
    },
}

impl QueueState {
    pub fn is_paused(&self) -> bool {
        matches!(self, Self::Paused | Self::Waiting(_))
    }

    pub fn waiting(&self) -> Option<&WaitingResume> {
        match self {
            Self::Waiting(waiting) => Some(waiting),
            _ => None,
        }
    }

    pub fn retries(&self) -> u8 {
        match self {
            Self::Waiting(waiting) => waiting.retries,
            Self::Retrying { retries } => *retries,
            Self::Active | Self::Paused => 0,
        }
    }

    pub fn auto_resume(&self) -> AutoResume {
        match self {
            Self::Waiting(waiting) => AutoResume::Waiting(waiting.clone()),
            _ => AutoResume::Idle,
        }
    }
}

/// Result of advancing auto-resume deadlines at a given timestamp.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AutoResumePoll {
    pub resumed: usize,
    pub next_deadline_ms: Option<u64>,
}

pub fn backoff_ms(retries: u8) -> u64 {
    let shift = u32::from(retries.min(6));
    MIN_BACKOFF_MS
        .saturating_mul(1u64 << shift)
        .min(MAX_BACKOFF_MS)
}

/// Classifies a provider or transport error as rate-limited or offline when auto-resume applies.
pub fn classify_retryable_error(error: &str, now_ms: u64) -> Option<AutoResumeReason> {
    let lower = error.to_ascii_lowercase();
    let is_rate_limit = [
        "rate limit",
        "rate_limit",
        "ratelimit",
        "too many requests",
        "429",
        "quota",
        "usage limit",
        "capacity",
        "overloaded",
        "retry after",
        "retry-after",
        "try again in",
    ]
    .iter()
    .any(|needle| lower.contains(needle));

    if is_rate_limit {
        let reset_at_ms = parse_retry_delay_ms(&lower).map(|delay| now_ms.saturating_add(delay));
        return Some(AutoResumeReason::RateLimited { reset_at_ms });
    }

    let is_offline = [
        "offline",
        "network",
        "connection refused",
        "connection reset",
        "dns",
        "failed to lookup",
        "temporary failure in name resolution",
        "timed out",
        "timeout",
        "unreachable",
        "broken pipe",
        "econnreset",
        "enotfound",
        "etimedout",
        "econnrefused",
        "no internet",
        "socket hang up",
        "tls handshake",
    ]
    .iter()
    .any(|needle| lower.contains(needle));

    if is_offline {
        return Some(AutoResumeReason::Offline);
    }
    None
}

fn parse_retry_delay_ms(lower: &str) -> Option<u64> {
    if let Some(rest) = lower
        .split("retry-after:")
        .nth(1)
        .or_else(|| lower.split("retry after ").nth(1))
        .or_else(|| lower.split("try again in ").nth(1))
        .or_else(|| lower.split("resets in ").nth(1))
    {
        if let Some(ms) = parse_duration_fragment(rest.trim()) {
            return Some(ms);
        }
    }
    None
}

fn parse_duration_fragment(fragment: &str) -> Option<u64> {
    let mut total_ms = 0u64;
    let mut matched = false;
    let mut chars = fragment.chars().peekable();
    while let Some(&ch) = chars.peek() {
        if ch.is_ascii_digit() {
            let mut num = 0u64;
            while let Some(&d) = chars.peek().filter(|c| c.is_ascii_digit()) {
                num = num
                    .saturating_mul(10)
                    .saturating_add(u64::from(d as u8 - b'0'));
                chars.next();
            }
            while chars.peek().is_some_and(|c| c.is_ascii_whitespace()) {
                chars.next();
            }
            let mut unit = String::new();
            while let Some(&u) = chars.peek().filter(|c| c.is_ascii_alphabetic()) {
                unit.push(u);
                chars.next();
            }
            let unit_ms = match unit.as_str() {
                "h" | "hr" | "hrs" | "hour" | "hours" => 3_600_000,
                "m" | "min" | "mins" | "minute" | "minutes" => 60_000,
                "s" | "sec" | "secs" | "second" | "seconds" | "" => 1_000,
                _ => break,
            };
            total_ms = total_ms.saturating_add(num.saturating_mul(unit_ms));
            matched = true;
            while chars
                .peek()
                .is_some_and(|c| c.is_ascii_whitespace() || matches!(c, ',' | '.'))
            {
                chars.next();
            }
        } else {
            break;
        }
    }
    matched.then_some(total_ms).filter(|&ms| ms > 0)
}

impl Workspace {
    /// Schedules an auto-resume waiting phase for a failed submission when eligible.
    pub(super) fn schedule_auto_resume(&mut self, index: usize, error: &str, now_ms: u64) -> bool {
        let Some(mut reason) = classify_retryable_error(error, now_ms) else {
            return false;
        };
        if let AutoResumeReason::RateLimited { reset_at_ms } = &mut reason {
            if reset_at_ms.is_none() {
                *reset_at_ms = self.cached_quota_reset_ms(index, now_ms);
            }
        }
        let retries = self.sessions[index].queue_state.retries();
        if retries >= MAX_AUTO_RETRIES {
            self.sessions[index].queue_state = QueueState::Paused;
            self.sessions[index].error = Some(format!(
                "Auto-resume paused after {MAX_AUTO_RETRIES} attempts: {error}"
            ));
            return false;
        }
        let resume_at_ms = match reason {
            AutoResumeReason::RateLimited {
                reset_at_ms: Some(reset),
            } if reset > now_ms => reset,
            _ => now_ms.saturating_add(backoff_ms(retries)),
        };
        self.next_request += 1;
        let attempt = self.next_request;
        let session = &mut self.sessions[index];
        session.queue_state = QueueState::Waiting(WaitingResume {
            attempt,
            reason,
            resume_at_ms,
            retries,
            detail: error.to_owned(),
        });
        session.error = None;
        true
    }

    fn cached_quota_reset_ms(&self, index: usize, now_ms: u64) -> Option<u64> {
        let session = self.sessions.get(index)?;
        let usage = self
            .services
            .checkouts
            .get(&session.scope.project)?
            .usage
            .get(&session.scope.provider)?;
        for window in ["rolling", "weekly", "monthly"] {
            let bucket = &usage["go"][window];
            if bucket["limited"] == true {
                if let Some(reset) = bucket["resetsAt"].as_u64().filter(|&ts| ts > now_ms) {
                    return Some(reset);
                }
            }
        }
        None
    }

    /// Manually retries a waiting auto-resume queue immediately, invalidating any pending timer.
    pub fn retry_auto_resume(&mut self, index: usize) -> bool {
        let Some(session) = self.sessions.get_mut(index) else {
            return false;
        };
        if !session.queue_state.is_paused() {
            return false;
        }
        session.error = None;
        self.resume_queue(index);
        true
    }

    /// Cancels scheduled auto-resume while keeping queued turns paused for manual review.
    pub fn cancel_auto_resume(&mut self, index: usize) -> bool {
        let Some(session) = self.sessions.get_mut(index) else {
            return false;
        };
        if session.queue_state.waiting().is_none() {
            return false;
        }
        session.queue_state = QueueState::Paused;
        true
    }

    /// Triggers auto-resume only if the attempt identity matches the active waiting phase.
    pub fn trigger_auto_resume_attempt(&mut self, index: usize, attempt: u64, now_ms: u64) -> bool {
        let Some(waiting) = self
            .sessions
            .get(index)
            .and_then(|s| s.queue_state.waiting())
            .cloned()
        else {
            return false;
        };
        if waiting.attempt != attempt || now_ms < waiting.resume_at_ms {
            return false;
        }
        let session = &mut self.sessions[index];
        if session.queue.is_empty()
            || session.archived()
            || session.forgotten()
            || session.working()
            || session.submitting()
        {
            session.queue_state = if session.queue.is_empty() {
                QueueState::Active
            } else {
                QueueState::Paused
            };
            return false;
        }
        session.queue_state = QueueState::Retrying {
            retries: waiting.retries.saturating_add(1),
        };
        session.error = None;
        self.resume_queue_inner(index);
        true
    }

    /// Advances all due auto-resume deadlines and returns the next scheduled deadline, if any.
    pub fn poll_auto_resume(&mut self, now_ms: u64) -> AutoResumePoll {
        let mut due = Vec::new();
        let mut next_deadline_ms: Option<u64> = None;

        for (index, session) in self.sessions.iter_mut().enumerate() {
            let Some(waiting) = session.queue_state.waiting() else {
                continue;
            };
            if session.queue.is_empty() || session.archived() || session.forgotten() {
                session.queue_state = QueueState::Active;
                continue;
            }
            if session.working() || session.submitting() {
                continue;
            }
            if now_ms >= waiting.resume_at_ms {
                due.push((index, waiting.attempt));
            } else {
                next_deadline_ms = Some(match next_deadline_ms {
                    Some(prev) => prev.min(waiting.resume_at_ms),
                    None => waiting.resume_at_ms,
                });
            }
        }

        let mut resumed = 0;
        for (index, attempt) in due {
            if self.trigger_auto_resume_attempt(index, attempt, now_ms) {
                resumed += 1;
            }
        }

        AutoResumePoll {
            resumed,
            next_deadline_ms,
        }
    }
}
