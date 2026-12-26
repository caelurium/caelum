use serde_json::Value;

use super::{
    agent_name, array, codex_item, provider_started_at, set_metadata, set_output_duration,
    subagents::codex, timestamp_ms, Conversation, Entry, EntryKind,
};

#[derive(Debug)]
pub(super) enum Turn {
    AwaitingProvider(Timing),
    ProviderStarted(Timing),
}

#[derive(Debug)]
pub(super) struct Timing {
    started_at: u64,
    agent: Option<String>,
    output_ids: Vec<String>,
    previous_entry: Option<String>,
    first_output_at: Option<u64>,
    user_wait_started: Option<u64>,
    user_wait_spans: Vec<(u64, u64)>,
}

pub(super) fn tag_turn(entry: &mut Entry, turn: Option<&str>) {
    if let Some(turn) = turn {
        set_metadata(entry, "turnId", turn);
    }
}

pub(super) fn tag_event(entry: &mut Entry, data: &Value, active: Option<&str>) {
    tag_turn(entry, data["turnId"].as_str().or(active));
}

pub(super) fn codex_entries(turn: &Value, tasks_only: bool) -> impl Iterator<Item = Entry> + '_ {
    let items = array(&turn["items"]);
    let last_reply = items
        .iter()
        .rposition(|item| item["type"] == "agentMessage");
    let start = turn["startedAt"]
        .as_u64()
        .or(turn["createdAt"].as_u64())
        .map(timestamp_ms);
    let end = turn["completedAt"]
        .as_u64()
        .or(turn["endedAt"].as_u64())
        .map(timestamp_ms);
    let complete =
        turn["status"].as_str().or(turn["status"]["type"].as_str()) != Some("inProgress");
    items
        .iter()
        .enumerate()
        .filter(move |(_, item)| !tasks_only || codex::is_item(item))
        .flat_map(move |(position, item)| {
            codex_item(item, complete)
                .into_iter()
                .map(move |mut entry| {
                    entry.started_at = entry.started_at.or(start);
                    tag_turn(&mut entry, turn["id"].as_str());
                    if codex::is_task(&entry) && entry.complete() {
                        if let Some(end) = end {
                            set_metadata(&mut entry, "ended", end);
                        }
                    } else if entry.kind() == EntryKind::Assistant {
                        if entry.metadata["agent"].is_null() {
                            if let Some(agent) = agent_name(&turn["agent"]) {
                                set_metadata(&mut entry, "agent", agent);
                            }
                        }
                        if Some(position) == last_reply {
                            if let (Some(start), Some(end)) = (start, end) {
                                set_metadata(&mut entry, "ended", end);
                                set_metadata(
                                    &mut entry,
                                    "outputDurationMs",
                                    end.saturating_sub(start),
                                );
                            }
                        }
                    }
                    entry
                })
        })
}

impl Timing {
    fn new(started_at: u64, agent: Option<String>, previous: Option<&Entry>) -> Self {
        Self {
            started_at,
            agent,
            output_ids: Vec::new(),
            previous_entry: previous.map(|e| e.id.clone()),
            first_output_at: None,
            user_wait_started: None,
            user_wait_spans: Vec::new(),
        }
    }
}

impl Conversation {
    /// The latest unfinished foreground work since the last user message.
    pub fn foreground_entry(&self) -> Option<&Entry> {
        self.entries
            .iter()
            .rev()
            .take_while(|e| e.kind() != EntryKind::User)
            .find(|e| !e.complete() && !e.background())
    }

    fn active_timing(&self) -> Option<&Timing> {
        match self.turn.as_ref().filter(|_| self.working())? {
            Turn::AwaitingProvider(timing) | Turn::ProviderStarted(timing) => Some(timing),
        }
    }

    pub(in crate::application) fn turn_started_at(&self) -> Option<u64> {
        self.active_timing().map(|t| t.started_at)
    }

    pub(in crate::application) fn turn_entries(&self) -> impl Iterator<Item = &Entry> {
        let previous = self
            .active_timing()
            .and_then(|t| t.previous_entry.as_deref());
        self.entries
            .iter()
            .rev()
            .take_while(move |e| Some(e.id.as_str()) != previous)
    }

