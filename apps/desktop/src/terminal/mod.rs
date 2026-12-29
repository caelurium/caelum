//! Persistent local terminal tabs, owned by the checkout that opened them.
mod keys;
mod screen;
mod session;
mod shell;

pub(crate) use keys::encode;
pub(crate) use screen::{CELL_H, Cells, screen};
pub(crate) use session::{MAX_COLS, MAX_ROWS, PtySession, Spawn};

use caelum_core::application::Workspace as Application;
use portable_pty::PtySize;
use rune::Waker;
use std::{
    cell::RefCell,
    time::{Duration, Instant},
};

pub(crate) const MAX_TABS: usize = 6;
const EXIT_GRACE: Duration = Duration::from_millis(120);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct TerminalId(pub(crate) u64);

pub(crate) struct Tab {
    pub id: TerminalId,
    /// The exact project or worktree path that owns this shell. A tab never
    /// follows the active checkout after it is created.
    pub owner: String,
    pub title: String,
    /// Rows above the live screen, including partial wheel deltas.
    pub scrollback_rows: f32,
    pub session: PtySession,
    viewport: RefCell<screen::Viewport>,
}

/// A checkout owns its terminals while its project or saved VM checkout exists.
/// Disconnecting a saved VM keeps its tabs until the checkout is removed.
pub(crate) fn owner_is_open(app: &Application, owner: &str) -> bool {
    if let Some(id) = caelum_core::remote::native::checkout_id(owner) {
        app.remote.saved.checkouts.contains_key(id)
    } else {
        app.project_is_open(owner)
    }
}

#[derive(Default)]
pub(crate) struct Terminals {
    next_id: u64,
    tabs: Vec<Tab>,
    seen: u64,
}

impl Terminals {
    pub(crate) fn owners(&self) -> impl Iterator<Item = &str> {
        self.tabs.iter().map(|tab| tab.owner.as_str())
    }

    pub(crate) fn spawn(
        &mut self,
        owner: &str,
        spawn: Spawn,
        size: PtySize,
        wake: Waker,
    ) -> Result<TerminalId, String> {
        if self.tabs_for(owner).count() >= MAX_TABS {
            return Err("Close a terminal before opening another.".into());
        }
        let session = PtySession::spawn(spawn, size, wake)?;
        Ok(self.insert(owner.to_owned(), None, session))
    }

    /// Insert a static screen for previews and tests. No child, reader, writer
    /// or shell profile is started.
    pub(crate) fn fixture(
        &mut self,
        owner: &str,
        title: impl Into<String>,
        cols: u16,
        rows: u16,
        bytes: &[u8],
    ) -> TerminalId {
        self.insert(
            owner.to_owned(),
            Some(title.into()),
            PtySession::fixture(cols, rows, bytes),
        )
    }

    fn insert(&mut self, owner: String, title: Option<String>, session: PtySession) -> TerminalId {
        let id = TerminalId(self.next_id);
        self.next_id = self.next_id.wrapping_add(1);
        let title = title.unwrap_or_else(|| self.next_title(&owner));
        self.tabs.push(Tab {
            id,
            owner,
            title,
            scrollback_rows: 0.0,
            session,
            viewport: RefCell::default(),
        });
        id
    }

    fn next_title(&self, owner: &str) -> String {
        (1..)
            .map(|index| format!("Terminal {index}"))
            .find(|title| self.tabs_for(owner).all(|tab| tab.title != *title))
            .expect("an unused terminal title")
    }

    pub(crate) fn tabs_for<'a>(&'a self, owner: &'a str) -> impl Iterator<Item = &'a Tab> + 'a {
        self.tabs.iter().filter(move |tab| tab.owner == owner)
    }

    pub(crate) fn get(&self, id: TerminalId) -> Option<&Tab> {
        self.tabs.iter().find(|tab| tab.id == id)
    }

    pub(crate) fn get_mut(&mut self, id: TerminalId) -> Option<&mut Tab> {
        self.tabs.iter_mut().find(|tab| tab.id == id)
    }

    pub(crate) fn remove(&mut self, id: TerminalId) -> bool {
        let Some(index) = self.tabs.iter().position(|tab| tab.id == id) else {
            return false;
        };
        self.tabs.remove(index);
        true
    }

    /// Output and resize revisions are monotonic per session. A waker from the
    /// reader must make the desktop commit even when no app state changed.
    pub(crate) fn poll(&mut self) -> bool {
        let revision = self
            .tabs
            .iter()
            .fold(0u64, |sum, tab| sum.wrapping_add(tab.session.revision()));
        if self.seen == revision {
            return false;
        }
        self.seen = revision;
        true
    }

    /// Close terminals whose checkout is no longer open. A removed VM checkout
    /// closes its tabs; a disconnected VM keeps the last screen until reconnect.
    pub(crate) fn retain_open(&mut self, app: &Application) -> bool {
        let before = self.tabs.len();
        self.tabs.retain(|tab| owner_is_open(app, &tab.owner));
        self.tabs.len() != before
    }

    pub(crate) fn shutdown(&mut self) {
        for tab in &mut self.tabs {
            tab.session.begin_shutdown();
        }
        let deadline = Instant::now() + EXIT_GRACE;
        while Instant::now() < deadline
            && !self.tabs.iter_mut().all(|tab| tab.session.child_exited())
        {
            std::thread::sleep(Duration::from_millis(5));
        }
        for tab in &mut self.tabs {
            tab.session.finish_shutdown();
        }
    }
}

impl Drop for Terminals {
    fn drop(&mut self) {
        self.shutdown();
    }
}
