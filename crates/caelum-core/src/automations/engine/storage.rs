use std::{sync::mpsc, thread};

use super::{Engine, Inbound, Run};
use crate::automations::{
    executor::worktree::ownership::Register,
    retention::{self, Record, Request},
};

pub(super) fn registration(run: &Run, sender: mpsc::Sender<Inbound>) -> Register {
    let id = run.id.clone();
    let definition = run.definition_id.clone();
    let name = run.name.clone();
    let project = run.project.clone();
    Box::new(move |root, identity| {
        let (reply, result) = mpsc::sync_channel(1);
        let record = Record {
            id: id.clone(),
            definition: definition.clone(),
            name: name.clone(),
            project: project.clone(),
            root: root.into(),
            identity: Some(identity),
            session: None,
            orphan: false,
            active: true,
        };
        sender
            .send(Inbound::Register(Box::new(record), reply))
            .map_err(|_| "Automation storage stopped.")?;
        result
            .recv()
            .map_err(|_| "Automation registration failed.")?
    })
}

// Only pause admissions for the final deletion. Discovery and review can run
// alongside the scheduler, and the actor never waits for Git or the UI.
struct Reservation(mpsc::Sender<Inbound>);

impl Drop for Reservation {
    fn drop(&mut self) {
        let _ = self.0.send(Inbound::Released);
    }
}

impl Engine {
    pub(super) fn can_remove(&self, definition: &str) -> Result<(), String> {
        if self.workers.values().any(|w| w.definition == definition)
            || self
                .store
                .as_ref()
                .ok_or("Storage unavailable.")?
                .has_active_run(definition)?
        {
            return Err("Automation running or queued.".into());
        }
        Ok(())
    }

    pub(super) fn inspect_storage(&mut self, request: Request) {
        if self.storage.busy || (matches!(request, Request::Orphans) && !self.storage.automatic) {
            return;
        }
        let Some(store) = &self.store else {
            self.shared.fail("Automation storage unavailable.");
            return;
        };
        let mut records = match store.retained() {
            Ok(records) => records,
            Err(error) => {
                self.shared.fail(error);
                return;
            }
        };
        for record in &mut records {
            record.active |= self
                .workers
                .values()
                .any(|w| w.definition == record.definition);
        }
        let guard = self.shared.guard.clone();
        let sender = self.shared.sender();
        let spawned = thread::Builder::new()
            .name("caelum-automation-storage".into())
            .spawn(move || {
                let (kept, removed) = retention::run(records, guard, request, |definition| {
                    let (reply, result) = mpsc::sync_channel(1);
                    sender
                        .send(Inbound::Reserve(definition.to_owned(), reply))
                        .map_err(|_| "Automation engine stopped.")?;
                    result.recv().map_err(|_| "Automation engine stopped.")??;
                    Ok(Reservation(sender.clone()))
                });
                let _ = sender.send(Inbound::Scanned(kept, removed));
            });
        match spawned {
            Ok(_) => self.storage.busy = true,
            Err(error) => self
                .shared
                .fail(format!("Could not inspect automation storage: {error}")),
        }
    }
}
