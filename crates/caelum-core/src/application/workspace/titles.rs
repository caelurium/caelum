use super::{Pending, Workspace};
use crate::application::{Command, Provider, SessionKey};

const TURN_INTERVAL: u8 = 3;
const IDLE_REFRESH_MS: u64 = 12 * 60 * 60 * 1_000;

#[derive(Default)]
enum RefreshPhase {
    #[default]
    Initial,
    Generated,
    Updating(Update),
}

#[derive(Default)]
pub(super) struct Automatic {
    turns: u8,
    barrier: u64,
    phase: RefreshPhase,
}

struct Update {
    request: u64,
    owner: SessionKey,
    title: Option<String>,
}

pub(super) enum TitleState {
    Automatic(Automatic),
    Manual,
}

impl Default for TitleState {
    fn default() -> Self {
        Self::Automatic(Automatic::default())
    }
}

impl TitleState {
    pub(super) fn restored(manual: bool, turns: u8) -> Self {
        if manual {
            Self::Manual
        } else {
            Self::Automatic(Automatic {
                turns: turns.min(TURN_INTERVAL),
                ..Automatic::default()
            })
        }
    }

    pub(super) fn manual(&self) -> bool {
        matches!(self, Self::Manual)
    }

    pub(super) fn turns(&self) -> u8 {
        match self {
            Self::Automatic(state) => state.turns,
            Self::Manual => 0,
        }
    }

    pub(super) fn allows_snapshot(&self, request: u64) -> bool {
        matches!(self, Self::Automatic(state) if request > state.barrier)
    }

    pub(super) fn note_live_rename(&mut self, request: u64) {
        if let Self::Automatic(state) = self {
            state.barrier = request;
            if matches!(state.phase, RefreshPhase::Initial) {
                state.phase = RefreshPhase::Generated;
            }
        }
    }

    fn due(&self, provider: Provider) -> bool {
        match self {
            Self::Automatic(state) => {
                let threshold = if provider == Provider::Codex
                    && matches!(state.phase, RefreshPhase::Initial)
                {
                    1
                } else {
                    TURN_INTERVAL
                };
                state.turns >= threshold
            }
            Self::Manual => false,
        }
    }

    pub(super) fn updating(&self, owner: &SessionKey) -> bool {
        matches!(
            self,
            Self::Automatic(Automatic {
                phase: RefreshPhase::Updating(update),
                ..
            }) if &update.owner == owner
        )
    }

    pub(super) fn prompt_started(&mut self, last_activity: Option<u64>, now: u64) {
        let Self::Automatic(state) = self else {
            return;
        };
        if last_activity.is_some_and(|at| now.saturating_sub(at) >= IDLE_REFRESH_MS) {
            // Leave one successful turn before refresh so the new prompt is in history.
            state.turns = state.turns.max(TURN_INTERVAL - 1);
        }
    }

    pub(super) fn completed_turn(&mut self) {
        if let Self::Automatic(state) = self {
            state.turns = state.turns.saturating_add(1).min(TURN_INTERVAL);
        }
    }
}

impl Workspace {
    /// A background draft can be named before the provider assigns a thread ID.
    pub(super) fn name_draft(&mut self, index: usize, title: &str) -> Result<(), String> {
        let title = title.trim();
        if title.is_empty() || title.chars().count() > 200 || title.chars().any(char::is_control) {
            return Err("Use a single-line title of 1–200 characters.".into());
        }
        let session = self
            .sessions
            .get_mut(index)
            .filter(|s| s.remote_id.is_none())
            .ok_or("Expected a new session.")?;
        session.title = title.into();
        session.title_state = TitleState::Manual;
        Ok(())
    }

    pub(super) fn refresh_title(&mut self, index: usize) {
        let session = &self.sessions[index];
        if self.focus_model(&session.scope).is_none()
            && session.title_state.due(session.scope.provider)
        {
            self.update_title(index, None);
        }
    }

    pub(super) fn update_title(&mut self, index: usize, title: Option<String>) {
        let session = &self.sessions[index];
        if session.title_state.manual()
            || title.as_ref() == Some(&session.title)
            || session.archived()
            || session.archiving()
            || session.forgotten()
            || session.deleting()
            || session.disconnected
        {
            return;
        }
        let Some(key) = session.key() else {
            return;
        };
        if session.title_state.updating(&key) || self
            .pending
            .values()
            .any(|pending| matches!(pending, Pending::ConversationControl(_,owner,super::controls::Operation::Rename(_)) if *owner == key))
        {
            return;
        }

        let command = match &title {
            Some(title) => Command::Rename(key.clone(), title.clone()),
            None => Command::RegenerateTitle(key.clone()),
        };
        let request = self.request(command, Pending::RegenerateTitle(index));
        if let TitleState::Automatic(state) = &mut self.sessions[index].title_state {
            state.turns = 0;
            state.phase = RefreshPhase::Updating(Update {
                request,
                owner: key,
                title,
            });
        }
    }

    pub(super) fn finish_title_update(&mut self, index: usize, request: u64, success: bool) {
        let session = &mut self.sessions[index];
        let key = session.key();
        let TitleState::Automatic(state) = &mut session.title_state else {
            return;
        };
        if matches!(&state.phase, RefreshPhase::Updating(update) if update.request == request) {
            let RefreshPhase::Updating(update) =
                std::mem::replace(&mut state.phase, RefreshPhase::Generated)
            else {
                unreachable!();
            };
            if key.as_ref() == Some(&update.owner) {
                if let Some(title) = update.title.filter(|_| success) {
                    session.title = title;
                    session.title_state.note_live_rename(self.next_request);
                }
                self.refresh_title(index);
            }
        }
    }
}
