use super::{Live, ProviderProbe, live_mut};
use crate::Workspace;
use caelum_core::application::{Runtime, Store};
use rune::Waker;

pub fn setup(s: &mut Workspace, wake: Waker) {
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
        self.wake = Some(wake.clone());
        self.media = crate::media::State::new(wake.clone());
        self.automations.attach(wake.clone());
        self.runtime = Some(Runtime::new(move || wake()));
        self.app.enable_store(store.0);
    }
}

impl Drop for Live {
    fn drop(&mut self) {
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

/// Rune's Tx exposes focus only during key handlers. Read the presented focus after
/// navigation (including Tab, pointer and accessibility moves), never from a timer.
pub fn presented_focus(rt: &rune::Runtime<Workspace>) -> Option<Option<String>> {
    let l = rt.state.live.as_ref()?;

    let observation = (rt.stats.commits, rt.has_focus());
    if l.focus_observation.replace(Some(observation)) == Some(observation) {
        return None;
    }
    let focused = rt.presented_focus_key();
    (l.focus_key.as_deref() != focused).then(|| focused.map(str::to_owned))
}

pub fn frame_drawn(rt: &rune::Runtime<Workspace>) {
    crate::latency::drawn(rt);
    crate::updates::drawn(rt);
    if let Some(live) = &rt.state.live
        && !live.fixture
        && !live.evaluation
        && live.provider_probe.get() == ProviderProbe::Frame
        && let Some(handle) = &rt.state.handle
    {
        live.provider_probe.set(ProviderProbe::Pending);
        handle.update(|_, _| {});
    }
    if let Some(focused) = presented_focus(rt)
        && let Some(handle) = &rt.state.handle
    {
        handle.update(move |s, _| {
            live_mut(s).focus_key = focused;
        });
    }
}
