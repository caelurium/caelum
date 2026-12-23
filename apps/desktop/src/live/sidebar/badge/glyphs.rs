//! Small caps for project markers. Like the Caelum wordmark, each outline has
//! square inner corners, stepped shoulders and reverse-wound counters.
use rune::{Area, Color, El, FillRule, Path, Shape, TextStyle, canvas, text};
use std::sync::LazyLock;

// Half-point grid: a three-pixel stem overlaps a two-pixel step at 2×.
const WIDTH: f32 = 28.;
const HEIGHT: f32 = 16.;
const GAP: f32 = 4.;

// Keep the triangulated outlines independent of the project's palette ink.
static GLYPHS: LazyLock<[(char, Area); 36]> = LazyLock::new(|| {
    [
        ('A', "M2 0H9V2H11V16H8V10H3V16H0V2H2Z M3 3V7H8V3Z"),
        (
            'B',
            "M0 0H9V2H11V7H9V9H11V14H9V16H0Z M3 3V6H8V3Z M3 9V13H8V9Z",
        ),
        ('C', "M2 0H11V3H3V13H11V16H2V14H0V2H2Z"),
        ('D', "M0 0H9V2H11V14H9V16H0Z M3 3V13H8V3Z"),
        ('E', "M2 0H11V3H3V6H9V9H3V13H11V16H2V14H0V2H2Z"),
        ('F', "M2 0H11V3H3V7H9V10H3V16H0V2H2Z"),
        ('G', "M2 0H11V3H3V13H8V10H6V7H11V16H2V14H0V2H2Z"),
        ('H', "M0 0H3V6H8V0H11V16H8V9H3V16H0Z"),
        ('I', "M0 0H9V3H6V13H9V16H0V13H3V3H0Z"),
        ('J', "M2 0H11V14H9V16H2V14H0V11H3V13H8V3H2Z"),
        (
            'K',
            "M0 0H3V6H5V3H8V0H11V5H9V7H7V9H9V11H11V16H8V13H5V10H3V16H0Z",
        ),
        ('L', "M0 0H3V13H9V16H2V14H0Z"),
        ('M', "M0 0H6V2H8V0H11V2H13V16H10V3H8V16H5V3H3V16H0Z"),
        ('N', "M0 0H3V3H5V6H7V9H8V0H11V16H8V13H6V10H4V7H3V16H0Z"),
        ('O', "M2 0H9V2H11V14H9V16H2V14H0V2H2Z M3 3V13H8V3Z"),
        ('P', "M0 0H9V2H11V8H9V10H3V16H0Z M3 3V7H8V3Z"),
        (
            'Q',
            "M2 0H9V2H11V11H9V13H13V16H8V14H2V12H0V2H2Z M3 3V11H5V9H8V3Z",
        ),
        (
            'R',
            "M0 0H9V2H11V7H9V9H8V11H10V13H11V16H8V14H6V12H5V9H3V16H0Z M3 3V6H8V3Z",
        ),
        ('S', "M2 0H11V3H3V6H9V8H11V14H9V16H0V13H8V9H2V7H0V2H2Z"),
        ('T', "M0 0H11V3H7V16H4V3H0Z"),
        ('U', "M0 0H3V13H8V0H11V16H2V14H0Z"),
        ('V', "M0 0H3V8H5V11H6V8H8V0H11V10H9V13H7V16H4V13H2V10H0Z"),
        ('W', "M0 0H3V13H5V3H8V13H10V0H13V14H11V16H8V14H5V16H2V14H0Z"),
        (
            'X',
            "M0 0H3V4H5V6H6V4H8V0H11V5H9V7H7V9H9V11H11V16H8V12H6V10H5V12H3V16H0V11H2V9H4V7H2V5H0Z",
        ),
        ('Y', "M0 0H3V5H5V7H6V5H8V0H11V6H9V9H7V16H4V9H2V6H0Z"),
        ('Z', "M0 0H11V6H9V8H7V10H5V13H11V16H0V10H2V8H4V6H6V3H0Z"),
        (
            '0',
            "M2 0H9V2H11V14H9V16H2V14H0V2H2Z M3 3V13H8V3Z M4 6H7V10H4Z",
        ),
        ('1', "M0 2H3V0H6V13H9V16H0V13H3V5H0Z"),
        ('2', "M0 0H9V2H11V7H9V9H3V13H11V16H0V8H2V6H8V3H0Z"),
        ('3', "M0 0H9V2H11V7H9V9H11V14H9V16H0V13H8V9H3V6H8V3H0Z"),
        ('4', "M0 0H3V8H6V0H9V8H11V11H9V16H6V11H0Z"),
        ('5', "M0 0H11V3H3V6H9V8H11V14H9V16H2V14H0V11H3V13H8V9H0Z"),
        ('6', "M2 0H10V3H3V6H9V8H11V14H9V16H2V14H0V2H2Z M3 9V13H8V9Z"),
        ('7', "M0 0H11V6H9V9H7V12H5V16H2V11H4V8H6V5H8V3H0Z"),
        (
            '8',
            "M2 0H9V2H11V7H9V9H11V14H9V16H2V14H0V9H2V7H0V2H2Z M3 3V6H8V3Z M3 9V13H8V9Z",
        ),
        ('9', "M2 0H9V2H11V14H9V16H1V13H8V10H2V8H0V2H2Z M3 3V7H8V3Z"),
    ]
    .map(|(c, path)| (c, Area::new(&Path::from_svg(path), FillRule::NonZero)))
});

