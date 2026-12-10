//! Persistent local terminal tabs, owned by the checkout that opened them.
mod keys;
mod session;

pub(crate) use keys::encode;
pub(crate) use session::{MAX_COLS, MAX_ROWS, PtySession, Spawn};

use caelum_core::application::Workspace as Application;
use rune::Waker;

pub(crate) const MAX_TABS: usize = 6;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct TerminalId(pub(crate) u64);

pub(crate) struct Tab {
    pub id: TerminalId,
    /// The exact project or worktree path that owns this shell. A tab never
    /// follows the active checkout after it is created.
    pub owner: String,
    pub title: String,
    pub session: PtySession,
}

#[derive(Default)]
pub(crate) struct Terminals {
    next_id: u64,
    tabs: Vec<Tab>,
}

impl Terminals {
    pub(crate) fn spawn(
        &mut self,
        owner: &str,
        spawn: Spawn,
        cols: u16,
        rows: u16,
        wake: Waker,
    ) -> Result<TerminalId, String> {
        if self.tabs_for(owner).count() >= MAX_TABS {
            return Err("Close a terminal before opening another.".into());
        }
        let session = PtySession::spawn(spawn, cols, rows, wake)?;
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
            session,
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

    pub(crate) fn remove(&mut self, id: TerminalId) -> bool {
        let Some(index) = self.tabs.iter().position(|tab| tab.id == id) else {
            return false;
        };
        self.tabs.remove(index);
        true
    }

    /// Close terminals whose checkout is no longer open. A removed VM checkout
    /// closes its tabs; a disconnected VM keeps the last screen until reconnect.
    pub(crate) fn retain_open(&mut self, app: &Application) -> bool {
        let before = self.tabs.len();
        self.tabs.retain(|tab| {
            if let Some(id) = caelum_core::remote::native::checkout_id(&tab.owner) {
                app.remote.saved.checkouts.contains_key(id)
            } else {
                app.project_is_open(&tab.owner)
            }
        });
        self.tabs.len() != before
    }

    pub(crate) fn shutdown(&mut self) {
        for tab in &mut self.tabs {
            tab.session.shutdown();
        }
    }
}

impl Drop for Terminals {
    fn drop(&mut self) {
        self.shutdown();
    }
}
