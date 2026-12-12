use std::time::Duration;

use rune::{TextEdit, Tx};
use rune_kit::{
    diff::{self, DiffState},
    shell::PaneState,
};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Sample {
    pub title: String,
    pub secondary_title: String,
    pub prompt: String,
    pub command: String,
    pub output: String,
    pub response: String,
    pub draft: String,
    pub patch: String,
}

pub struct Turn {
    pub prompt: String,
    phase: Response,
    pub tool: Option<Disclosure>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Disclosure {
    Closed,
    Open,
}

enum Response {
    Complete(String),
    Streaming {
        text: &'static str,
        visible: String,
        clock: StreamClock,
    },
    Stopped(String),
}

enum StreamClock {
    NotDrawn,
    Running { since: f64 },
}

impl Turn {
    pub fn response(&self) -> &str {
        match &self.phase {
            Response::Complete(text) | Response::Stopped(text) => text,
            Response::Streaming { visible, .. } => visible,
        }
    }

    pub fn working(&self) -> bool {
        matches!(self.phase, Response::Streaming { .. })
    }

    pub fn stopped(&self) -> bool {
        matches!(self.phase, Response::Stopped(_))
    }

    pub fn toggle_tool(&mut self) {
        self.tool = self.tool.map(|disclosure| match disclosure {
            Disclosure::Open => Disclosure::Closed,
            Disclosure::Closed => Disclosure::Open,
        });
    }

    pub fn expanded(&self) -> bool {
        self.tool == Some(Disclosure::Open)
    }
}

pub struct Session {
    pub title: String,
    pub draft: TextEdit,
    pub turns: Vec<Turn>,
}

impl Session {
    fn new(title: String) -> Self {
        Self {
            title,
            draft: TextEdit::new(""),
            turns: Vec::new(),
        }
    }

    pub fn working(&self) -> bool {
        self.turns.last().is_some_and(Turn::working)
    }

    pub fn stop(&mut self) {
        if let Some(turn) = self.turns.last_mut()
            && let Response::Streaming { visible, .. } = &mut turn.phase
        {
            turn.phase = Response::Stopped(std::mem::take(visible));
        }
    }
}

struct ParkedDocks {
    sidebar: PaneState,
    inspector: PaneState,
    tab: crate::panels::Screen,
    terminal: bool,
}

pub struct Workspace {
    pub handle: Option<rune::AppHandle<Self>>,
    pub live: Option<crate::live::Live>,
    pub sample: Sample,
    pub sessions: Vec<Session>,
    pub selected: usize,
    pub(crate) clock: f64,
    pub(crate) copy_feedback: crate::copy_feedback::Feedback,
    pub sidebar: PaneState,
    /// Temporarily floats over the conversation when the docked panes don't fit.
    pub(crate) compact_sidebar: PaneState,
    pub inspector: PaneState,
    parked_docks: Option<ParkedDocks>,
    pub detail_inspector: PaneState,
    pub diff: DiffState,
}

impl Workspace {
    pub fn new() -> Self {
        let sample: Sample =
            serde_json::from_str(include_str!("../../../docs/design/workspace.json"))
                .expect("valid shared workspace fixture");
        let mut first = Session::new(sample.title.clone());
        first.draft = TextEdit::new(sample.draft.clone());
        first.turns.push(Turn {
            prompt: sample.prompt.clone(),
            phase: Response::Complete(sample.response.clone()),
            tool: Some(Disclosure::Closed),
        });
        let second = Session::new(sample.secondary_title.clone());
        let diff = DiffState::new(diff::parse(&sample.patch));
        let sidebar = PaneState::new(272.0).range(200.0, 360.0);
        Self {
            handle: None,
            live: None,
            sample,
            sessions: vec![first, second],
            selected: 0,
            clock: 0.0,
            copy_feedback: Default::default(),
            sidebar,
            compact_sidebar: sidebar.collapsed(),
            inspector: PaneState::new(460.0).range(280.0, 560.0).collapsed(),
            parked_docks: None,
            detail_inspector: PaneState::new(460.0).range(280.0, 560.0),
            diff,
        }
    }

    pub fn live(project: Option<String>) -> Self {
        let mut workspace = Self::new();
        workspace.live = Some(crate::live::Live::new(project));
        workspace
    }

    pub fn title(&self) -> &str {
        if let Some(live) = &self.live {
            if live.panels.screen == crate::panels::Screen::Home {
                return "Home";
            }
            if live.panels.screen == crate::panels::Screen::Overview {
                return "Overview";
            }
            if live.panels.screen == crate::panels::Screen::Remote {
                return live
                    .app
                    .remote
                    .saved
                    .selected
                    .as_ref()
                    .and_then(|id| live.app.remote.saved.checkouts.get(id))
                    .map_or("Remote checkout", |c| {
                        c.thread.heading().unwrap_or_else(|| c.title())
                    });
            }
            live.app
                .selected
                .map(|i| live.app.sessions[i].title.as_str())
                .unwrap_or("Caelum")
        } else {
            &self.active().title
        }
    }

    pub fn working(&self) -> bool {
        self.live
            .as_ref()
            .map_or_else(|| self.active().working(), |live| live.working())
    }

    pub fn stop(&mut self) {
        if let Some(live) = &mut self.live {
            live.stop();
        } else {
            self.active_mut().stop();
        }
    }

    pub fn focus(&mut self) {
        if let Some(live) = &mut self.live {
            live.focus();
        } else {
            self.active_mut().draft.focused = true;
        }
    }

    pub(crate) fn finish_sidebar_navigation(&mut self) {
        // A temporary sidebar may disappear when the thread's docks return.
        if self.compact_sidebar.is_peeking() || self.parked_docks.is_some() {
            self.compact_sidebar.end_peek();
            self.focus();
        }
    }