    pub(in crate::application) fn is_turn_update(&self, entry: &Entry) -> bool {
        !entry.complete()
            || self.active_timing().is_some_and(|t| {
                t.output_ids.contains(&entry.id)
                    || entry
                        .started_at
                        .or_else(|| entry.metadata["ended"].as_u64())
                        .is_some_and(|at| at >= t.started_at)
            })
    }

    pub fn begin_turn(&mut self, agent: Option<String>, started_at: u64) {
        self.failure.begin(started_at);
        if !self.working() || self.turn.is_none() {
            self.turn = Some(Turn::AwaitingProvider(Timing::new(
                started_at,
                agent,
                self.entries.last(),
            )));
        }
    }

    pub fn provider_started_with_agent(&mut self, agent: Option<String>, started_at: u64) {
        let timing = match self.turn.take() {
            Some(started @ Turn::ProviderStarted(_)) => {
                self.turn = Some(started);
                return;
            }
            Some(Turn::AwaitingProvider(mut timing)) if self.working() => {
                timing.started_at = timing.started_at.min(started_at);
                timing
            }
            None | Some(Turn::AwaitingProvider(_)) => Timing::new(
                started_at,
                agent,
                self.entries.iter().rev().find(|e| e.complete()),
            ),
        };
        self.turn = Some(Turn::ProviderStarted(timing));
    }

    pub(super) fn provider_started(&mut self, data: &Value) {
        let agent = self.turn.as_ref().and_then(|turn| match turn {
            Turn::AwaitingProvider(timing) | Turn::ProviderStarted(timing) => timing.agent.clone(),
        });
        self.provider_started_with_agent(agent, provider_started_at(data));
    }

    pub(in crate::application) fn set_user_wait(&mut self, waiting: bool, at: u64) {
        let Some(Turn::AwaitingProvider(timing) | Turn::ProviderStarted(timing)) = &mut self.turn
        else {
            return;
        };
        if waiting {
            if timing.user_wait_started.is_none() {
                timing.user_wait_started = Some(at);
            }
        } else if let Some(start) = timing.user_wait_started.take() {
            timing.user_wait_spans.push((start, at.max(start)));
        }
    }

    pub(super) fn note_turn_output(&mut self, id: &str) {
        if let Some(Turn::AwaitingProvider(timing) | Turn::ProviderStarted(timing)) = &mut self.turn
        {
            if timing.first_output_at.is_none() {
                timing.first_output_at = Some(super::super::presentation::now());
            }
            if !timing.output_ids.iter().any(|existing| existing == id) {
                timing.output_ids.push(id.into());
            }
        }
    }

    pub(super) fn finish_turn(&mut self, ended_at: u64) {
        let Some(Turn::AwaitingProvider(mut timing) | Turn::ProviderStarted(mut timing)) =
            self.turn.take()
        else {
            return;
        };
        if let Some(start) = timing.user_wait_started.take() {
            timing.user_wait_spans.push((start, ended_at.max(start)));
        }
        let start_idx = timing
            .previous_entry
            .as_deref()
            .and_then(|prev| self.entries.iter().rposition(|e| e.id == prev))
            .map_or(0, |i| i + 1);
        let breakdown = super::latency::compute_breakdown(
            &self.entries[start_idx..],
            timing.started_at,
            ended_at,
            timing.first_output_at,
            &timing.user_wait_spans,
        );
        let Some(entry) = timing
            .output_ids
            .last()
            .and_then(|id| self.entries.iter_mut().find(|entry| entry.id == *id))
        else {
            return;
        };
        if entry.metadata["agent"].as_str().is_none() {
            if let Some(agent) = timing.agent {
                set_metadata(entry, "agent", agent);
            }
        }
        set_metadata(entry, "ended", ended_at);
        set_output_duration(entry, timing.started_at, ended_at);
        if let Ok(value) = serde_json::to_value(&breakdown) {
            set_metadata(entry, "turnLatency", value);
        }
    }
}
