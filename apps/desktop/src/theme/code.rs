//! One ink palette for Markdown, source files, tool results and patches.
use rune::{Color, color::hex};
use rune_kit::{
    Kit,
    diff::DiffLook,
    legible, legible_on_all, over,
    syntax::{Syntax, SyntaxTheme},
};

pub(crate) const CODE_HEADER: f32 = 32.;

pub(crate) fn syntax(k: &Kit) -> SyntaxTheme {
    let surfaces = [k.c.layer_01, k.c.surface_base];
    let ink = |light, dark| {
        legible_on_all(
            hex(if k.dark { dark } else { light }).unwrap(),
            &surfaces,
            4.5,
        )
    };
    SyntaxTheme::from_kit(k)
        .with(Syntax::Keyword, ink("#7626b6", "#c08aff"))
        .with(Syntax::Type, ink("#006a78", "#43d5dc"))
        .with(Syntax::Function, ink("#075aba", "#55aaff"))
        .with(Syntax::String, ink("#087746", "#58d89a"))
        .with(Syntax::Number, ink("#a44905", "#ffa75c"))
        .with(Syntax::Property, ink("#aa2855", "#ff81a5"))
        .with(Syntax::Attribute, ink("#954112", "#ff9463"))
        .with(Syntax::Comment, ink("#636b78", "#8b93a1"))
        .with(Syntax::Variable, k.c.text_base)
}

pub(super) fn line_wash(k: &Kit, ink: Color) -> Color {
    k.alpha(ink, if k.dark { 0.095 } else { 0.065 })
}

pub(crate) fn diff_look(k: &Kit) -> DiffLook {
    // Precompose against the opaque canvas: horizontal scrolling must never
    // reveal the code underneath a pinned gutter, even in translucent windows.
    let base = k.c.surface_base;
    let tints = |ink| {
        let tint = |alpha| over(k.alpha(ink, alpha), base);
        let line = over(line_wash(k, ink), base);
        let gutter = tint(if k.dark { 0.13 } else { 0.09 });
        let word = tint(if k.dark { 0.25 } else { 0.18 });
        let number = legible(over(k.alpha(ink, 0.18), k.c.text_muted), gutter, 4.5);
        (line, gutter, word, number, tint(0.65))
    };
    let (line, gutter, word, number, bar) = tints(k.c.success.fg);
    let selection = super::selection(k);
    let look = DiffLook::from_kit(k)
        .selection(selection)
        .selected(over(selection, base), over(selection, k.c.layer_01))
        .bg(base)
        .header(k.c.layer_01)
        .gap(over(k.alpha(k.c.text_base, 0.035), base))
        .faint(legible(k.c.text_faint, base, 4.5))
        .added(line, gutter, word)
        .added_number(number)
        .added_bar(bar);
    let (line, gutter, word, number, bar) = tints(k.c.danger.fg);
    look.removed(line, gutter, word)
        .removed_number(number)
        .removed_bar(bar)
}
