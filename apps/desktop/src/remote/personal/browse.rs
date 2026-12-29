//! Transient SSH directory navigation. Only a successful read updates the path field.
mod folders;
mod panel;
#[cfg(test)]
mod tests;

use super::{State, Surface, Target, active, active_mut};
use crate::{Workspace, live::live_mut};
use caelum_core::application::Workspace as Application;
#[cfg(not(test))]
use caelum_core::remote::native::{SshDirectoryRequest as Request, browse_ssh_directory};
use caelum_core::remote::{SshMachine, native::SshDirectory};
use rune::{Tx, Waker};

#[cfg(test)]
type Request = super::test_support::Request<SshDirectory>;

pub(super) struct Browser {
    target: Target,
    phase: Phase,
    /// Exact field text this browser may replace, including trailing spaces.
    expected: String,
}

enum Phase {
    Loading {
        request: Request,
        requested: Option<String>,
    },
    Ready(Box<folders::Listing>),
    Failed {
        requested: Option<String>,
        error: String,
        retry: bool,
    },
}

impl State {
    pub(super) fn browser(&self, machine_id: &str) -> Option<&Browser> {
        self.browser
            .as_ref()
            .filter(|b| b.target.machine_id == machine_id)
    }
}

impl Browser {
    pub(super) fn pending(&self) -> bool {
        matches!(self.phase, Phase::Loading { .. })
    }

    pub(super) fn ready(target: Target, directory: SshDirectory) -> Self {
        Self {
            expected: directory.path.clone(),
            phase: Phase::Ready(folders::Listing::new(&target.machine_id, directory)),
            target,
        }
    }
}

fn start_phase(machine: &SshMachine, requested: Option<String>, wake: Option<Waker>) -> Phase {
    match request(machine, requested.clone(), wake) {
        Ok(request) => Phase::Loading { request, requested },
        Err(error) => Phase::Failed {
            requested,
            error,
            retry: true,
        },
    }
}

#[cfg(not(test))]
fn request(
    machine: &SshMachine,
    directory: Option<String>,
    wake: Option<Waker>,
) -> Result<Request, String> {
    let wake = wake.ok_or("Folder browsing needs the desktop runtime.")?;
    browse_ssh_directory(machine.clone(), directory, move || wake())
}

#[cfg(test)]
fn request(_: &SshMachine, _: Option<String>, _: Option<Waker>) -> Result<Request, String> {
    Ok(super::test_support::Request(None))
}

fn start_directory(field: &str) -> Result<Option<String>, String> {
    let path = field.trim_start();
    if path.is_empty() {
        Ok(None)
    } else if path.starts_with('/') {
        Ok(Some(path.to_owned()))
    } else {
        Err(
            "Browse needs an absolute path starting with /. Edit the path, then try Browse again."
                .into(),
        )
    }
}

pub(super) fn toggle(s: &mut Workspace, machine_id: &str) {
    let l = live_mut(s);
    if active(l).browser(machine_id).is_some() {
        active_mut(l).browser = None;
        return;
    }
    let Some(target) = Target::capture(l, machine_id) else {
        return;
    };
    let expected = active(l).path.text.clone();
    let phase = match start_directory(&expected) {
        Ok(directory) => start_phase(&target.machine, directory, l.waker()),
        Err(error) => Phase::Failed {
            requested: None,
            error,
            retry: false,
        },
    };
    active_mut(l).browser = Some(Browser {
        target,
        phase,
        expected,
    });
}

fn navigate(s: &mut Workspace, machine_id: &str, directory: Option<String>) {
    let l = live_mut(s);
    let wake = l.waker();
    if let Some(browser) = &mut active_mut(l).browser
        && browser.target.machine_id == machine_id
        && !browser.pending()
    {
        browser.phase = start_phase(&browser.target.machine, directory, wake);
    }
}

pub(crate) fn dismiss(s: &mut Workspace, tx: &mut Tx) -> bool {
    let l = live_mut(s);
    if Surface::current(l).is_none() || active_mut(l).browser.take().is_none() {
        return false;
    }
    tx.focus("ssh-checkout-path", true);
    true
}

pub(super) fn poll(personal: &mut State, surface: Option<Surface>, app: &Application) -> bool {
    let Some(browser) = &mut personal.browser else {
        return false;
    };
    if !browser.target.matches(surface, &personal.view, app)
        || personal.path.text != browser.expected
    {
        personal.browser = None;
        return true;
    }
    let Phase::Loading { request, requested } = &mut browser.phase else {
        return false;
    };
    let Some(result) = request.try_recv() else {
        return false;
    };
    browser.phase = match result {
        Ok(directory) => {
            personal.path.replace_text(&directory.path);
            personal.error = None;
            browser.expected.clone_from(&directory.path);
            Phase::Ready(folders::Listing::new(&browser.target.machine_id, directory))
        }
        Err(error) => Phase::Failed {
            requested: requested.take(),
            error,
            retry: true,
        },
    };
    true
}

fn join(path: &str, name: &str) -> String {
    if path.ends_with('/') {
        format!("{path}{name}")
    } else {
        format!("{path}/{name}")
    }
}

fn parent(path: &str) -> Option<String> {
    let (parent, _) = path.trim_end_matches('/').rsplit_once('/')?;
    Some(if parent.is_empty() { "/" } else { parent }.to_owned())
}