pub(super) fn view(letters: String, ink: Color) -> El {
    if let Some(shape) = shape(&letters, ink) {
        canvas(shape).size(WIDTH / 2., HEIGHT / 2.).label(letters)
    } else {
        text(letters)
            .font(TextStyle::new(10.0, 620.0).tracking(-0.2))
            .color(ink)
    }
}

fn glyph(c: char) -> Option<(&'static Area, f32)> {
    let (_, area) = GLYPHS.iter().find(|(letter, _)| *letter == c)?;
    Some((area, area.bounds()?[2]))
}

fn shape(letters: &str, ink: Color) -> Option<Shape> {
    let mut chars = letters.chars();
    let (first, width) = glyph(chars.next()?)?;
    let second = match chars.next() {
        Some(c) => Some(glyph(c)?),
        None => None,
    };

    // Centre the ink on whole pixels at 2×. Two wide letters tighten the gap.
    let span = width + second.map_or(0., |(_, w)| GAP + w);
    let inset = ((WIDTH - span) / 2.).floor().max(0.);
    let at = |area: &Area, x| area.transformed([1., 0., 0., 1., x, 0.]);
    let mut shape = Shape::new()
        .view_box(WIDTH, HEIGHT)
        .fill_area(&at(first, inset), ink);
    if let Some((area, w)) = second {
        shape = shape.fill_area(&at(area, WIDTH - inset - w), ink);
    }
    Some(shape)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_capital_and_digit_has_a_full_height_outline_that_fits_in_a_pair() {
        for c in ('A'..='Z').chain('0'..='9') {
            let mark = shape(&c.to_string(), Color::WHITE).unwrap();
            assert!(!mark.is_empty(), "{c}");
            let (area, width) = glyph(c).unwrap();
            assert_eq!(area.bounds(), Some([0., 0., width, HEIGHT]), "{c}");
            assert!(width * 2. < WIDTH, "{c} would touch its neighbour");
        }
    }

    #[test]
    fn both_counters_stay_open_in_b_and_eight() {
        for c in ['B', '8'] {
            let (area, _) = glyph(c).unwrap();
            assert!(!area.contains([5.5, 4.5]));
            assert!(area.contains([5.5, 7.5]));
            assert!(!area.contains([5.5, 11.5]));
        }
    }

    #[test]
    fn unsupported_initials_fall_back_as_a_pair() {
        for letters in ["ÉM", "RÉ", "東京", "Å", "·"] {
            assert!(shape(letters, Color::WHITE).is_none(), "{letters}");
        }
    }
}
