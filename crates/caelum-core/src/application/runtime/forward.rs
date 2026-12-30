use super::{Event, ProviderRuntime, Runtime};
use caelum_protocol::SessionBranchUpdate;
use std::{
    sync::{
        atomic::Ordering,
        mpsc::{Receiver, RecvTimeoutError},
    },
    thread,
    time::Duration,
};

#[cfg(test)]
mod tests;

impl Runtime {
    pub(super) fn subscribe(&mut self, providers: &ProviderRuntime) {
        let local = providers.vm.is_none();
        providers
            .side_output
            .connect(self.sender.clone(), self.wake.clone());
        if local {
            providers
                .updates
                .observe(self.sender.clone(), self.wake.clone());
            providers
                .runner
                .observe(self.sender.clone(), self.wake.clone());
        }
        let branches = providers.branches.clone();
        self.forward(providers.codex.subscribe(), move |event| {
            let update = branches.codex_event(&event);
            with_branch(Event::Codex(event), update)
        });
        let branches = providers.branches.clone();
        self.forward(providers.opencode.subscribe(), move |event| {
            let update = branches.opencode_event(&event);
            with_branch(Event::OpenCode(event), update)
        });
        if local {
            let branches = providers.branches.clone();
            self.forward(providers.antigravity.subscribe(), move |event| {
                let update = branches.antigravity_event(&event);
                with_branch(Event::Antigravity(event), update)
            });
        }
        self.forward(providers.approvals.subscribe(), |value| {
            [Event::Approvals(value)]
        });
        self.forward(providers.questions.subscribe(), |value| {
            [Event::Questions(value)]
        });
        if local {
            self.start_checkout_watch();
        }
    }

    fn forward<T: Send + 'static, Events: IntoIterator<Item = Event>>(
        &mut self,
        receiver: Receiver<T>,
        events: impl Fn(T) -> Events + Send + 'static,
    ) {
        let sender = self.sender.clone();
        let wake = self.wake.clone();
        let closed = self.closed.clone();
        self.forwarders.push(thread::spawn(move || {
            while !closed.load(Ordering::Acquire) {
                match receiver.recv_timeout(Duration::from_millis(100)) {
                    Ok(value) => {
                        for event in events(value) {
                            if sender.send(event).is_err() {
                                return;
                            }
                            // Wake after each event so a full inbox cannot block its branch update.
                            wake();
                        }
                    }
                    Err(RecvTimeoutError::Timeout) => continue,
                    Err(RecvTimeoutError::Disconnected) => break,
                }
            }
        }));
    }
}

fn with_branch(event: Event, update: Option<SessionBranchUpdate>) -> impl Iterator<Item = Event> {
    std::iter::once(event).chain(update.into_iter().map(Event::Branch))
}
