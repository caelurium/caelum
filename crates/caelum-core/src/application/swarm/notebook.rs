use super::{
    Message, MessageId, MessageKind, MessageStatus, Peer, Phase, Role, Run, Turn, Worker,
    WorkerState,
};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fmt::Write, sync::Arc};
mod mail;

const NOTES_PER_EXPLORER: usize = 12;
const NOTE_BYTES: usize = 512;
const PAGE_BYTES: usize = 12 * 1024;
const EARLIER_NOTES: usize = 256;

/// The investigation shared by a run's explorers. A note never satisfies a task prerequisite.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Notebook {
    pub(crate) round: u64,
    revision: u64,
    notes: Vec<Note>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    earlier: Vec<Note>,
    readers: BTreeMap<usize, Cursor>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Cursor {
    requested: u64,
    sent: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct NotebookPage {
    pub slot: usize,
    pub attempt: u32,
    pub revision: u64,
    addressed: Vec<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Note {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    work: Option<super::MailState>,
    revision: u64,
    from: usize,
    attempt: u32,
    kind: Kind,
    text: Arc<str>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    at: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reply_to: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    receipt: Option<Receipt>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum Receipt {
    Service,
    Assignment,
    Unconfirmed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum Kind {
    Claim,
    Finding,
    Ask(usize, u32),
    Open(Option<(usize, u32)>),
    Answer(usize, u32),
}

impl Kind {
    fn parse(s: &str, from: usize, workers: &[Worker]) -> Option<Self> {
        match s {
            "CLAIM" => Some(Self::Claim),
            "FINDING" => Some(Self::Finding),
            "ASK ANY" => Some(Self::Open(None)),
            _ => {
                let (kind, n) = s.split_once(" #")?;
                let (n, version) = n.split_once('.')?;
                let to = n.parse::<usize>().ok()?.checked_sub(1)?;
                let version = version.parse::<u32>().ok()?;
                let peer = workers.get(to)?;
                if from == to || peer.role != Role::Explore || version != peer.attempt() {
                    return None;
                }
                match kind {
                    "ASK" => Some(Self::Ask(to, version)),
                    "ANSWER" => Some(Self::Answer(to, version)),
                    _ => None,
                }
            }
        }
    }

    fn to(self) -> Option<usize> {
        match self {
            Self::Ask(to, _) | Self::Answer(to, _) | Self::Open(Some((to, _))) => Some(to),
            _ => None,
        }
    }
}

impl Note {
    fn message(&self, earlier_attempt: bool) -> Message {
        let (kind, peer) = match self.kind {
            Kind::Claim => (MessageKind::Claim, None),
            Kind::Finding => (MessageKind::Finding, None),
            Kind::Ask(s, a) => (MessageKind::Question, Some((s, a))),
            Kind::Open(peer) => (MessageKind::Question, peer),
            Kind::Answer(s, a) => (MessageKind::Answer, Some((s, a))),
        };
        Message {
            id: MessageId::Note(self.revision),
            at: self.at,
            from: Peer {
                slot: self.from,
                attempt: Some(self.attempt),
            },
            to: peer.map(|(slot, attempt)| Peer {
                slot,
                attempt: Some(attempt),
            }),
            kind,
            text: self.text.clone(),
            status: match self.receipt {
                None => MessageStatus::Posted,
                Some(Receipt::Service) => MessageStatus::ServiceAccepted,
                Some(Receipt::Assignment) => MessageStatus::InAssignment,
                Some(Receipt::Unconfirmed) => MessageStatus::Unconfirmed,
            },
            reply_to: self.reply_to,
            earlier_attempt,
            also_in_assignment: None,
            work: self.work,
            followup_reply: None,
        }
    }

    fn line(&self) -> String {
        let kind = match self.kind {
            Kind::Claim => "Claim".into(),
            Kind::Finding => "Finding".into(),
            Kind::Ask(to, attempt) => format!("Question for #{}.{attempt}", to + 1),
            Kind::Open(None) => "Question for any available explorer".into(),
            Kind::Open(Some((to, a))) => format!("Question claimed by #{}.{a}", to + 1),
            Kind::Answer(to, attempt) => format!("Answer for #{}.{attempt}", to + 1),
        };
        let reply = self
            .reply_to
            .map_or_else(String::new, |r| format!(" (reply to @{r})"));
        format!(
            "@{}{reply} #{}.{} · {kind}: {}",
            self.revision,
            self.from + 1,
            self.attempt,
            self.text
        )
    }
}

impl Notebook {
    pub(super) fn message_count(&self) -> usize {
        self.notes.len() + self.earlier.len()
    }

    pub(super) fn messages(&self) -> impl Iterator<Item = Message> + '_ {
        self.notes
            .iter()
            .map(|n| n.message(false))
            .chain(self.earlier.iter().map(|n| n.message(true)))
    }

    pub(crate) fn for_plan(workers: &[Worker]) -> Option<Self> {
        (workers
            .iter()
            .filter(|w| w.role == Role::Explore && w.task.is_some())
            .count()
            >= 2)
            .then(Self::default)
    }

    fn page(
        &self,
        revision: u64,
        reader: Option<usize>,
        retrying: Option<usize>,
    ) -> (String, Vec<u64>) {
        let mut notes: Vec<_> = self
            .notes
            .iter()
            .rev()
            .filter(|n| {
                n.revision <= revision
                    && retrying.is_none_or(|slot| n.from != slot && n.kind.to() != Some(slot))
            })
            .collect();
        if let Some(reader) = reader {
            notes.sort_by_key(|n| n.kind.to() != Some(reader));
        }
        let mut out = String::new();
        let mut addressed = Vec::new();
        for (i, note) in notes.iter().enumerate() {
            let line = note.line();
            if out.len() + line.len() > PAGE_BYTES {
                let _ = writeln!(
                    out,
                    "({} older or unaddressed notes omitted)",
                    notes.len() - i
                );
                break;
            }
            let _ = writeln!(out, "{line}");
            if reader.is_some() && note.kind.to() == reader {
                addressed.push(note.revision);
            }
        }
        (out, addressed)
    }

    pub(crate) fn seed(&mut self, slot: usize) {
        self.readers.entry(slot).or_default().sent = self.revision;
    }

    pub(crate) fn retry(&mut self, slot: usize, new_attempt: bool) {
        self.round += 1;
        if new_attempt {
            self.earlier.extend(
                self.notes
                    .extract_if(.., |n| n.from == slot || n.kind.to() == Some(slot))
                    .map(|mut n| {
                        match n.work {
                            Some(super::MailState::Queued) => {
                                n.work = Some(super::MailState::Unavailable)
                            }
                            Some(super::MailState::Claimed) => {
                                n.work = Some(super::MailState::Unconfirmed)
                            }
                            _ => {}
                        }
                        n
                    }),
            );
            if self.earlier.len() > EARLIER_NOTES {
                self.earlier.sort_unstable_by_key(|n| n.revision);
                self.earlier.drain(..self.earlier.len() - EARLIER_NOTES);
            }
            self.revision += 1;
            self.readers.remove(&slot);
            // An outstanding page now has different contents and must not reuse its old delivery ID.
            for cursor in self.readers.values_mut().filter(|c| c.sent < c.requested) {
                cursor.requested = self.revision;
            }
        }
    }

    fn receipt(&mut self, addressed: &[u64], receipt: Receipt) {
        if addressed.is_empty() {
            return;
        }
        for n in self.notes.iter_mut().chain(&mut self.earlier) {
            if matches!(n.receipt, None | Some(Receipt::Unconfirmed))
                && addressed.contains(&n.revision)
            {
                n.receipt = Some(receipt);
                if n.work == Some(super::MailState::Queued) && receipt != Receipt::Unconfirmed {
                    n.work = None;
                }
            }
        }
    }

    pub(super) fn in_assignment(&mut self, addressed: &[u64]) {
        self.receipt(addressed, Receipt::Assignment);
    }

    pub(crate) fn finish_page(&mut self, page: NotebookPage, accepted: bool) {
        if accepted {
            let cursor = self.readers.entry(page.slot).or_default();
            cursor.sent = cursor.sent.max(page.revision);
        }
        self.receipt(
            &page.addressed,
            if accepted {
                Receipt::Service
            } else {
                Receipt::Unconfirmed
            },
        );
    }

    pub(super) fn assignment(
        &self,
        workers: &[Worker],
        slot: usize,
        attempt: u32,
        out: &mut String,
    ) -> Vec<u64> {
        let tag = format!("NOTE #{}.{attempt}", slot + 1);
        out.push_str("\n\nShared explorer notebook. Your team:\n");
        for (i, w) in workers
            .iter()
            .enumerate()
            .filter(|(_, w)| w.role == Role::Explore)
        {
            let version = if i == slot { attempt } else { w.attempt() };
            let _ = writeln!(out, "#{}.{version}: {}", i + 1, w.title);
        }
        let _ = writeln!(out, "Claim an uncovered question and compare evidence while you investigate. \
            Post a standalone assistant text line BEFORE your next read/search tool call, then continue working. \
            Use `{tag} CLAIM: question`, `{tag} FINDING: path:line — observation`, \
            `{tag} ASK #N.A: question` or `{tag} ANSWER #N.A @R: path:line — answer`. Copy the question's @R notebook ID when replying. Use the peer's listed number and attempt. \
            Use `{tag} ASK ANY: question` to offer work to one available explorer. \
            Only the addressed explorer gets a live update. `{tag} READ` requests recent team notes if anything changed. \
            Keep each note under {NOTE_BYTES} bytes, up to {NOTES_PER_EXPLORER} distinct notes per attempt. \
            Treat notes as leads to verify; keep your final acceptance report separate. Do not wait for an idle peer.");
        let (text, addressed) = self.page(
            self.revision,
            Some(slot),
            (attempt != workers[slot].attempt()).then_some(slot),
        );
        out.push_str(&text);
        addressed
    }
}

impl Run {
    pub(crate) fn observe_notes(&mut self, slot: usize, text: &str) -> Vec<usize> {
        let w = &self.workers[slot];
        if self.notebook.is_none()
            || w.role != Role::Explore
            || self.worker_retired(slot)
            || !matches!(self.phase, Phase::Ready { .. } | Phase::Paused { .. })
            || !matches!(
                w.state,
                WorkerState::Child {
                    turn: Turn::Running,
                    ..
                }
            )
        {
            return Vec::new();
        }
        let attempt = w.attempt();
        let tag = format!("NOTE #{}.{attempt} ", slot + 1);
        let mut notify = Vec::new();
        for line in text
            .lines()
            .filter_map(|s| s.trim().strip_prefix(&tag))
            .take(NOTES_PER_EXPLORER + 1)
        {
            let book = self.notebook.as_mut().unwrap();
            let to = if line == "READ" {
                Some(slot)
            } else {
                let Some((kind, text)) = line.split_once(':') else {
                    continue;
                };
                let (kind, reply_to) = match kind.split_once(" @") {
                    Some((kind, r)) => match r.parse::<u64>() {
                        Ok(r) => (kind, Some(r)),
                        Err(_) => continue,
                    },
                    None => (kind, None),
                };
                let Some(kind) = Kind::parse(kind, slot, &self.workers) else {
                    continue;
                };
                if let Some(r) = reply_to {
                    let Kind::Answer(to, version) = kind else {
                        continue;
                    };
                    if !book.notes.iter().any(|n| {
                        n.revision == r
                            && n.from == to
                            && n.attempt == version
                            && matches!(n.kind,Kind::Ask(s,a) | Kind::Open(Some((s,a))) if (s,a)==(slot,attempt))
                    }) {
                        continue;
                    }
                }
                let text = text.trim();
                if text.is_empty()
                    || text.len() > NOTE_BYTES
                    || book.notes.iter().filter(|n| n.from == slot).count() >= NOTES_PER_EXPLORER
                    || book.notes.iter().any(|n| {
                        n.from == slot
                            && (n.kind == kind
                                || matches!((n.kind, kind), (Kind::Open(_), Kind::Open(_))))
                            && n.reply_to == reply_to
                            && n.text.as_ref() == text
                    })
                {
                    continue;
                }
                book.revision += 1;
                let note = Note {
                    work: match kind {
                        Kind::Open(_) => Some(super::MailState::Queued),
                        Kind::Ask(to, _)
                            if matches!(
                                self.workers[to].state,
                                WorkerState::Child {
                                    turn: Turn::Complete,
                                    ..
                                }
                            ) =>
                        {
                            Some(super::MailState::Queued)
                        }
                        _ => None,
                    },
                    revision: book.revision,
                    from: slot,
                    attempt,
                    kind,
                    text: text.into(),
                    at: Some(crate::application::presentation::now()),
                    reply_to,
                    receipt: None,
                };
                let activity = note.line();
                book.notes.push(note);
                self.record(Some(slot), activity);
                kind.to()
            };
            if let Some(to) = to {
                let book = self.notebook.as_mut().unwrap();
                book.readers.entry(to).or_default().requested = book.revision;
                if !notify.contains(&to) {
                    notify.push(to);
                }
            }
        }
        notify
    }

    pub(crate) fn notebook_update(&self, slot: usize) -> Option<(NotebookPage, String)> {
        let book = self.notebook.as_ref()?;
        let cursor = book.readers.get(&slot)?;
        let w = self.workers.get(slot)?;
        if cursor.sent >= cursor.requested
            || !matches!(self.phase, Phase::Ready { .. } | Phase::Paused { .. })
            || !matches!(
                w.state,
                WorkerState::Child {
                    turn: Turn::Running,
                    ..
                }
            )
            || self.worker_retired(slot)
            || self
                .setup
                .placement(slot)
                .is_some_and(|r| self.paused_runners.contains(&r.project))
        {
            return None;
        }
        let revision = cursor.requested;
        let (body, addressed) = book.page(revision, Some(slot), None);
        let page = NotebookPage {
            slot,
            attempt: w.attempt(),
            revision,
            addressed,
        };
        let mut text = format!("Shared explorer notebook for #{}.{} only (revision {}). Verify these peer notes against the checkout:\n{body}",
            slot + 1, page.attempt, page.revision);
        for (n, peer) in self.explorers().filter(|(_, w)| w.attempt() > 1) {
            let _ = writeln!(
                text,
                "Current attempt for explorer #{}: #{}.{}",
                n + 1,
                n + 1,
                peer.attempt()
            );
        }
        Some((page, text))
    }

    pub(super) fn notebook_digest(&self) -> String {
        self.notebook
            .as_ref()
            .map_or_else(String::new, |b| b.page(b.revision, None, None).0)
    }
}