    pub fn active(&self) -> &Session {
        &self.sessions[self.selected]
    }

    pub fn active_mut(&mut self) -> &mut Session {
        &mut self.sessions[self.selected]
    }

    pub fn new_session(&mut self) {
        if let Some(live) = &mut self.live {
            if live.panels.screen == crate::panels::Screen::Remote {
                if let Some(id) = live.app.remote.saved.selected.clone()
                    && live.panels.overlay().is_none()
                    && (live.app.can_open_vm_session(&id) || live.app.can_start_vm_session(&id))
                {
                    crate::remote::new_thread(self, &id);
                } else {
                    crate::panels::open_launcher(self);
                }
                return;
            }
            live.new_session();
            return;
        }
        self.selected = self.sessions.len();
        let mut session = Session::new("New session".into());
        session.draft.focused = true;
        self.sessions.push(session);
    }

    pub fn send(&mut self, tx: &mut Tx) {
        if crate::home::is_home(self) {
            crate::home::send(self, tx);
            return;
        }
        if self.live.is_some() && crate::commands::dispatch(self, tx) {
            return;
        }
        if let Some(live) = &mut self.live {
            live.send(tx);
            return;
        }
        let session = self.active_mut();
        let prompt = session.draft.text.trim().to_owned();
        if prompt.is_empty() || session.working() {
            return;
        }
        if session.turns.is_empty() {
            session.title = prompt
                .lines()
                .next()
                .unwrap_or(&prompt)
                .chars()
                .take(48)
                .collect();
        }
        session.turns.push(Turn {
            prompt,
            phase: Response::Streaming {
                text: "## Reviewing the details\n\nThis is a **simulated response** so you can try Rune’s interaction and rendering.\n\n- Resize the sidebar and changes inspector.\n- Switch sessions while this reply arrives; each draft stays with its session.\n- Select or copy text, then try a multiline message.\n\n```css\n.workspace {\n  --radius: 12px;\n  --space: 16px;\n  --motion: 160ms;\n}\n```\n\nOpen **Changes** to compare the sample patch.",
                visible: String::new(),
                clock: StreamClock::NotDrawn,
            },
            tool: None,
        });
        session.draft.clear();
        session.draft.focused = true;
        tx.scroll_to_bottom(format!("transcript-{}", self.selected));
        tx.wake_after(Duration::from_millis(25));
    }
}

pub fn poll(s: &mut Workspace, now: f64, tx: &mut Tx) -> bool {
    s.clock = now;
    let feedback_expired = s.copy_feedback.expire(now);
    // Overview and PR review start with the full canvas. Reopening or resizing
    // a dock there is independent of the thread's layout.
    let mut docks_changed = false;
    if let Some(l) = &mut s.live {
        if l.dedicated_workspace() {
            if s.parked_docks.is_none() {
                s.parked_docks = Some(ParkedDocks {
                    sidebar: s.sidebar,
                    inspector: s.inspector,
                    tab: l.panels.inspector,
                    terminal: l.panels.terminal.is_open(),
                });
                s.sidebar.set_open(false);
                s.inspector.set_open(false);
                l.panels.terminal.restore_visibility(false);
                docks_changed = true;
            }
        } else if let Some(docks) = s.parked_docks.take() {
            s.sidebar = docks.sidebar;
            // Home and remote checkout entry choose their own inspector.
            if !matches!(
                l.panels.screen,
                crate::panels::Screen::Home | crate::panels::Screen::Remote
            ) {
                s.inspector = docks.inspector;
                l.panels.inspector = docks.tab;
            }
            l.panels.terminal.restore_visibility(docks.terminal);
            docks_changed = true;
        }
    }
    // Closing a pane or widening the window ends the temporary sidebar.
    if s.compact_sidebar.is_peeking() && !s.peeks_sidebar() {
        s.compact_sidebar.end_peek();
    }
    let sidebar_visible = s.sidebar_visible();
    if let Some(live) = &mut s.live {
        live.clock = now;
        if !sidebar_visible {
            live.feed.hidden();
        }
        crate::remote::native::ensure_terminal(live);
        let mut changed = live.poll(tx);
        if s.inspector.is_open() && live.panels.inspector == crate::panels::Screen::Files {
            changed |= crate::panels::poll_files(live, tx);
        }
        changed |= crate::panels::poll_terminal_open(live, tx);
        if !live.app.remote.removed.is_empty() {
            return crate::remote::finish_removals(s);
        }
        if live.panels.overlay() == Some(crate::panels::Screen::VmSetup)
            && live.remote.setup == crate::remote::Setup::Handoff
            && live.app.enter_confirmed_vm()
        {
            crate::remote::enter_new(s);
            return true;
        }
        return feedback_expired || crate::context::sync(live, tx) || changed || docks_changed;
    }
    let mut changed = feedback_expired;
    for session in &mut s.sessions {
        let Some(turn) = session.turns.last_mut() else {
            continue;
        };
        let Response::Streaming {
            text,
            visible,
            clock,
        } = &mut turn.phase
        else {
            continue;
        };
        let start = match clock {
            StreamClock::NotDrawn => {
                *clock = StreamClock::Running { since: now };
                now
            }
            StreamClock::Running { since } => *since,
        };
        let count = ((now - start).max(0.0) * 90.0) as usize;
        let next: String = text.chars().take(count).collect();
        if next.len() == text.len() {
            turn.phase = Response::Complete(next);
            changed = true;
        } else {
            changed |= *visible != next;
            *visible = next;
            tx.wake_after(Duration::from_millis(25));
        }
    }
    if changed {
        tx.animated();
    }
    changed
}
