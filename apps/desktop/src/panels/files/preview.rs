use caelum_core::application::{Attachment, Task};
use caelum_protocol::ProjectFileContent;
use rune::{El, Key, ScrollSpec, Tx, col, row};
use rune_kit::{
    ButtonVariant, Kit,
    diff::{self, DiffView},
    glyphs,
};

use crate::code_view::{self, FileView};
use crate::context::EditMenu;
use crate::live::{live, live_mut};
use crate::ui::Button;
use crate::{Workspace, quiet_button, ui};

use super::super::links::open_file_link;
use super::super::{Find, Selection, label};

pub(super) fn file(
    s: &Workspace,
    k: &Kit,
    project: &str,
    path: &str,
    file: &ProjectFileContent,
) -> El {
    let owner = (project.to_owned(), path.to_owned());
    let view = live(s)
        .panels
        .documents
        .get(&owner)
        .map(|document| document.view())
        .unwrap_or_default();
    let mut mode = None;
    if code_view::markdown_path(path) {
        let rendered = view == FileView::Rendered;
        let rendered_owner = owner.clone();
        let source_owner = owner.clone();
        mode = Some(
            row().w_full().child(
                ui::segmented_track()
                    .label("File view")
                    .child(
                        ui::segment("Rendered", rendered, k)
                            .key("file-view-rendered")
                            .label("Rendered Markdown")
                            .on_press(move |s: &mut Workspace| {
                                live_mut(s)
                                    .panels
                                    .set_file_view(&rendered_owner, FileView::Rendered);
                            }),
                    )
                    .child(
                        ui::segment("Source", !rendered, k)
                            .key("file-view-source")
                            .label("Markdown source")
                            .on_press(move |s: &mut Workspace| {
                                live_mut(s)
                                    .panels
                                    .set_file_view(&source_owner, FileView::Source);
                            }),
                    ),
            ),
        );
    }
    if !live(s).panels.documents.contains_key(&owner) {
        return col().w_full().child(label("Preparing file…", k)).grow(1.0);
    }
    let mut browser = col().w_full().gap(4.0);
    if file.truncated {
        browser = browser.child(ui::caption("Partial file · preview size limit reached", k));
    }
    if let Some(mode) = mode {
        browser = browser.child(mode);
    }
    if view == FileView::Rendered {
        browser = browser.child(actions(s, k, project, path));
    }
    if matches!(live(s).panels.finding, Find::Open { .. }) {
        browser = browser.child(
            row()
                .w_full()
                .center_y()
                .gap(4.0)
                .child(
                    ui::field(&live(s).panels.find, "Find in file", "Find in file…", k)
                        .label("Find in file")
                        .placeholder("Find in file…", k.c.text_muted)
                        .color(k.c.text_base)
                        .single_line()
                        .grow(1.0)
                        .min_w(0.0)
                        .edit_menu_changed(
                            "local-file-search",
                            |s| Some(&mut live_mut(s).panels.find),
                            |s, tx| {
                                if let super::super::Find::Open { cursor } =
                                    &mut live_mut(s).panels.finding
                                {
                                    *cursor = None;
                                }
                                super::find_next(s, false, tx);
                            },
                        )
                        .on_submit(|s: &mut Workspace, tx| super::find_next(s, false, tx)),
                )
                .child(
                    quiet_button(&glyphs::CHEVRON_UP, "Previous match")
                        .on_press_tx(|s: &mut Workspace, tx| super::find_next(s, true, tx))
                        .build(k),
                )
                .child(
                    quiet_button(&glyphs::CHEVRON_DOWN, "Next match")
                        .on_press_tx(|s: &mut Workspace, tx| super::find_next(s, false, tx))
                        .build(k),
                ),
        );
    }
    let key = code_view::source_key(project, path);
    let viewer = match view {
        FileView::Rendered if code_view::markdown_path(path) => {
            rendered(s, k, project, path, file, &key)
        }
        _ => source(s, k, project, path, file, &key),
    };
    if view == FileView::Source {
        live(s).panels.documents[&owner].position.capture(&key);
    } else {
        live(s).panels.documents[&owner]
            .rendered_position
            .capture(&format!("{key}/rendered"));
    }
    browser.child(viewer).grow(1.0).min_h(0.0)
}

