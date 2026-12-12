use super::*;
use rune::text::{TextLayout, TextSystem, resolved_family_of};

#[test]
fn bundled_fonts_resolve_for_prose_and_code() {
    let app = spec();
    let mut fonts = TextSystem::new(app.fonts, app.families);
    let k = crate::theme::kit(true);
    for (font, name) in [
        (k.ty.body, "Inter"),
        (k.ty.ui_medium, "Inter"),
        (k.ty.mono, "OpenMono Nerd"),
    ] {
        let line = fonts.layout_rich("let owner = session.key();", &[], font, 1., None);
        assert_eq!(
            resolved_family_of(&TextLayout::Single(line)).as_deref(),
            Some(name)
        );
    }
}

#[test]
fn terminal_symbols_and_bold_text_keep_the_same_cell_width() {
    let app = spec();
    let mut fonts = TextSystem::new(app.fonts, app.families);
    let mono = crate::theme::kit(true).ty.mono;
    let cells = fonts.layout_rich("0000", &[], mono, 1., None).full_width();
    for weight in [400., 600.] {
        let style = rune::TextStyle { weight, ..mono };
        for sample in ["iW=>", "→…│✓"] {
            let line = fonts.layout_rich(sample, &[], style, 1., None);
            assert!(
                (line.full_width() - cells).abs() < 0.01,
                "{sample} {weight}"
            );
        }
    }
}

#[cfg(target_os = "macos")]
#[test]
fn missing_bundled_fonts_keep_native_faces_wrapping_and_monospace_fallbacks() {
    use rune::{Span, TextStyle};
    // Skip the bundled names even when the fonts are also installed system-wide.
    let (sans, mono) = spec().families;
    let sans = sans.strip_prefix("Inter, ").unwrap();
    let mono = mono.strip_prefix("'OpenMono Nerd', ").unwrap();
    let _fonts = rune::text::with_families(sans, mono);
    let mut previous = TextSystem::new(&[], ("system-ui", "ui-monospace"));
    let mut current = TextSystem::new(&[], (sans, mono));
    let source = "Keep café drafts **independent**; 日本語 and emoji 🎉. Copy ⌘K. let owner = session.key();";
    let code = source.find("let owner").unwrap();
    let spans = [Span::new(code, source.len()).mono()];
    for scale in [1.0, 2.0, 3.0] {
        for size in [11.0, 14.0, 15.0, 22.0] {
            for weight in [400.0, 550.0, 600.0] {
                for italic in [false, true] {
                    let mut style = TextStyle::new(size, weight).lh(size * 1.7);
                    if italic {
                        style = style.italic();
                    }
                    let old =
                        previous.layout_rich(source, &spans, style, scale, Some(320.0 * scale));
                    let new =
                        current.layout_rich(source, &spans, style, scale, Some(320.0 * scale));
                    let context = format!("{scale}x {size}pt {weight} italic={italic}");
                    assert_eq!(old.len(), new.len(), "{context}");
                    assert!(
                        (old.full_width() - new.full_width()).abs() < 0.01,
                        "{context}: width {} -> {}",
                        old.full_width(),
                        new.full_width()
                    );
                    assert!(
                        (old.height() - new.height()).abs() < 0.01,
                        "{context}: height"
                    );
                    for (a, b) in old.lines().zip(new.lines()) {
                        assert_eq!(a.text_range(), b.text_range(), "{context}");
                        assert!(
                            (a.metrics().advance - b.metrics().advance).abs() < 0.01,
                            "{context}: line advance"
                        );
                        let a: Vec<_> = a.runs().collect();
                        let b: Vec<_> = b.runs().collect();
                        assert_eq!(a.len(), b.len(), "{context}");
                        for (a, b) in a.iter().zip(&b) {
                            assert_eq!(a.text_range(), b.text_range(), "{context}");
                            assert_eq!(a.font().index, b.font().index, "{context}");
                            assert!(
                                a.font().data.as_ref() == b.font().data.as_ref(),
                                "{context}: font face"
                            );

                            if !italic || a.text_range().start >= code {
                                assert_eq!(
                                    a.normalized_coords(),
                                    b.normalized_coords(),
                                    "{context}: font instance"
                                );
                            }
                        }
                    }
                }
            }
        }
    }
}
