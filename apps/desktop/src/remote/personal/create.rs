//! Cancellable checkout preparation shared by folder pickers and the composer.
use super::{Surface, Target, active, active_mut, browse, checkout};
use crate::{
    Workspace,
    live::{Live, live_mut},
};
use caelum_core::{
    application::Provider,
    remote::{SshMachine, native::SshCheckoutSource},
};
use rune::Waker;

#[cfg(test)]
mod tests;

#[cfg(not(test))]
pub(super) use caelum_core::remote::native::SshCheckoutRequest as Request;
#[cfg(test)]
pub(super) type Request = super::test_support::Request<String>;

#[cfg(not(test))]
pub(super) fn request(
    machine: &SshMachine,
    source: SshCheckoutSource,
    wake: Option<Waker>,
) -> Result<Request, String> {
    caelum_core::remote::native::create_ssh_checkout(machine.clone(), source, move || {
        if let Some(wake) = wake {
            wake();
        }
    })
}

#[cfg(test)]
pub(super) fn request(
    _: &SshMachine,
    _: SshCheckoutSource,
    _: Option<Waker>,
) -> Result<Request, String> {
    Ok(super::test_support::Request(None))
}

pub(super) struct Source {
    pub path: String,
    pub label: String,
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) enum Action {
    Create,
    Clone,
    Open,
}

pub(super) fn action(input: &str) -> Action {
    let path = input.trim();
    if path.is_empty()
        || ((path.starts_with('/') || path.starts_with("~/"))
            && path.trim_end_matches('/').ends_with("/.caelum/checkouts"))
    {
        Action::Create
    } else if !path.starts_with('/') && (path.starts_with("git@") || path.contains("://")) {
        Action::Clone
    } else {
        Action::Open
    }
}

#[derive(Default)]
pub(super) struct State {
    pending: Option<Pending>,
    pub(super) error: Option<String>,
}

struct Pending {
    request: Request,
    target: Target,
    project: Option<String>,
    input: String,
    provider: Option<Provider>,
}

impl State {
    pub(super) fn pending(&self) -> bool {
        self.pending.is_some()
    }

    pub(super) fn cancel(&mut self) {
        *self = Self::default();
    }
}

pub(super) fn start(s: &mut Workspace, machine_id: &str) {
    let l = live_mut(s);
    let p = active(l);
    if p.create.pending() || p.browser(machine_id).is_some_and(browse::Browser::pending) {
        return;
    }
    let Some(target) = Target::capture(l, machine_id) else {
        return;
    };
    let input = p.path.text.trim();
    let source = match action(input) {
        Action::Open => {
            // Spaces at the end can be part of the remote folder's name.
            let root = p.path.text.trim_start().to_owned();
            return checkout::open(l, machine_id, &root);
        }
        Action::Clone => SshCheckoutSource::Repository(input.to_owned()),
        Action::Create => p
            .source
            .as_ref()
            .map_or(SshCheckoutSource::Workspace, |source| {
                SshCheckoutSource::Project(source.path.clone())
            }),
    };
    let pending = request(&target.machine, source, l.waker()).map(|request| Pending {
        request,
        target,
        project: p.source.as_ref().map(|source| source.path.clone()),
        input: input.to_owned(),
        provider: p.provider,
    });
    let create = &mut active_mut(l).create;
    match pending {
        Ok(pending) => {
            create.pending = Some(pending);
            create.error = None;
        }
        Err(error) => create.error = Some(error),
    }
}

pub(super) fn poll(l: &mut Live, surface: Option<Surface>) -> bool {
    let p = active(l);
    let Some(pending) = &p.create.pending else {
        return false;
    };
    if !pending.target.matches(surface, &p.view, &l.app)
        || p.source.as_ref().map(|source| source.path.as_str()) != pending.project.as_deref()
        || p.path.text.trim() != pending.input
    {
        active_mut(l).create.cancel();
        return true;
    }
    let Some(result) = pending.request.try_recv() else {
        return false;
    };
    let pending = active_mut(l)
        .create
        .pending
        .take()
        .expect("completed request");
    if let Err(error) = result.and_then(|root| {
        let url = (action(&pending.input) == Action::Clone).then_some(pending.input.as_str());
        checkout::activate(l, &pending.target.machine_id, &root, pending.provider, url)
    }) {
        active_mut(l).create.error = Some(error);
    }
    true
}
