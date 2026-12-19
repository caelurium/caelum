use super::{now_ms, project_key, Command, CronSchedule, Engine, Trigger};
impl Engine {
    pub(super) fn command(&mut self, command: Command) {
        if self.store.is_none() {
            self.shared
                .fail("Automation storage is unavailable; no changes were saved.");
            return;
        }
        match command {
            Command::OrphanCleanup(enabled) => {
                match self.store.as_ref().unwrap().set_automatic_cleanup(enabled) {
                    Ok(()) => self.storage.automatic = enabled,
                    Err(error) => self.shared.fail(error),
                }
            }
            Command::Cancel(id) => {
                if let Some(worker) = self.workers.get(&id) {
                    worker.token.cancel();
                } else if let Err(error) = self.store.as_mut().unwrap().cancel(&id, now_ms()) {
                    self.shared.fail(error);
                }
            }
            Command::Mark { id, read, archived } => {
                if let Err(error) = self.store.as_ref().unwrap().mark(&id, read, archived) {
                    self.shared.fail(error);
                }
            }
            Command::Retry(id) => {
                if let Err(error) = self.store.as_ref().unwrap().retry(&id, now_ms()) {
                    self.shared.fail(error);
                }
            }
            Command::Save {
                project,
                id,
                mut spec,
            } => {
                spec.name = spec.name.trim().to_owned();
                let project = project_key(&project);
                let now = now_ms();
                let existing = id
                    .as_deref()
                    .and_then(|id| self.definitions.get(id))
                    .cloned();
                if let Some(existing) = &existing {
                    if existing.project != project {
                        self.shared
                            .fail("Automation does not belong to that project.");
                        return;
                    }
                }
                let trigger_changed = existing
                    .as_ref()
                    .map(|definition| definition.spec.trigger != spec.trigger)
                    .unwrap_or(true);
                let next_due = match &spec.trigger {
                    Trigger::Cron(value) => {
                        let schedule = match CronSchedule::parse(value) {
                            Ok(schedule) => schedule,
                            Err(error) => {
                                self.shared.fail(error);
                                return;
                            }
                        };
                        if !trigger_changed {
                            existing
                                .as_ref()
                                .and_then(|definition| definition.next_due_ms)
                                .or_else(|| schedule.next_after_ms(now))
                        } else {
                            schedule.next_after_ms(now)
                        }
                    }
                    _ => None,
                };
                let result = self
                    .store
                    .as_mut()
                    .expect("checked storage")
                    .save_definition(&project, id.as_deref(), spec, next_due, now);
                match result {
                    Ok(definition) => {
                        let id = definition.id.clone();
                        self.bump_generation(&id);
                        self.poll_failures.remove(&id);
                        if definition.spec.trigger.is_event() && !definition.paused {
                            self.next_poll
                                .insert(id.clone(), now + self.config.event_interval_ms);
                        } else {
                            self.next_poll.remove(&id);
                        }
                        self.definitions.insert(id, definition);
                        self.shared.clear_error();
                    }
                    Err(error) => self.shared.fail(error),
                }
            }
            Command::Pause {
                project,
                id,
                paused,
            } => {
                let project = project_key(&project);
                let Some(existing) = self.definitions.get(&id).cloned() else {
                    self.shared.fail("Automation no longer exists.");
                    return;
                };
                if existing.project != project {
                    self.shared
                        .fail("Automation does not belong to that project.");
                    return;
                }
                let now = now_ms();
                let (next_due, baseline) = if paused {
                    (existing.next_due_ms, None)
                } else {
                    match &existing.spec.trigger {
                        Trigger::Cron(value) => match CronSchedule::parse(value) {
                            Ok(schedule) => (schedule.next_after_ms(now), None),
                            Err(error) => {
                                self.shared.fail(error);
                                return;
                            }
                        },
                        trigger if trigger.is_event() => (None, Some(now)),
                        _ => (None, None),
                    }
                };
                let result = self
                    .store
                    .as_mut()
                    .expect("checked storage")
                    .set_paused(&project, &id, paused, next_due, baseline, now);
                match result {
                    Ok(definition) => {
                        self.bump_generation(&id);
                        self.poll_failures.remove(&id);
                        if paused || !definition.spec.trigger.is_event() {
                            self.next_poll.remove(&id);
                        } else {
                            self.next_poll
                                .insert(id.clone(), now + self.config.event_interval_ms);
                        }
                        self.definitions.insert(id, definition);
                        self.shared.clear_error();
                    }
                    Err(error) => self.shared.fail(error),
                }
            }
            Command::Delete { project, id } => {
                let project = project_key(&project);
                let Some(existing) = self.definitions.get(&id).cloned() else {
                    self.shared.fail("Automation no longer exists.");
                    return;
                };
                if existing.project != project {
                    self.shared
                        .fail("Automation does not belong to that project.");
                    return;
                }
                match self
                    .store
                    .as_mut()
                    .expect("checked storage")
                    .delete_definition(&project, &id)
                {
                    Ok(true) => {
                        for worker in self.workers.values() {
                            if worker.definition == id {
                                worker.token.cancel();
                            }
                        }
                        self.definitions.remove(&id);
                        self.next_poll.remove(&id);
                        self.poll_failures.remove(&id);
                        self.generations.remove(&id);
                        self.shared.clear_error();
                    }
                    Ok(false) => self.shared.fail("Automation no longer exists."),
                    Err(error) => self.shared.fail(error),
                }
            }
            Command::RunNow { project, id } => {
                let project = project_key(&project);
                let Some(existing) = self.definitions.get(&id).cloned() else {
                    self.shared.fail("Automation no longer exists.");
                    return;
                };
                if existing.project != project {
                    self.shared
                        .fail("Automation does not belong to that project.");
                    return;
                }
                let result = self
                    .store
                    .as_mut()
                    .expect("checked storage")
                    .enqueue_manual(&existing, now_ms());
                match result {
                    Ok(_) => self.shared.clear_error(),
                    Err(error) => self.shared.fail(error),
                }
            }
        }
    }
}
