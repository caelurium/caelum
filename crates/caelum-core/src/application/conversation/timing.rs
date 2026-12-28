//! OpenCode assistant messages are individual steps, not complete prompt turns.
//! Keep the timing boundaries across pages so loading an earlier prompt can fill
//! in the full duration without inventing a shorter, output-only fallback.
use std::collections::HashMap;

use serde_json::Value;

#[derive(Debug)]
enum Kind {
    User,
    Assistant(Vec<String>),
    Idle,
}

#[derive(Debug)]
struct Message {
    id: String,
    kind: Kind,
    created: Option<u64>,
    completed: Option<u64>,
}

impl Message {
    fn read(value: &Value) -> Option<Self> {
        let id = value["id"].as_str()?;
        let kind = match value["type"].as_str()? {
            "user" => Kind::User,
            "assistant" => Kind::Assistant(
                super::array(&value["content"])
                    .iter()
                    .filter(|part| part["type"] == "text")
                    .enumerate()
                    .map(|(ordinal, _)| super::part_id(id, "text", ordinal as u64))
                    .collect(),
            ),
            "idle" => Kind::Idle,
            _ => return None,
        };
        Some(Self {
            id: id.into(),
            kind,
            created: value["time"]["created"].as_u64(),
            completed: value["time"]["completed"].as_u64(),
        })
    }
}

#[derive(Debug, Default)]
pub(super) struct History {
    messages: Vec<Message>,
}

#[derive(Default)]
struct TurnTiming<'a> {
    started_at: Option<u64>,
    last_output: Option<&'a str>,
}

impl History {
    fn merge(&mut self, mut incoming: Vec<Message>, older: bool) {
        if self.messages.is_empty() {
            self.messages = incoming;
            return;
        }
        if incoming.is_empty() {
            return;
        }
        let ids: HashMap<_, _> = incoming
            .iter()
            .enumerate()
            .rev()
            .map(|(index, message)| (message.id.as_str(), index))
            .collect();
        let mut insertion = None;
        let mut existing = Vec::with_capacity(incoming.len());
        existing.resize_with(incoming.len(), || None);
        for message in std::mem::take(&mut self.messages) {
            if let Some(&index) = ids.get(message.id.as_str()) {
                insertion.get_or_insert(self.messages.len());
                existing[index] = Some(message);
            } else {
                self.messages.push(message);
            }
        }
        for (message, previous) in incoming.iter_mut().zip(existing) {
            if let Some(previous) = previous {
                message.created = message.created.or(previous.created);
                message.completed = message.completed.max(previous.completed);
                if let (Kind::Assistant(outputs), Kind::Assistant(previous)) =
                    (&mut message.kind, previous.kind)
                {
                    if outputs.len() < previous.len() {
                        *outputs = previous;
                    }
                }
            }
        }
        if self.messages.is_empty() {
            self.messages = incoming;
        } else {
            let insertion = insertion.unwrap_or(if older { 0 } else { self.messages.len() });
            self.messages.splice(insertion..insertion, incoming);
        }
    }

    pub fn update(&mut self, data: &[Value], older: bool) -> HashMap<&str, (u64, u64)> {
        self.merge(data.iter().filter_map(Message::read).collect(), older);
        let mut timings = HashMap::new();
        let mut turn = None;
        for message in &self.messages {
            match &message.kind {
                Kind::User => {
                    turn.get_or_insert(TurnTiming {
                        started_at: message.created,
                        last_output: None,
                    });
                }
                Kind::Assistant(outputs) => {
                    let turn = turn.get_or_insert_with(TurnTiming::default);
                    for id in outputs {
                        turn.last_output = Some(id);
                        if let (Some(start), Some(end)) = (turn.started_at, message.completed) {
                            timings.insert(id.as_str(), (start, end));
                        }
                    }
                }
                Kind::Idle => {
                    if let Some(turn) = turn.take() {
                        if let (Some(start), Some(end), Some(id)) =
                            (turn.started_at, message.created, turn.last_output)
                        {
                            timings.insert(id, (start, end));
                        }
                    }
                }
            }
        }
        timings
    }
}
