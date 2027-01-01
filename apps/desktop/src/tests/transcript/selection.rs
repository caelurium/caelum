use super::*;
use crate::{
    live::{live, live_mut},
    theme,
};
use rune::{Color, runtime::PaintCommand};

const REPLY: &str = "response-md-0-opencode-action";
const BAR: &str = "selection-popover";

#[test]
fn selection_palette_respects_both_modes_and_explicit_accents() {
    for (dark, alpha) in [(true, 0.30), (false, 0.18)] {
        for (family, _) in theme::FAMILIES {
            for accent in theme::ACCENTS {
                let k = theme::appearance(dark, family, accent);
                let expected = match (family, accent) {
                    ("caelum" | "translucent" | "vercel", "theme") => Color::srgb(0x4d8ef7),
                    _ => k.c.text_accent,
                };
                assert_eq!(
                    theme::selection(&k),
                    expected.alpha(alpha),
                    "{family} {accent} dark={dark}"
                );
            }
        }
    }
}

fn select(rt: &mut Runtime<Workspace>, key: &str) -> String {
    rt.update(|_, tx| tx.select_all_text(key));
    advance(rt, 0.15);
    let text = rt
        .selected_text()
        .unwrap_or_else(|| panic!("no selection in {key}"));
    assert!(rt.find(BAR).is_some(), "{key}: {text}");
    text
}

fn highlights(rt: &mut Runtime<Workspace>) -> Vec<Color> {
    rt.frame_snapshot(0.)
        .snapshot
        .commands
        .iter()
        .filter_map(|paint| match paint {
            PaintCommand::Fill {
                role: "selection",
                color,
                ..
            } => Some(*color),
            _ => None,
        })
        .collect()
}

#[test]
fn drag_waits_for_release_and_copy_uses_the_keyboard_adjusted_range() {
    let mut rt = design_runtime("message-actions", (800., 620.));
    let clipboard = rune::clipboard::memory();
    rt.use_clipboard(&clipboard);
    let [x, y, _, _] = element(&rt, REPLY).rect;
    rt.pointer_down(x + 1., y + 10.);
    rt.pointer_move(x + 146., y + 10.);
    advance(&mut rt, 0.1);
    assert!(rt.selected_text().is_some());
    assert!(rt.find(BAR).is_none());
    rt.pointer_up(x + 146., y + 10.);
    advance(&mut rt, 0.1);
    let [left, top, w, h] = element(&rt, BAR).rect;
    assert!(top + h < y && (left + w / 2. - x - 73.).abs() < 5.);
    for (button, label) in [
        ("selection-copy", "Copy"),
        ("selection-quote", "Quote in prompt"),
        ("selection-search", "Search"),
    ] {
        let button = element(&rt, button);
        assert_eq!(button.visible[2..], [28., 28.]);
        assert_eq!(button.label.as_deref(), Some(label));
    }
    let range = rt.selected_text().unwrap();
    cmd_key(&mut rt, 'c');
    assert_eq!(clipboard.text().unwrap().as_str(), range);
    key(
        &mut rt,
        Key::Right,
        Mods {
            shift: true,
            ..Default::default()
        },
    );
    advance(&mut rt, 0.1);
    let extended = rt.selected_text().unwrap();
    assert!(extended.starts_with(&range) && extended.len() > range.len());
    click(&mut rt, "selection-copy");
    assert_eq!(clipboard.text().unwrap().as_str(), extended);
    assert!(rt.selected_text().is_none() && rt.find(BAR).is_none());
}

#[test]
fn markdown_and_composer_use_the_same_tint_but_only_transcript_offers_actions() {
    let mut rt = design_runtime("messages", (1280., 1000.));
    let text = select(&mut rt, "user-bubble-0-opencode-formatted");
    assert!(text.contains("session owner") && text.contains("let owner = session.key();"));
    let selection = highlights(&mut rt);
    assert!(selection.len() >= 4, "{selection:?}");
    assert!(
        selection
            .iter()
            .all(|&c| c == Color::srgb(0x4d8ef7).alpha(0.30))
    );
    click(&mut rt, "live-draft-0");
    cmd_key(&mut rt, 'a');
    advance(&mut rt, 0.1);
    assert!(rt.find(BAR).is_none());
    assert_eq!(highlights(&mut rt), [selection[0]]);
}

#[test]
fn quote_appends_each_line_as_one_edit_and_returns_focus_to_the_draft() {
    let mut rt = design_runtime("messages", (1280., 1000.));
    fill(&mut rt, "live-draft-0", "Existing draft");
    let text = select(&mut rt, "user-bubble-0-opencode-formatted");
    click(&mut rt, "selection-quote");
    let draft = &live(&rt.state).drafts[0].text;
    assert_eq!(
        draft,
        &format!("Existing draft\n\n> {}\n\n", text.replace('\n', "\n> "))
    );
    assert_eq!(&live(&rt.state).app.sessions[0].draft, draft);
    assert!(element(&rt, "live-draft-0").focused);
    assert!(rt.find(BAR).is_none());
    cmd_key(&mut rt, 'z');
    assert_eq!(live(&rt.state).drafts[0].text, "Existing draft");
}

