use super::Live;
use crate::Workspace;
use caelum_core::application::{ProviderRuntime, Runtime, Store};
use rune::Waker;

pub fn setup(s: &mut Workspace, wake: Waker) {
    s.math.set_waker(wake.clone());
    if let Some(live) = &mut s.live {
        live.diagrams = crate::diagrams::State::new(wake.clone());
        if !live.evaluation && !live.fixture {
            live.start(Store(Store::default_path()), wake);
        }
    }
}

impl Live {
    pub(crate) fn schedule(&self) {
        if let Some(wake) = &self.wake {
            wake();
        }
    }

    pub(crate) fn waker(&self) -> Option<Waker> {
        self.wake.clone()
    }

    pub(crate) fn start(&mut self, store: Store, wake: Waker) {
        match store.lock() {
            Ok(lock) => self.store_lock = Some(lock),
            Err(error) => {
                self.app.store_unavailable(error);
                return;
            }
        }
        let notify = wake.clone();
        match caelum_api::Server::start(store.0.with_extension("api.json"), move || notify()) {
            Ok(server) => self.api = Some(server),
            Err(error) => eprintln!("Caelum API: {error}"),
        }
        self.start_locked(store, wake);
    }

    fn start_locked(&mut self, store: Store, wake: Waker) {
        self.wake = Some(wake.clone());
        self.feed.start_project_icons(wake.clone());
        self.media = crate::media::State::new(wake.clone());
        let mut providers = ProviderRuntime::default();
        if self.api.is_some() {
            caelum_core::desktop::enable_mcp(
                &store.0,
                &mut providers.codex,
                &mut providers.opencode,
                &mut providers.antigravity,
            );
        }
        self.runtime = Some(Runtime::with_providers(providers, move || wake()));
        crate::composer::voice::refresh(self);
        self.app.enable_store(store.0);
    }

    /// Start a clean reducer under the same lock. The old runtime must never
    /// flush its editor buffers over the replacement on drop.
    pub(super) fn reopen(&mut self, store: Store) {
        let wake = self.waker().expect("running desktop");
        let mut next = Live::new(None);
        next.store_lock = self.store_lock.take();
        next.api = self.api.take();
        next.notifications = std::mem::take(&mut self.notifications);
        next.updates.restart = self.updates.restart.clone();
        next.diagrams = crate::diagrams::State::new(wake.clone());
        *self = next;
        self.start_locked(store, wake);
        self.schedule();
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        drop(self.api.take());
        if self.store_lock.is_none() {
            return;
        }
        self.app.home.draft.text.clone_from(&self.home.editor.text);
        self.panels.remember(&mut self.app);
        for (i, editor) in self.drafts.iter().enumerate() {
            self.app.sessions[i].draft.clone_from(&editor.text);
        }
        drop(self.runtime.take());
        if let Err(error) = self.app.flush() {
            self.updates.abort_restart();
            eprintln!("{error}");
        }
    }
}
