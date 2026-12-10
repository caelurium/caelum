use caelum_core::application::TranscriptDensity;

use super::{Action, BadgeTone, Entry, Section};

pub(super) fn append(entries: &mut Vec<Entry>, current: TranscriptDensity) {
    for density in TranscriptDensity::ALL {
        entries.push(Entry::new(
            Section::Commands,
            format!("Density: {}", density.label()),
            match density {
                TranscriptDensity::Compact => "Tighter turns and single-line tool pills",
                TranscriptDensity::Comfortable => "Balanced transcript spacing",
                TranscriptDensity::Relaxed => "Extra room for long-form reading",
            },
            None,
            (density == current).then_some(("On", BadgeTone::Accent)),
            "transcript density spacing compact comfortable relaxed",
            Action::Density(density),
        ));
    }
}
