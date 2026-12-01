use super::{Command, ProviderRuntime, Reply, Runtime};
use crate::{
    application::{Store, Task},
    remote::native::NativeTarget,
};
use std::{path::PathBuf, sync::Arc};

#[cfg(test)]
mod tests;

impl ProviderRuntime {
    pub(crate) fn forwarded(access: Arc<crate::remote::native::Access>) -> Self {
        let mut providers = Self::default();
        providers.codex = providers.codex.forwarded(access.clone());
        providers.opencode = providers.opencode.forwarded(access.clone());
        providers.branches = crate::session_branches::SessionBranches::forwarded(access.clone());
        providers.vm = Some(access);
        providers
    }
}
impl Runtime {
    /// Desktop-side workers for a native VM window. No provider event subscriptions or laptop
    /// checkout watchers are started. Reject project operations even if misrouted by a caller.
    pub fn native_desktop(
        target: NativeTarget,
        parent_store: PathBuf,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Self {
        let backend = ProviderRuntime::default();
        let path = target.store_path(&parent_store);
        let usage = backend.usage.clone();
        let mut runtime = Self::with_executor(
            Arc::new(move |cmd| match cmd {
                Command::Load(store @ Store(p)) if p == &path => {
                    target.with_live_profile(&parent_store, || {
                        backend.usage.open(&parent_store);
                        store.load().map(|s| Reply::Snapshot(s.map(Box::new)))
                    })
                }
                Command::Save(store @ Store(p), snapshot) if p == &path => target
                    .with_live_profile(&parent_store, || {
                        store.save(snapshot).map(|()| Reply::Done)
                    }),
                Command::Sound(_)
                | Command::Task(Task::Updates | Task::HostStats | Task::InstalledProviders) => {
                    backend.execute(cmd)
                }
                Command::Task(Task::Stats { filter, .. }) => {
                    target.with_live_profile(&parent_store, || {
                        let (stats, projects) = backend.usage.stats(None, filter)?;
                        Ok(Reply::Task(crate::application::TaskReply::Stats(
                            stats, projects,
                        )))
                    })
                }
                _ => Err("A VM workspace operation cannot run on the laptop.".into()),
            }),
            Arc::new(wake),
        );
        runtime.usage = usage;
        runtime
    }
}
