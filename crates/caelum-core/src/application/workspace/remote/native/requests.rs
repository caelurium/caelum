use super::{Pending, Workspace};
use crate::{
    application::{Command, Event},
    remote::native::{checkout_id, Binding},
};
use std::collections::BTreeSet;

impl Workspace {
    pub(in crate::application::workspace) fn track_native_request(
        &mut self,
        id: u64,
        command: &mut Command,
        pending: &Pending,
    ) {
        let project = match pending {
            // Boat checks the base before the VM provider starts a thread.
            Pending::CheckHandoff(i) => Some(self.sessions[*i].scope.project.as_str()),
            _ => Binding::owner(command).map(|p| p.as_str()),
        };
        if let Some(project) = project.filter(|p| checkout_id(p).is_some()) {
            self.remote.native_requests.insert(id, project.to_owned());
        }
    }

    /// End this attachment's requests, including effects still held behind a local save.
    /// History and the new broker snapshots decide what actually happened on the VM.
    #[must_use = "deliver the retired request completions before applying reconnect events"]
    pub fn native_connection_lost(&mut self, project: &str) -> Vec<Event> {
        self.disconnect_pool(project);
        let owns = |p: &str| {
            crate::remote::native::lane(project)
                .is_some_and(|l| Some(l) == crate::remote::native::lane(p))
        };
        for session in self.sessions.iter_mut().filter(|s| owns(&s.scope.project)) {
            if let Some(run) = session
                .swarm
                .run
                .as_mut()
                .filter(|r| r.setup.pool.is_empty())
            {
                std::sync::Arc::make_mut(run).restore();
            }
            session.revision += 1;
            session.queue_paused = true;
            session.usage = Default::default();
            session.interrupt_side_question("VM connection closed.");
            session.disconnected = session.remote_id.is_some();
            session.conversation.set_working(false);
        }
        self.deferred_lists.retain(|scope, _| !owns(&scope.project));
        self.detail_queue
            .retain(|i| !owns(&self.sessions[*i].scope.project));
        self.dirty_checkouts.retain(|p| !owns(p));
        self.refresh_after.retain(|_, t| !owns(t.project()));
        let ids: BTreeSet<_> = self
            .remote
            .native_requests
            .iter()
            .filter_map(|(&id, owner)| owns(owner).then_some(id))
            .collect();
        if ids.is_empty() {
            return Vec::new();
        }
        let mut unsent = Vec::new();
        let mut keep = |(id, cmd): &(u64, Command)| {
            let retire = ids.contains(id);
            if retire
                && matches!(cmd,Command::Swarm(op) if matches!(op.as_ref(),crate::application::swarm::Operation::Handoff{lookup:false,..} | crate::application::swarm::Operation::DeliverQuestions{..}))
            {
                unsent.push(*id);
            }
            !retire
        };
        self.outgoing.retain(&mut keep);
        self.ready_outgoing.retain(&mut keep);
        self.durable_outgoing.retain(&mut keep);
        self.persistence.retain_saving_commands(keep);
        self.requeue_unsent_mail(&unsent);
        let error = "VM connection closed. Delivery is unconfirmed; check the session history before retrying.";
        ids.into_iter()
            .map(|r| Event::Completed(r, Err(error.into())))
            .collect()
    }
}