#[test]
fn search_finds_a_multiline_reply_from_its_single_line_query() {
    let mut rt = design_runtime("message-actions", (800., 620.));
    rt.update(|s, _| {
        let entries = &mut live_mut(s).app.sessions[0].conversation.entries;
        entries.last_mut().unwrap().text = "Use `session.key()`.\n\nKeep the draft.".into();
    });
    advance(&mut rt, 0.3);
    let selected = select(&mut rt, REPLY);
    assert!(selected.contains('\n'));
    click(&mut rt, "selection-search");
    advance(&mut rt, 0.4);
    let field = element(&rt, "timeline-search");
    assert!(field.focused);
    assert_eq!(
        field.text.as_deref(),
        Some("Use session.key(). Keep the draft.")
    );
    assert!(rt.find("choose-timeline-opencode-action").is_some());
    assert!(rt.find("choose-timeline-opencode-reply").is_none());
    assert!(rt.find(BAR).is_none());
}

#[test]
fn dismissal_preserves_normal_scroll_keyboard_and_context_menu_handling() {
    let mut rt = design_runtime("message-actions", (800., 620.));
    let selected = select(&mut rt, REPLY);
    let [x, y, _, _] = element(&rt, REPLY).rect;
    rt.wheel(x + 20., y + 10., 40.);
    advance(&mut rt, 0.3);
    assert!(element(&rt, REPLY).rect[1] > y);
    assert!(rt.find(BAR).is_none());
    key(
        &mut rt,
        Key::Left,
        Mods {
            shift: true,
            ..Default::default()
        },
    );
    advance(&mut rt, 0.1);
    assert!(rt.find(BAR).is_some());
    key(&mut rt, Key::Escape, Mods::default());
    advance(&mut rt, 0.1);
    assert!(rt.find(BAR).is_none() && rt.selected_text().is_none());

    let clipboard = rune::clipboard::memory();
    rt.use_clipboard(&clipboard);
    select(&mut rt, REPLY);
    secondary(&mut rt, REPLY);
    assert!(rt.find(BAR).is_none());
    choose_context(&mut rt, "Copy selection");
    assert_eq!(clipboard.text().unwrap().as_str(), selected);
}

#[test]
fn clearing_and_navigating_retire_the_popover() {
    let mut rt = design_runtime("message-actions", (1280., 1000.));
    select(&mut rt, REPLY);
    rt.update(|_, tx| tx.clear_text_selection());
    advance(&mut rt, 0.1);
    assert!(rt.find(BAR).is_none());
    select(&mut rt, REPLY);
    rt.update(|s, _| crate::live::select_session(s, 1));
    advance(&mut rt, 0.3);
    assert!(rt.find(BAR).is_none());
    rt.update(|s, _| crate::live::select_session(s, 0));
    advance(&mut rt, 0.3);
    assert!(rt.find(BAR).is_none());
    select(&mut rt, REPLY);
    rt.update(|s, _| crate::panels::show(s, crate::panels::Screen::Settings));
    advance(&mut rt, 0.3);
    assert!(rt.find(BAR).is_none());
}

#[test]
fn quote_uses_the_selected_pane_even_when_a_drag_did_not_focus_it() {
    use crate::split::{self, ActivePane, SplitOrientation};
    use caelum_core::application::{Entry, EntryKind};

    let mut rt = design_runtime("messages", (1280., 1000.));
    rt.update(|s, _| {
        live_mut(s).app.sessions[1]
            .conversation
            .entries
            .push(Entry::new(
                "answer".into(),
                EntryKind::Assistant,
                "Keep `session.key()` in the other pane.".into(),
                true,
            ));
        split::open_session(s, 1, SplitOrientation::Vertical);
        split::focus_pane(s, ActivePane::Primary);
    });
    advance(&mut rt, 0.3);
    let original = live(&rt.state).drafts[0].text.clone();
    let selected = select(&mut rt, "response-md-1-answer");
    assert!(selected.contains("session.key()"));
    click(&mut rt, "selection-quote");
    advance(&mut rt, 0.3);
    assert_eq!(live(&rt.state).drafts[0].text, original);
    assert!(
        live(&rt.state).drafts[1]
            .text
            .contains(&format!("> {selected}"))
    );
    assert!(element(&rt, "live-draft-1").focused);
}

#[test]
fn remote_search_falls_back_to_session_search_and_normalizes_selected_lines() {
    let mut rt = design_runtime("", (1280., 1000.));
    rt.update(|s, _| {
        crate::remote::scene(s, "remote");
        let saved = &mut live_mut(s).app.remote.saved;
        saved
            .checkouts
            .get_mut("checkout-example")
            .unwrap()
            .thread
            .lines[1]
            .text = "Check   the route\n\nand server".into();
    });
    advance(&mut rt, 0.4);
    let key = rt
        .elements()
        .into_iter()
        .filter_map(|e| e.key)
        .find(|k| k.starts_with("response-md-copy-"))
        .unwrap();
    select(&mut rt, &key);
    click(&mut rt, "selection-search");
    advance(&mut rt, 0.3);
    let field = element(&rt, "session-search");
    assert_eq!(field.text.as_deref(), Some("Check the route and server"));
    assert!(field.focused);
    assert!(rt.find(BAR).is_none());
}
