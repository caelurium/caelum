use super::{resonance::execution, Meter, Record};
use crate::{
    application::{Conversation, EntryKind, Provider, Scope},
    remote::{native, Speaker, Thread},
};
use caelum_protocol::StatsProvider;
use serde_json::Value;

#[derive(Default)]
pub(crate) struct Tracking {
    active: Option<Active>,
    latest: Option<TurnUsage>,
    pub(crate) execution_enabled: bool,
}

/// Numeric snapshot of the current or most recently metered turn in this process.
#[derive(Clone, Copy)]
pub struct TurnUsage {
    pub duration_ms: u64,
    pub output: Option<u64>,
    pub cost_usd: Option<f64>,
}

impl TurnUsage {
    fn new(duration_ms: u64, meter: Option<&Meter>, model: &str) -> Self {
        Self {
            duration_ms,
            output: meter.map(|m| m.output),
            cost_usd: meter.and_then(|m| m.cost.or_else(|| m.price(model))),
        }
    }
}

struct Active {
    id: String,
    started: u64,
    model: String,
    meter: Option<Meter>,
    last_total: Option<u64>,
    steps: u64,
    execution: Option<Box<execution::Tracker>>,
}

impl Tracking {
    pub(crate) fn active_model(&self) -> Option<&str> {
        self.active
            .as_ref()
            .map(|t| t.model.as_str())
            .filter(|id| *id != "Provider default")
    }

    pub(crate) fn snapshot(&self, now: u64) -> Option<TurnUsage> {
        self.active
            .as_ref()
            .map(|active| {
                TurnUsage::new(
                    now.saturating_sub(active.started),
                    active.meter.as_ref(),
                    &active.model,
                )
            })
            .or(self.latest)
    }

    pub(crate) fn event(
        &mut self,
        scope: &Scope,
        session: &str,
        model: Option<&str>,
        method: &str,
        v: &Value,
        conversation: &Conversation,
    ) -> Option<Record> {
        match method {
            "turn/started" | "antigravity/turnStarted" | "session.execution.started" => {
                let at = at(v);
                let id = v["turn"]["id"]
                    .as_str()
                    .or(v["turnId"].as_str())
                    .or(v["executionID"].as_str())
                    .or(v["_event_id"].as_str())
                    .map(str::to_owned)
                    .unwrap_or_else(|| at.to_string());
                if self
                    .active
                    .as_ref()
                    .is_none_or(|a| a.started <= at && a.id != id)
                {
                    self.active = Some(Active {
                        id,
                        started: at,
                        model: v["model"]
                            .as_str()
                            .or(v["model"]["id"].as_str())
                            .or(v["modelID"].as_str())
                            .or(v["turn"]["model"].as_str())
                            .or(model)
                            .filter(|id| !id.is_empty())
                            .unwrap_or("Provider default")
                            .into(),
                        meter: None,
                        last_total: None,
                        steps: 0,
                        execution: (self.execution_enabled
                            && method == "session.execution.started")
                            .then(Box::default),
                    });
                }
                return None;
            }
            "session.step.first-token"
            | "session.tool.input.started"
            | "session.tool.called"
            | "session.tool.success"
            | "session.tool.failed"
            | "session.compaction.started"
                if self.execution_enabled => {}
            "session.step.started"
            | "session.step.ended"
            | "thread/tokenUsage/updated"
            | "antigravity/turnUsage"
            | "session.execution.succeeded"
            | "session.execution.failed"
            | "session.execution.interrupted"
            | "turn/completed"
            | "antigravity/turnCompleted" => {}
            _ => return None,
        }
        let active = self.active.as_mut()?;
        if v["turnId"]
            .as_str()
            .or(v["turn"]["id"].as_str())
            .or(v["executionID"].as_str())
            .is_some_and(|id| id != active.id)
            || v["_created"].as_u64().is_some_and(|at| at < active.started)
        {
            return None;
        }
        if let Some(tracker) = &mut active.execution {
            tracker.observe(method, v);
        }
        match method {
            "thread/tokenUsage/updated" => {
                let usage = &v["tokenUsage"];
                let total = usage["total"]["totalTokens"].as_u64();
                if total.is_none() || total > active.last_total {
                    active.add(Meter::inclusive(&usage["last"]));
                    active.last_total = total;
                }
            }
            "antigravity/turnUsage" => active.meter = Meter::inclusive(&v["usage"]),
            "session.step.started" | "session.step.ended" => {
                if let Some(id) = v["model"]["id"].as_str().or_else(|| v["modelID"].as_str()) {
                    id.clone_into(&mut active.model);
                }
                if method.ends_with("ended") {
                    active.steps += 1;
                    active.add(Meter::step(v));
                }
            }
            "session.execution.succeeded"
            | "session.execution.failed"
            | "session.execution.interrupted"
            | "turn/completed"
            | "antigravity/turnCompleted" => {
                let active = self.active.take()?;
                let timestamp = at(v);
                let estimated = active.meter.is_none();
                let meter = active.meter.unwrap_or_else(|| {
                    visible(conversation.entries.iter().rev().map(|e| {
                        (
                            e.kind() == EntryKind::User,
                            e.kind() == EntryKind::Assistant,
                            e.text.len(),
                        )
                    }))
                });
                let (provider, session) = session_identity(scope, session);
                let duration = v["turn"]["durationMs"]
                    .as_u64()
                    .unwrap_or_else(|| timestamp.saturating_sub(active.started));
                self.latest = Some(TurnUsage::new(
                    duration,
                    (!estimated).then_some(&meter),
                    &active.model,
                ));
                return Some(Record {
                    pr: None,
                    pr_branch: None,
                    execution: active.execution.map(|tracker| tracker.finish()),
                    outcome: match method {
                        "session.execution.succeeded" => Some("success"),
                        "session.execution.failed" => Some("failure"),
                        "session.execution.interrupted" => Some("cancelled"),
                        "antigravity/turnCompleted" => match v["stopReason"].as_str() {
                            Some("cancelled") => Some("cancelled"),
                            _ if !v["error"].is_null() => Some("failure"),
                            Some("error" | "disconnected") => Some("failure"),
                            Some("end_turn") if v["awaitingQuestion"] != true => Some("success"),
                            _ => None,
                        },
                        _ if !v["turn"]["error"].is_null() => Some("failure"),
                        _ => match v["turn"]["status"].as_str() {
                            Some("completed") => Some("success"),
                            Some("failed") => Some("failure"),
                            Some("interrupted" | "cancelled") => Some("cancelled"),
                            _ => None,
                        },
                    },
                    project: scope.project.clone(),
                    provider,
                    session,
                    turn: active.id,
                    model: active.model,
                    timestamp,
                    duration,
                    steps: active.steps.max(1),
                    meter,
                    estimated,
                });
            }
            _ => {}
        }
        None
    }
}
pub(super) fn session_identity(scope: &Scope, id: &str) -> (StatsProvider, String) {
    if native::checkout_id(&scope.project).is_some() {
        return (
            StatsProvider::Boat,
            format!("native:{}:{id}", scope.provider.as_str()),
        );
    }
    let provider = match scope.provider {
        Provider::Codex => StatsProvider::Codex,
        Provider::OpenCode => StatsProvider::OpenCode,
        Provider::Antigravity => StatsProvider::Antigravity,
    };
    (provider, id.into())
}

