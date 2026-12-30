//! Inline diff controls and the collapsed summary share one transcript row.
use super::toggle;
use crate::{
    Workspace, code_view, copy_feedback,
    live::{live, live_mut},
    panels, quiet_button, ui,
};
use caelum_protocol::LineChanges;
use rune::{El, col, icon, row};
use rune_kit::{ButtonVariant, Kit};
use std::rc::Rc;

type Key = (usize, String);

pub(super) fn preview(content: El, s: &Workspace, k: &Kit, owner: Key, patch: &str) -> El {
    let Some(document) = live(s).patches.get(&owner) else {
        return content;
    };
    let (index, row_id) = &owner;
    let full_key = (*index, format!("{row_id}:patch-full"));
    let full = live(s).expanded.contains(&full_key);
    let (height, expandable) = code_view::inline_height(&document.diff, full);
    let anchor = format!("expand-patch-{index}-{row_id}");
    let content = content.child(
        col()
            .w_full()
            .h(height + 2.0)
            .min_h(0.0)
            .padding(1.0)
            .key(format!("patch-preview-{index}-{row_id}"))
            .radius(k.radius.md)
            .clip_rounded(k.radius.md)
            .border(1.0, k.c.border_weak)
            .child(view(s, k, owner, patch)),
    );
    if !expandable {
        return content;
    }
    let button = ui::Button::new(if full {
        "Compact preview"
    } else {
        "Expand preview"
    })
    .variant(ButtonVariant::GhostMuted)
    .on_press_tx({
        let anchor = anchor.clone();
        move |s: &mut Workspace, tx| {
            tx.keep_on_screen(&anchor);
            toggle(&mut live_mut(s).expanded, full_key.clone());
        }
    })
    .build(k)
    .key(anchor);
    content.child(row().w_full().center_y().justify_end().child(button))
}

fn view(s: &Workspace, k: &Kit, owner: Key, patch: &str) -> El {
    let key = code_view::source_key(&owner.0.to_string(), &owner.1);
    let owner = Rc::new(owner);
    let read = owner.clone();
    let edit = owner.clone();
    let headers = owner.clone();
    let kit = k.clone();
    // Every file header copies the same complete patch.
    let copy = Rc::<str>::from(patch);
    code_view::patch(
        k,
        move |s| &live(s).patches[&*read].diff,
        move |s| {
            &mut s
                .live
                .as_mut()
                .unwrap()
                .patches
                .get_mut(&*edit)
                .unwrap()
                .diff
        },
    )
    .key(format!("tool-{key}"))
    .header_actions(move |s, file| actions(s, &kit, &headers, file, copy.clone()))
    .build(s, k)
    .focusable(true)
    .on_key(move |s: &mut Workspace, ev, tx| {
        code_view::key(
            &mut live_mut(s).patches.get_mut(&*owner).unwrap().diff,
            ev,
            tx,
        )
    })
}

fn actions(s: &Workspace, k: &Kit, owner: &Key, file: usize, patch: Rc<str>) -> El {
    let index = owner.0;
    let path = live(s).patches[owner].diff.files()[file].path().to_owned();
    let copy_key = format!("copy-patch-{index}-{}-{file}", owner.1);
    let feedback_key = copy_key.clone();
    row()
        .gap(2.0)
        .child(
            quiet_button(&ui::EXTERNAL, "Open file")
                .on_press(move |s: &mut Workspace, tx: &mut rune::Tx| {
                    panels::open_link(s, index, &path, tx)
                })
                .build(k)
                .key(format!("open-patch-file-{index}-{}-{file}", owner.1)),
        )
        .child(
            copy_feedback::button(s, &copy_key, "Copy patch")
                .on_press(move |s: &mut Workspace, tx: &mut rune::Tx| {
                    copy_feedback::text(s, tx, &feedback_key, patch.as_ref());
                })
                .build(k)
                .key(copy_key),
        )
}

pub(super) fn collapsed(
    s: &Workspace,
    k: &Kit,
    owner: &Key,
    paths: &[String],
    changes: LineChanges,
) -> El {
    let paths = live(s).patches.get(owner).map_or_else(
        || paths.join(", "),
        |document| {
            document
                .diff
                .files()
                .iter()
                .map(|file| file.path())
                .collect::<Vec<_>>()
                .join(", ")
        },
    );
    let label = format!("{paths} · +{} −{}", changes.additions, changes.deletions);
    row()
        .gap(8.0)
        .pl(27.0)
        .center_y()
        .child(icon(&ui::FILE, 13.0).color(k.c.icon_muted))
        .child(ui::caption(label, k).truncate().grow(1.0))
}
