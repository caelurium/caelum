use crate::{
    Workspace,
    context::EditMenu,
    live::{Live, live, live_mut},
    panels::Screen,
    split, ui,
};
use caelum_core::application::{Event, Reply, SessionKey};
use rune::{El, Key, KeyEvent, TextEdit, Tx, col};
use rune_kit::Kit;

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Place {
    Heading,
    Row,
    Overview,
}

enum Save {
    Editing,
    Pending(u64),
    Saved,
}

pub(super) struct Form {
    index: usize,
    owner: SessionKey,
    place: Place,
    return_focus: String,
    save: Save,
    error: Option<String>,
}

pub(crate) fn heading(s: &mut Workspace, index: usize, tx: &mut Tx) -> bool {
    begin(s, index, Place::Heading, format!("live-draft-{index}"), tx)
}

pub(crate) fn from_row(s: &mut Workspace, index: usize, source: Place, tx: &mut Tx) -> bool {
    let l = live(s);
    let is_current =
        l.panels.screen == Screen::Conversation && split::composer_target(l) == Some(index);
    let place = if source == Place::Row && is_current {
        Place::Heading
    } else {
        source
    };
    let origin = if source == Place::Overview {
        format!("overview-session-{index}")
    } else {
        format!("session-actions-{index}")
    };
    begin(s, index, place, origin, tx)
}

fn begin(s: &mut Workspace, index: usize, place: Place, return_focus: String, tx: &mut Tx) -> bool {
    let l = live_mut(s);
    let session = &mut l.app.sessions[index];
    let Some(owner) = session.key() else {
        session.error = Some("Send a message first to create a provider session.".into());
        return false;
    };
    let mut title = TextEdit::new(&session.title);
    title.set_selection(0, title.text.len());
    title.focused = true;
    for editor in &mut l.drafts {
        editor.focused = false;
    }
    // Rune may finish the old input's focus transition after the form is gone.
    l.commands.rename_title = title;
    l.commands.rename = Some(Form {
        index,
        owner,
        place,
        return_focus,
        save: Save::Editing,
        error: None,
    });
    tx.focus_when_shown("rename-title", true);
    true
}

pub(crate) fn view(s: &Workspace, index: usize, place: Place, k: &Kit) -> Option<El> {
    let l = live(s);
    let f = l
        .commands
        .rename
        .as_ref()
        .filter(|f| f.index == index && f.place == place)?;
    if l.app.sessions[index].key().as_ref() != Some(&f.owner) {
        return None;
    }
    let editor = ui::field(
        &l.commands.rename_title,
        "Session title",
        "Session title",
        k,
    )
    .h(26.)
    .min_h(26.)
    .py(2.)
    .px(6.)
    .edit_menu_changed(
        "rename-title",
        |s| Some(&mut live_mut(s).commands.rename_title),
        |s, _| {
            if let Some(f) = &mut live_mut(s).commands.rename {
                f.error = None;
            }
        },
    )
    .read_only(matches!(f.save, Save::Pending(_)))
    .on_input_key(key)
    .on_submit(submit);
    let mut body = col().min_w(0.).gap(1.).child(editor);
    if let Some(error) = &f.error {
        body = body.child(
            ui::caption(error, k)
                .color(k.c.danger.fg)
                .role("alert")
                .truncate()
                .help(error),
        );
    }
    Some(match place {
        Place::Heading => body.w(232.).shrink(),
        Place::Overview => body.w_full().px(12.).py(3.),
        Place::Row => body
            .w_full()
            .h(crate::live::SESSION_ROW_HEIGHT - 4.)
            .justify_center()
            .px(10.),
    })
}

fn submit(s: &mut Workspace, _: &mut Tx) {
    let l = live_mut(s);
    let Some(f) = l.commands.rename.as_mut() else {
        return;
    };
    if matches!(f.save, Save::Editing) {
        if let Some(id) = l
            .app
            .request_rename(f.index, &f.owner, &l.commands.rename_title.text)
        {
            f.save = Save::Pending(id);
            f.error = None;
        } else {
            f.error.clone_from(&l.app.sessions[f.index].error);
        }
    }
}

pub(crate) fn apply(l: &mut Live, event: &Event) {
    let (Some(f), Event::Completed(id, result)) = (&mut l.commands.rename, event) else {
        return;
    };
    if matches!(f.save, Save::Pending(pending) if pending == *id) {
        if matches!(result, Ok(Reply::Done)) {
            f.save = Save::Saved;
        } else {
            f.error = Some(
                result
                    .as_ref()
                    .err()
                    .cloned()
                    .unwrap_or_else(|| "Unexpected provider response".into()),
            );
            f.save = Save::Editing;
        }
    }
}

pub(crate) fn sync(l: &mut Live, tx: &mut Tx) -> bool {
    let Some(f) = &l.commands.rename else {
        return false;
    };
    if l.app
        .sessions
        .get(f.index)
        .is_none_or(|s| s.forgotten() || s.key().as_ref() != Some(&f.owner))
    {
        l.commands.rename = None;
        return true;
    }
    if matches!(f.save, Save::Saved) {
        if l.focus_key.as_deref() == Some("rename-title") {
            tx.focus_when_shown(f.return_focus.clone(), false);
        }
        l.commands.rename = None;
        return true;
    }
    false
}

pub(crate) fn key(s: &mut Workspace, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if ev.key != Key::Escape || !tx.focus_within("rename-title") {
        return false;
    }
    if let Some(f) = live_mut(s).commands.rename.take() {
        tx.focus_when_shown(f.return_focus, true);
        return true;
    }
    false
}
