//! Borderless picker search with room for a trailing action.
use crate::{Workspace, context::EditMenu, quiet_button};
use rune::{El, TextEdit, Tx, icon, row, text_input};
use rune_kit::{Kit, glyphs};

pub(crate) fn matches_terms(lowercase_query: &str, fields: &[&str]) -> bool {
    if lowercase_query.is_empty() {
        return true;
    }
    let text = fields.join(" ").to_lowercase();
    lowercase_query
        .split_whitespace()
        .all(|word| text.contains(word))
}

pub(crate) fn input(editor: &TextEdit, label: &str, placeholder: &str, k: &Kit) -> El {
    text_input(editor, k.ty.ui)
        .single_line()
        .label(label)
        .placeholder(placeholder, k.c.text_muted)
        .color(k.c.text_base)
        .selection_color(k.selection())
        .grow(1.)
        .min_w(0.)
        .h(30.)
        .py(5.)
}

pub(crate) fn search(input: El, k: &Kit) -> El {
    row()
        .w_full()
        .h(32.)
        .pl(8.)
        .gap(8.)
        .center_y()
        .child(
            icon(&glyphs::SEARCH, 14.)
                .color(k.c.icon_muted)
                .a11y_hidden(),
        )
        .child(input)
}

/// Editing, pasting and clearing all reset the result cursor and scroll position.
pub(crate) fn filter(
    input: El,
    field: &'static str,
    query: &TextEdit,
    editor: fn(&mut Workspace) -> Option<&mut TextEdit>,
    reset: fn(&mut Workspace, &mut Tx),
    k: &Kit,
) -> El {
    let input = input.edit_menu_changed(field, editor, reset);
    search(input, k).children((!query.text.is_empty()).then(|| {
        quiet_button(&glyphs::CLOSE, "Clear search")
            .on_press_tx(move |s, tx| {
                if let Some(query) = editor(s) {
                    query.clear();
                    reset(s, tx);
                    tx.focus(field, true);
                }
            })
            .build(k)
            .key(format!("{field}-clear"))
    }))
}

/// A framed search field for persistent navigation rails.
pub(crate) fn sidebar(
    input: El,
    field: &'static str,
    query: &TextEdit,
    editor: fn(&mut Workspace) -> Option<&mut TextEdit>,
    reset: fn(&mut Workspace, &mut Tx),
    k: &Kit,
) -> El {
    filter(input, field, query, editor, reset, k)
        .pr(if query.text.is_empty() { 9. } else { 3. })
        .radius(6.)
        .fill(if query.focused {
            k.c.bg_base
        } else {
            super::tonal_fill(k)
        })
        .border(
            1.,
            if query.focused {
                k.c.border_focus
            } else {
                rune::Color::TRANSPARENT
            },
        )
}
