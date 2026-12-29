//! Inline patch preview and the collapsed file/count summary.
use super::{invocation::Invocation, toggle};
use crate::{
    Workspace, code_view, copy_feedback,
    live::{live, live_mut},
    panels, quiet_button, ui,
};
use rune::{El, col, icon, row};
use rune_kit::{ButtonVariant, Kit, diff::DiffState};
use std::{fmt::Write, rc::Rc};

pub(super) fn append(
    content: El,
    s: &Workspace,
    k: &Kit,
    invocation: Rc<Invocation>,
    diff: Option<&DiffState>,
    preview: bool,
) -> El {
    if !preview {
        return content.child(collapsed(k, &invocation, diff));
    }
    let Some(diff) = diff else {
        return content;
    };
    let (index, row_id) = &invocation.owner;
    let full_key = (*index, format!("{row_id}:patch-full"));
    let full = live(s).expanded.contains(&full_key);
    let (height, expandable) = code_view::inline_height(diff, full);
    let key = code_view::source_key(&index.to_string(), row_id);
    let mut content = content.child(
        col()
            .w_full()
            .h(height + 2.0)
            .min_h(0.0)
            .padding(1.0)
            .key(format!("patch-preview-{index}-{row_id}"))
            .radius(k.radius.md)
            .clip_rounded(k.radius.md)
            .border(1.0, k.c.border_weak)
            .child(view(s, k, invocation.clone(), key)),
    );
    if expandable {
        let anchor = format!("expand-patch-{index}-{row_id}");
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
                toggle(&mut live_mut(s).expanded, &full_key);
            }
        })
        .build(k)
        .key(anchor);
        content = content.child(row().w_full().center_y().justify_end().child(button));
    }
    content
}

fn view(s: &Workspace, k: &Kit, invocation: Rc<Invocation>, key: String) -> El {
    let read = invocation.clone();
    let edit = invocation.clone();
    let headers = invocation.clone();
    let kit = k.clone();
    code_view::patch(
        k,
        move |s| &live(s).patches[&read.owner].diff,
        move |s| {
            &mut s
                .live
                .as_mut()
                .unwrap()
                .patches
                .get_mut(&edit.owner)
                .unwrap()
                .diff
        },
    )
    .key(format!("tool-{key}"))
    .header_actions(move |s, file| actions(s, &kit, file, headers.clone()))
    .build(s, k)
    .focusable(true)
    .on_key(move |s: &mut Workspace, ev, tx| {
        code_view::key(
            &mut live_mut(s).patches.get_mut(&invocation.owner).unwrap().diff,
            ev,
            tx,
        )
    })
}

fn actions(s: &Workspace, k: &Kit, file: usize, invocation: Rc<Invocation>) -> El {
    let owner = &invocation.owner;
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
                    copy_feedback::text(s, tx, &feedback_key, &invocation.call.patch);
                })
                .build(k)
                .key(copy_key),
        )
}

fn collapsed(k: &Kit, invocation: &Invocation, diff: Option<&DiffState>) -> El {
    let mut label = String::new();
    let mut path = |i: usize, name: &str| {
        if i > 0 {
            label.push_str(", ");
        }
        label.push_str(name);
    };
    if let Some(diff) = diff {
        for (i, file) in diff.files().iter().enumerate() {
            path(i, file.path());
        }
    } else {
        for (i, name) in invocation.call.paths.iter().enumerate() {
            path(i, name);
        }
    }
    let (added, removed) = invocation.patch_counts();
    write!(label, " · +{added} −{removed}").unwrap();
    row()
        .gap(8.0)
        .pl(27.0)
        .center_y()
        .child(icon(&ui::FILE, 13.0).color(k.c.icon_muted))
        .child(ui::caption(label, k).truncate().grow(1.0))
}
