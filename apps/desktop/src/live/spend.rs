use super::{Live, SessionKey};
use crate::split::SecondaryPane;
use caelum_core::{
    application::Session,
    telemetry::{Record, SessionSpend},
};
use std::{
    sync::mpsc::{Receiver, TryRecvError},
    time::Duration,
};

#[derive(Default)]
pub(crate) struct State(Vec<Snapshot>);

struct Snapshot {
    key: SessionKey,
    value: SessionSpend,
    read: Read,
}

enum Read {
    Idle,
    Dirty,
    Pending(Receiver<SessionSpend>),
    RetryAt(f64),
    Retrying(Receiver<SessionSpend>),
    Failed,
}

impl Snapshot {
    fn owns(&self, session: &Session) -> bool {
        self.key.scope == session.scope && Some(&self.key.id) == session.remote_id.as_ref()
    }

    fn poll(
        &mut self,
        now: f64,
        request: &mut impl FnMut(SessionKey) -> Receiver<SessionSpend>,
    ) -> bool {
        match self.read {
            Read::Dirty => self.read = Read::Pending(request(self.key.clone())),
            Read::RetryAt(at) if now >= at => self.read = Read::Retrying(request(self.key.clone())),
            _ => {}
        }
        let (Read::Pending(pending) | Read::Retrying(pending)) = &self.read else {
            return false;
        };
        let value = match pending.try_recv() {
            Ok(value) => value,
            Err(TryRecvError::Empty) => return false,
            Err(TryRecvError::Disconnected) => {
                // Keep the last good total. Retry once even in an idle window,
                // then wait for usage or focus if storage remains unavailable.
                self.read = match self.read {
                    Read::Pending(_) => Read::RetryAt(now + 1.0),
                    _ => Read::Failed,
                };
                return false;
            }
        };
        self.read = Read::Idle;
        let changed = self.value != value;
        self.value = value;
        changed
    }
}

impl State {
    // A different window or process may have committed turns while we were away.
    pub(crate) fn refresh(&mut self) {
        self.invalidate_where(|_| true);
    }

    pub(super) fn invalidate(&mut self, record: &Record) {
        self.invalidate_where(|key| record.affects(key));
    }

    fn invalidate_where(&mut self, affects: impl Fn(&SessionKey) -> bool) {
        for row in &mut self.0 {
            if matches!(row.read, Read::Failed) || affects(&row.key) {
                row.read = Read::Dirty;
            }
        }
    }

    fn sync<'a>(
        &mut self,
        visible: impl Iterator<Item = &'a Session> + Clone,
        now: f64,
        request: &mut impl FnMut(SessionKey) -> Receiver<SessionSpend>,
    ) -> bool {
        self.0
            .retain(|row| visible.clone().any(|session| row.owns(session)));
        for session in visible {
            if self.0.iter().any(|row| row.owns(session)) {
                continue;
            }
            if let Some(key) = session.key() {
                self.0.push(Snapshot {
                    key,
                    value: SessionSpend::default(),
                    read: Read::Dirty,
                });
            }
        }
        let mut changed = false;
        for row in &mut self.0 {
            changed |= row.poll(now, request);
        }
        changed
    }
}

impl Live {
    // Keep only the visible conversations. Replacing the receiver discards late results
    // when a split switches sessions or a newer turn finishes during a read.
    pub(super) fn poll_spend(&mut self, tx: &mut rune::Tx) -> bool {
        let Some(runtime) = &self.runtime else {
            return false;
        };
        let second = match self.split.visible_secondary() {
            Some(SecondaryPane::Session(i)) => Some(*i),
            _ => None,
        };
        let visible = [self.app.selected, second]
            .into_iter()
            .flatten()
            .filter_map(|i| self.app.sessions.get(i));
        let changed = self
            .spend
            .sync(visible, self.clock, &mut |key| runtime.session_spend(key));
        for row in &self.spend.0 {
            if let Read::RetryAt(at) = row.read {
                tx.wake_after(Duration::from_secs_f64(at - self.clock));
            }
        }
        changed
    }

    pub(crate) fn session_spend(&self, index: usize) -> SessionSpend {
        self.spend
            .0
            .iter()
            .find(|row| row.owns(&self.app.sessions[index]))
            .map(|r| r.value)
            .unwrap_or_default()
    }

    pub(crate) fn preview_spend(&mut self, index: usize, value: SessionSpend) {
        if let Some(key) = self.app.sessions[index].key() {
            self.spend.0 = vec![Snapshot {
                key,
                value,
                read: Read::Idle,
            }];
        }
    }
}

fn dollars(usd: f64) -> String {
    if usd > 0. && usd < 0.001 {
        "<$0.001".into()
    } else {
        format!("${usd:.3}")
    }
}

pub(crate) fn compact(spend: SessionSpend) -> String {
    let Some(usd) = spend.usd else {
        return "Unknown".into();
    };
    let prefix = if spend.estimated > 0 { "~" } else { "" };
    format!("{prefix}{}", dollars(usd))
}

#[cfg(test)]
mod tests;

pub(crate) fn amount(spend: SessionSpend) -> String {
    let Some(usd) = spend.usd else {
        return "Unknown".into();
    };
    let value = dollars(usd);
    let source = if spend.estimated > 0 {
        "Estimated"
    } else {
        "Reported"
    };
    if spend.priced < spend.turns {
        format!(
            "{value} · Partial ({}/{}) · {source}",
            spend.priced, spend.turns
        )
    } else {
        format!("{value} · {source}")
    }
}
