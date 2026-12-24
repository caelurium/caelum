use crate::{
    Workspace,
    live::{Live, live, live_mut},
    panels::Screen,
    quiet_button, ui,
};
use caelum_core::remote::Changes;
use rune::{El, TextEdit, col, icon, row, text};
use rune_kit::{
    Kit,
    diff::{self, DiffState},
};

#[derive(Default)]
pub(super) struct Panel {
    key: Option<(String, String, String)>,
    owner: Option<String>,
    diff: DiffState,
    selected: Option<String>,
    message: TextEdit,
}

fn show_inspector(l: &mut Live) -> Option<String> {
    l.panels.clear_routes();
    l.panels.inspector = Screen::Changes;
    l.app.remote.saved.selected.clone()
}

/// Select the Changes tab without discarding a review that is already loaded.
pub(crate) fn select(s: &mut Workspace) {
    let l = live_mut(s);
    let id = show_inspector(l);
    if let Some(id) = id.filter(|id| !l.app.remote.changes.contains_key(id)) {
        l.app.review_remote(&id);
    }
    s.inspector.set_open(true);
}

pub(crate) fn open(s: &mut Workspace) {
    let l = live_mut(s);
    if let Some(id) = show_inspector(l) {
        l.app.review_remote(&id);
    }
    s.inspector.set_open(true);
}

pub(super) fn sync(l: &mut Live) -> bool {
    let id = &l.app.remote.saved.selected;
    let p = &mut l.remote.review;
    if p.owner.as_ref() != id.as_ref() {
        *p = Panel {
            owner: id.clone(),
            ..Default::default()
        };
        return true;
    }
    let Some(id) = id else { return false };
    if let Some(Changes::Ready(review)) = l.app.remote.changes.get(id) {
        let rev = &review.revision;
        if !p.key.as_ref().is_some_and(|(owner, head, tree)| {
            owner == id && head == &rev.head && tree == &rev.tree
        }) {
            let mode = p.diff.mode();
            p.diff = DiffState::new(diff::parse(&review.patch));
            p.diff.set_mode(mode);
            p.selected = None;
            p.key = Some((id.clone(), rev.head.clone(), rev.tree.clone()));
            return true;
        }
    }
    false
}

pub(crate) fn inspector(s: &Workspace, k: &Kit) -> El {
    let l = live(s);
    let mut body = col().w_full().min_w(0.0).h_full().min_h(0.0).gap(8.0);
    let Some((id, c)) = l
        .app
        .remote
        .saved
        .selected
        .as_ref()
        .and_then(|id| l.app.remote.saved.checkouts.get_key_value(id))
    else {
        return body;
    };
    body = body
        .child(
            row()
                .w_full()
                .min_w(0.0)
                .center_y()
                .gap(6.0)
                .child(icon(&ui::BRANCH, 14.0).color(k.c.icon_muted))
                .child(
                    text(c.title())
                        .font(k.ty.ui_medium)
                        .color(k.c.text_base)
                        .grow(1.0)
                        .min_w(0.0)
                        .shrink()
                        .truncate(),
                )
                .child(
                    quiet_button(&ui::REFRESH, "Refresh remote changes")
                        .on_press(open)
                        .build(k)
                        .key("refresh-remote-changes"),
                ),
        )
        .child(ui::metadata(super::status::branch(c).unwrap_or(&c.source.repository), k).truncate())
        .child(ui::divider(k));
    let review = match l.app.remote.changes.get(id) {
        Some(Changes::Ready(r)) => r,
        Some(Changes::Failed(e)) => {
            return body.child(ui::caption(e, k).wrap().color(k.c.danger.fg));
        }
        Some(Changes::Loading { .. }) => {
            return body.child(ui::caption("Reading the checkout on Boat…", k));
        }
        None => return body.child(ui::caption("Refresh to inspect this checkout.", k)),
    };
    let idle = l.app.can_publish_remote(id);
    let a = id.clone();
    let b = id.clone();
    let files: Vec<_> = review
        .status
        .lines()
        .filter(|p| !p.starts_with("## "))
        .collect();
    if !files.is_empty() {
        let mut list = col().w_full().gap(2.);
        for file in &files {
            let path = file.get(3..).unwrap_or(file);
            let path = path.rsplit_once(" -> ").map_or(path, |(_, new)| new);
            let panel = &l.remote.review;
            let item = crate::panels::change_row(
                k,
                "remote-",
                path,
                file.get(..1).unwrap_or_default(),
                file.get(1..2).unwrap_or_default(),
                panel.selected.as_deref() == Some(path),
            );
            let path = path.to_owned();
            let checkout = id.clone();
            list = list.child(item.on_press(move |s: &mut Workspace, tx: &mut rune::Tx| {
                let panel = &mut live_mut(s).remote.review;
                if panel.owner.as_ref() == Some(&checkout)
                    && let Some(i) = panel.diff.files().iter().position(|f| f.path() == path)
                {
                    panel.selected = Some(path.clone());
                    panel.diff.scroll_to_file(i, tx);
                }
            }));
        }
        let height = (files.len() as f32 * 30.).min(120.);
        body = body.child(crate::panels::scroll(list).min_h(height).max_h(height));
    }
    body = body
        .child(
            ui::field(
                &l.remote.review.message,
                "Commit message",
                "Commit message",
                k,
            )
            .key(format!("remote-commit-message-{id}"))
            .on_edit(|s: &mut Workspace| &mut live_mut(s).remote.review.message),
        )
        .child(
            row()
                .w_full()
                .flex_wrap()
                .gap(6.0)
                .child(
                    ui::Button::new("Commit reviewed")
                        .disabled(
                            !idle
                                || review.patch.is_empty()
                                || l.remote.review.message.text.trim().is_empty(),
                        )
                        .on_press(move |s: &mut Workspace| {
                            let l = live_mut(s);
                            l.app.commit_remote(&a, &l.remote.review.message.text);
                        })
                        .build(k)
                        .key("remote-commit")
                        .help("Commit exactly the changes reviewed on this machine"),
                )
                .children((!c.source.is_workspace()).then(|| {
                    ui::Button::new("Push branch")
                        .disabled(!idle)
                        .on_press(move |s: &mut Workspace| live_mut(s).app.push_remote(&b))
                        .build(k)
                        .key("remote-push")
                })),
        );
    if review.patch.is_empty() {
        body.child(ui::caption("No uncommitted changes", k))
    } else {
        body.child(crate::panels::diff_layout(
            l.remote.review.diff.mode(),
            k,
            |s, mode| {
                live_mut(s).remote.review.diff.set_mode(mode);
            },
        ))
        .child(
            crate::code_view::patch(
                k,
                |s: &Workspace| &live(s).remote.review.diff,
                |s: &mut Workspace| &mut live_mut(s).remote.review.diff,
            )
            .key("remote-changes-diff")
            .build(s, k),
        )
    }
}