impl Active {
    fn add(&mut self, m: Option<Meter>) {
        if let Some(mut m) = m {
            // Price each step before combining it. A later model switch must not
            // reprice an earlier step or discard a provider-reported amount.
            if m.cost.is_none() {
                m.cost = m.price(&self.model);
                m.estimated_cost = m.cost.is_some();
                m.unpriced_steps = u64::from(m.cost.is_none());
            }
            if let Some(old) = &mut self.meter {
                old.add(&m)
            } else {
                self.meter = Some(m)
            }
        }
    }
}

fn at(v: &Value) -> u64 {
    v["_created"]
        .as_u64()
        .unwrap_or_else(crate::application::presentation::now)
}

fn visible(lines: impl Iterator<Item = (bool, bool, usize)>) -> Meter {
    let mut output = 0usize;
    for (user, assistant, bytes) in lines {
        if user {
            return Meter::visible(bytes, output);
        }
        if assistant {
            output = output.saturating_add(bytes)
        }
    }
    Meter::visible(0, output)
}

pub(crate) fn boat(
    checkout: &str,
    t: &Thread,
    model: Option<String>,
    timestamp: u64,
) -> Option<Record> {
    let run = t.turn().run()?;
    Some(Record {
        pr: None,
        pr_branch: None,
        execution: None,
        project: native::project_key(checkout),
        provider: StatsProvider::Boat,
        session: format!("managed:{}:{}", run.provider.as_str(), run.conversation),
        turn: run.id.clone(),
        steps: 1,
        model: model
            .or_else(|| t.model.clone())
            .unwrap_or_else(|| format!("{} default", run.provider.name())),
        timestamp,
        duration: t
            .last_activity
            .map_or(0, |start| timestamp.saturating_sub(start)),
        meter: visible(t.lines.iter().rev().map(|l| {
            (
                l.speaker == Speaker::You,
                l.speaker.is_assistant(),
                l.text.len(),
            )
        })),
        estimated: true,
        outcome: None,
    })
}