fn actions(s: &Workspace, k: &Kit, project: &str, path: &str) -> El {
    let has_selection = live(s)
        .panels
        .selection
        .as_ref()
        .is_some_and(|selection| selection.project == project && selection.path == path);
    let project_attach = project.to_owned();
    let path_attach = path.to_owned();
    let refresh = Task::File {
        project: project.to_owned(),
        path: path.to_owned(),
    };
    row()
        .w_full()
        .gap(4.0)
        .center_y()
        .child(
            Button::new(if has_selection {
                "Add selection"
            } else {
                "Add to prompt"
            })
            .variant(ButtonVariant::GhostMuted)
            .icon(&crate::PLUS)
            .disabled(live(s).app.selected.is_none_or(|i| {
                live(s).app.sessions[i].scope.project != project
                    || live(s).app.sessions[i].archived()
                    || live(s).app.sessions[i].forgotten()
            }))
            .on_press(move |s: &mut Workspace| {
                let live = live_mut(s);
                let Some(index) = live
                    .app
                    .selected
                    .filter(|i| live.app.sessions[*i].scope.project == project_attach)
                else {
                    return;
                };
                let Some(file) = live
                    .app
                    .services
                    .checkouts
                    .get(&project_attach)
                    .and_then(|c| c.files.get(&path_attach))
                else {
                    return;
                };
                let selected = live.panels.selection.as_ref().filter(|selection| {
                    selection.project == project_attach && selection.path == path_attach
                });
                let range = selected.and_then(|selection| selection.lines);
                let attachment = Attachment::new(
                    file.path.clone(),
                    selected
                        .map(|selection| selection.text.clone())
                        .unwrap_or_else(|| file.content.clone()),
                    range,
                    file.truncated,
                );
                live.app.attach(index, attachment);
            })
            .build(k)
            .self_center()
            .h(28.0)
            .px(6.0)
            .key("attach-preview"),
        )
        .child(rune::el().grow(1.0))
        .child(
            quiet_button(&ui::REFRESH, "Refresh preview")
                .disabled(live(s).app.services.busy(&refresh))
                .on_press(move |s: &mut Workspace| live_mut(s).app.task(refresh.clone()))
                .build(k)
                .key("refresh-file-preview"),
        )
        .child(
            quiet_button(&glyphs::SEARCH, "Find in file · ⌘F")
                .on_press(|s: &mut Workspace| live_mut(s).panels.open_find())
                .build(k)
                .key("find-in-file"),
        )
}

fn source(
    s: &Workspace,
    k: &Kit,
    project: &str,
    path: &str,
    file: &ProjectFileContent,
    key: &str,
) -> El {
    let get = (project.to_owned(), path.to_owned());
    let edit = get.clone();
    let keyboard = get.clone();
    let selected = get.clone();
    let owner = get.clone();
    let header = get.clone();
    let kit = k.clone();
    let key_owned = key.to_owned();
    let viewer = DiffView::new(
        move |s: &Workspace| &live(s).panels.documents[&get].diff,
        move |s: &mut Workspace| &mut live_mut(s).panels.documents.get_mut(&edit).unwrap().diff,
    )
    .key(key_owned)
    .file_header(move |s, _, _| {
        actions(s, &kit, &header.0, &header.1)
            .h_full()
            .fill(kit.c.bg_base)
    })
    .on_select(move |s: &mut Workspace, range, _| {
        let l = live_mut(s);
        l.panels.selection = range.map(|r| {
            let first = r.start.line.min(r.end.line) as usize;
            let last = r.start.line.max(r.end.line) as usize;
            let source = &l.app.services.checkouts[&selected.0].files[&selected.1].content;
            Selection {
                project: selected.0.clone(),
                path: selected.1.clone(),
                text: source
                    .split_inclusive('\n')
                    .skip(first.saturating_sub(1))
                    .take(last - first + 1)
                    .collect(),
                lines: Some((first, last)),
            }
        });
    })
    .build(s, k)
    .focusable(true)
    .on_key(move |s: &mut Workspace, ev, tx| {
        let p = &mut live_mut(s).panels;
        let handled = code_view::key(&mut p.documents.get_mut(&keyboard).unwrap().diff, ev, tx);
        if handled && ev.key == Key::Escape {
            p.selection = None;
        }
        handled
    })
    .on_selection_change(move |s: &mut Workspace, change, _| {
        if let Some(selection) = change.selection() {
            live_mut(s).panels.selection = Some(Selection {
                project: owner.0.clone(),
                path: owner.1.clone(),
                text: selection.text().into(),
                lines: None,
            });
        } else {
            live_mut(s).panels.selection = None;
        }
    });
    let selection = live(s)
        .panels
        .selection
        .as_ref()
        .filter(|s| s.project == project && s.path == path);
    crate::context::file(
        viewer,
        project.to_owned(),
        path.to_owned(),
        selection
            .map(|s| s.text.clone())
            .unwrap_or_else(|| file.content.clone()),
        selection.and_then(|s| s.lines),
        key.to_owned(),
    )
}

