use crate::live::Live;
use caelum_core::application::swarm::Role;

#[derive(Clone, Copy, Hash, PartialEq, Eq)]
pub(crate) enum TranscriptPane {
    Main,
    Split,
    Orchestrator(Option<Role>),
}

impl TranscriptPane {
    pub(super) fn prefix(self) -> &'static str {
        match self {
            Self::Main => "live",
            Self::Split => "split",
            Self::Orchestrator(_) => "orchestrator",
        }
    }

    pub(crate) fn scroll_key(self, index: usize) -> String {
        format!("{}-transcript-{index}", self.prefix())
    }

    pub(crate) fn rows_key(self, index: usize) -> String {
        format!("{}-rows-{index}", self.prefix())
    }

    pub(super) fn header_key(self, index: usize) -> String {
        match self {
            Self::Orchestrator(Some(stage)) => format!("orchestrator-report-{index}-{stage:?}"),
            _ => format!("{}-header-{index}", self.prefix()),
        }
    }

    pub(super) fn report(self, l: &Live, index: usize) -> Option<&str> {
        let Self::Orchestrator(Some(stage)) = self else {
            return None;
        };
        crate::swarm::report(l.app.sessions.get(index)?.swarm.run.as_deref()?, stage)
    }

    pub(super) fn clearance(self, l: &Live) -> f32 {
        if !matches!(self, Self::Orchestrator(_)) && crate::split::stacked_composer(l) {
            0.0
        } else {
            crate::composer::clearance()
        }
    }
}
