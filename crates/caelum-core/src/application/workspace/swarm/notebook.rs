use super::*;
use crate::application::swarm::NotebookPage;

impl Workspace {
    pub(in crate::application::workspace) fn observe_explorer_notes(
        &mut self,
        child: usize,
        text: &str,
    ) {
        let Some((i, slot)) = self.swarm_lead(child) else {
            return;
        };
        for to in self.sessions[i].run_mut().observe_notes(slot, text) {
            self.send_notebook_page(i, to);
        }
        if self.sessions[i].swarm.run.as_ref().unwrap().mail_pending() {
            self.dispatch_swarm(i);
        }
    }

    pub(super) fn send_notebook_page(&mut self, i: usize, slot: usize) {
        let session = &self.sessions[i];
        let run = session.swarm.run.as_ref().unwrap();
        let Some((page, text)) = run.notebook_update(slot) else {
            return;
        };
        if self.pending.values().any(|p| {
            matches!(p, Pending::Swarm(r) if r.index == i && r.id == run.id
            && matches!(&r.step, Step::Notebook(s) if s.slot == slot && s.attempt == page.attempt))
        }) {
            return;
        }
        let Some(parent) = session.key().and_then(|lead| run.owner(slot, &lead)) else {
            return;
        };
        let op = Operation::Notebook {
            child: run.workers[slot].state.key().unwrap().clone(),
            parent: parent.id,
            attempt: page.attempt,
            revision: page.revision,
            text,
        };
        self.swarm_request(i, Step::Notebook(page), Command::Swarm(Box::new(op)));
    }

    pub(super) fn finish_notebook_page(
        &mut self,
        i: usize,
        page: NotebookPage,
        result: Result<Reply, String>,
    ) {
        let run = self.sessions[i].run_mut();
        if run.worker_retired(page.slot) || run.workers[page.slot].attempt() != page.attempt {
            return;
        }
        let slot = page.slot;
        let accepted = matches!(result, Ok(Reply::Swarm(o)) if matches!(*o, Outcome::NotebookSent));
        run.notebook.as_mut().unwrap().finish_page(page, accepted);
        if accepted {
            self.send_notebook_page(i, slot);
        } else {
            run.record(
                Some(slot),
                "Notebook delivery unconfirmed; notes remain in the shared notebook",
            );
        }
        self.dispatch_swarm(i);
    }

    pub(super) fn request_group_report(&mut self, i: usize) {
        let session = &self.sessions[i];
        let run = session.swarm.run.as_ref().unwrap();
        if !run.group_report_due()
            || self.pending.values().any(|p| {
                matches!(p, Pending::Swarm(r)
            if r.index == i && r.id == run.id && matches!(r.step, Step::GroupReport(..)))
            })
        {
            return;
        }
        let Some(slot) = run.group_reporter() else {
            self.publish_group_report(i, None);
            self.review_settled_swarm(i);
            return;
        };
        let Some(parent) = session.key().and_then(|lead| run.owner(slot, &lead)) else {
            return;
        };
        let round = run.notebook.as_ref().unwrap().round;
        let op = Operation::GroupReport {
            child: run.workers[slot].state.key().unwrap().clone(),
            parent: parent.id,
            prompt: format!("Write one explorer group report to the orchestrator on behalf of the whole team. \
                Use the shared notebook and final reports below. Separate confirmed findings with file:line evidence, \
                disagreements, and unanswered questions or coverage gaps. Do not call tools or edit files.\n\n\
                Swarm goal: {}\nPinned base: {}\n\n{}", run.goal, run.base().unwrap_or_default(), run.group_material()),
        };
        self.sessions[i]
            .run_mut()
            .record(Some(slot), "Writing the explorer group report");
        self.swarm_request(
            i,
            Step::GroupReport(slot, round),
            Command::Swarm(Box::new(op)),
        );
    }

    pub(super) fn finish_group_report(
        &mut self,
        i: usize,
        slot: usize,
        round: u64,
        result: Result<Reply, String>,
    ) {
        let run = self.sessions[i].swarm.run.as_ref().unwrap();
        if !run.group_report_due()
            || run.notebook.as_ref().is_none_or(|b| b.round != round)
            || run.group_reporter().is_some_and(|current| current != slot)
        {
            self.request_group_report(i);
            self.review_settled_swarm(i);
            return;
        }
        let text = match result {
            Ok(Reply::Swarm(o)) if !run.worker_retired(slot) => match *o {
                Outcome::Confirmation(Role::Explore, text) => Some(text),
                _ => None,
            },
            _ => None,
        };
        self.publish_group_report(i, text.as_deref().map(|s| (slot, s)));
        self.review_settled_swarm(i);
    }

    pub(super) fn publish_group_report(&mut self, i: usize, synthesis: Option<(usize, &str)>) {
        let session = &mut self.sessions[i];
        let run = Arc::make_mut(session.swarm.run.as_mut().unwrap());
        let reply = run.group_reply(synthesis);
        run.finish_confirmation(Role::Explore, reply, &mut session.conversation);
    }
}