fn rendered(
    s: &Workspace,
    k: &Kit,
    project: &str,
    path: &str,
    file: &ProjectFileContent,
    key: &str,
) -> El {
    let link_project = project.to_owned();
    let link_path = path.to_owned();
    let selection_project = project.to_owned();
    let selection_path = path.to_owned();
    let escape_project = project.to_owned();
    let escape_path = path.to_owned();
    let rendered = crate::diagrams::markdown(
        s,
        k,
        (project.to_owned(), path.to_owned()),
        file.content.clone(),
    )
    .selectable(true)
    .on_link_tx(move |s: &mut Workspace, url, tx| {
        open_file_link(s, &link_project, &link_path, url, tx)
    })
    .render(&crate::theme::markdown(k))
    .key(format!("{key}/rendered/markdown"))
    .role("document")
    .label(format!("Rendered {path}"))
    .focusable(true)
    .on_key(move |s: &mut Workspace, ev, _| {
        if ev.key == Key::Escape {
            let panels = &mut live_mut(s).panels;
            let selected = panels.selection.as_ref().is_some_and(|selection| {
                selection.project == escape_project && selection.path == escape_path
            });
            if selected {
                panels.selection = None;
                return true;
            }
        }
        false
    })
    .on_selection_change(move |s: &mut Workspace, change, _| {
        let live = live_mut(s);
        if let Some(selection) = change.selection() {
            live.panels.selection = Some(Selection {
                project: selection_project.clone(),
                path: selection_path.clone(),
                text: selection.text().into(),
                lines: None,
            });
        } else {
            live.panels.selection = None;
        }
    });
    col()
        .key(format!("{key}/rendered"))
        .dir(rune::Direction::Ltr)
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(
            col()
                .key("scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .child(col().key("rows").w_full().padding(16.0).child(rendered)),
        )
}

impl super::super::Panels {
    pub(in crate::panels) fn set_file_view(&mut self, owner: &(String, String), view: FileView) {
        let Some(document) = self.documents.get_mut(owner) else {
            return;
        };
        if document.view() == view {
            return;
        }
        let close_find = view == FileView::Rendered;
        match view {
            FileView::Source => {
                document.set_view(FileView::Source);
                self.selection = self.source_selections.remove(owner);
                if let Some(offset) = document.position.get() {
                    self.pending_scroll = Some(super::super::ScrollRestore {
                        target: super::super::ScrollTarget::Document(owner.clone()),
                        offset,
                    });
                }
            }
            FileView::Rendered => {
                document.set_view(FileView::Rendered);
                if let Some(offset) = document.rendered_position.get() {
                    self.pending_scroll = Some(super::super::ScrollRestore {
                        target: super::super::ScrollTarget::Rendered(owner.clone()),
                        offset,
                    });
                }
                let selected_here = self.selection.as_ref().is_some_and(|selection| {
                    selection.project == owner.0 && selection.path == owner.1
                });
                if selected_here && let Some(selection) = self.selection.take() {
                    self.source_selections.insert(owner.clone(), selection);
                }
            }
        }
        if close_find {
            self.close_find();
        }
    }

    pub(in crate::panels) fn reveal_source_line(
        &mut self,
        owner: &(String, String),
        line: usize,
        tx: &mut Tx,
    ) -> bool {
        let Some(document) = self.documents.get_mut(owner) else {
            return false;
        };
        if document.view() == FileView::Rendered {
            document.set_view(FileView::Source);
            self.selection = self.source_selections.remove(owner);
        }
        document.diff.scroll_to_line(
            0,
            diff::LineRef::new(diff::Side::New, line.max(1) as u32),
            tx,
        );
        true
    }
}
