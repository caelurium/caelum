use crate::live::Live;

#[derive(Clone, Copy, Hash, PartialEq, Eq)]
pub(crate) enum TranscriptPane {
    Main,
    Split,
    Orchestrator,
}

impl TranscriptPane {
    pub(super) fn prefix(self) -> &'static str {
        match self {
            Self::Main => "live",
            Self::Split => "split",
            Self::Orchestrator => "orchestrator",
        }
    }

    pub(crate) fn scroll_key(self, index: usize) -> String {
        format!("{}-transcript-{index}", self.prefix())
    }

    pub(super) fn clearance(self, l: &Live) -> f32 {
        if self != Self::Orchestrator && crate::split::stacked_composer(l) {
            0.0
        } else {
            crate::composer::clearance()
        }
    }
}
