//! Transcript rhythm shared by live rows, virtual estimates and tool cards.

use caelum_core::application::TranscriptDensity;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Density {
    pub preset: TranscriptDensity,
    pub transcript_gap: f32,
    pub transcript_py: f32,
    pub row_gap: f32,
    pub row_py: f32,
    pub item_gap: f32,
    pub folded_py: f32,
    pub tool_py: f32,
    pub tool_gap: f32,
    pub estimated_row_height: f32,
    pub bubble_gap: f32,
    pub bubble_px: f32,
    pub bubble_py: f32,
}

pub fn density(preset: TranscriptDensity) -> Density {
    match preset {
        TranscriptDensity::Compact => Density {
            preset,
            transcript_gap: 14.0,
            transcript_py: 14.0,
            row_gap: 10.0,
            row_py: 7.0,
            item_gap: 6.0,
            folded_py: 2.0,
            tool_py: 3.0,
            tool_gap: 4.0,
            estimated_row_height: 96.0,
            bubble_gap: 6.0,
            bubble_px: 11.0,
            bubble_py: 7.0,
        },
        TranscriptDensity::Comfortable => Density {
            preset,
            transcript_gap: 20.0,
            transcript_py: 20.0,
            row_gap: 14.0,
            row_py: 10.0,
            item_gap: 12.0,
            folded_py: 3.0,
            tool_py: 6.0,
            tool_gap: 6.0,
            estimated_row_height: 128.0,
            bubble_gap: 10.0,
            bubble_px: 14.0,
            bubble_py: 9.0,
        },
        TranscriptDensity::Relaxed => Density {
            preset,
            transcript_gap: 28.0,
            transcript_py: 30.0,
            row_gap: 20.0,
            row_py: 15.0,
            item_gap: 18.0,
            folded_py: 5.0,
            tool_py: 9.0,
            tool_gap: 9.0,
            estimated_row_height: 176.0,
            bubble_gap: 12.0,
            bubble_px: 16.0,
            bubble_py: 12.0,
        },
    }
}

impl Density {
    pub fn compact(self) -> bool {
        self.preset == TranscriptDensity::Compact
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_order_the_vertical_rhythm() {
        let compact = density(TranscriptDensity::Compact);
        let comfortable = density(TranscriptDensity::Comfortable);
        let relaxed = density(TranscriptDensity::Relaxed);
        for value in [
            |d: Density| d.transcript_gap,
            |d: Density| d.row_gap,
            |d: Density| d.row_py,
            |d: Density| d.item_gap,
            |d: Density| d.tool_py,
            |d: Density| d.estimated_row_height,
        ] {
            assert!(value(compact) < value(comfortable));
            assert!(value(comfortable) < value(relaxed));
        }
        assert!(compact.compact());
        assert!(!comfortable.compact());
    }
}
