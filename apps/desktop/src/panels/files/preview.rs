use caelum_core::application::{Attachment, Task};
use caelum_protocol::ProjectFileContent;
use rune::{El, Key, ScrollSpec, Tx, col, row};
use rune_kit::{
    ButtonVariant, Kit,
    diff::{self, DiffView},
    glyphs,
};

use crate::code_view::{self, FileView};
use crate::composer::chrome::Draft;
use crate::context::EditMenu;
use crate::live::{live, live_mut};
use crate::ui::Button;
use crate::{Workspace, media, quiet_button, ui};

use super::super::links::open_file_link;
use super::super::{Find, Selection};

pub(super) fn selected(s: &Workspace, k: &Kit, project: &str, path: &str) -> El {
    let l = live(s);
    let services = &l.app.services;
    let owner = (project.into(), path.into());
    let task = Task::file_preview(project, path);
    if let Some(error) = services.error(&task) {
        return unavailable(s, k, project, path, error);
    }
    if let Some((size, bytes)) = services.checkouts[project].binaries.get(path) {
        return binary(s, k, project, path, *size, bytes);
    }
    let body = if task.visual_preview() {
        if let Some(data) = services.images.get(&owner) {
            return image(s, k, project, path, media::Source::Data(data));
        }
        // A restored tab or an entry evicted by other previews may need a fresh read.
        loading_image(k)
            .key(code_view::source_key(project, path))
            .on_mount(move |s: &mut Workspace, tx| {
                let app = &mut live_mut(s).app;
                if !app.services.images.contains_key(&owner)
                    && !app.services.busy(&task)
                    && app.services.error(&task).is_none()
                {
                    app.task(task.clone());
                    tx.wake_after(std::time::Duration::ZERO);
                }
            })
    } else if let Some(file) = services.checkouts[project].files.get(path) {
        if let Some(doc) = l.panels.documents.get(&owner) {
            return document(s, k, project, path, file, doc);
        }
        super::super::label("Preparing file…", k)
    } else {
        ui::skeleton("Loading preview", 4, k)
    };
    pending(s, k, project, body)
}

fn binary(s: &Workspace, k: &Kit, project: &str, path: &str, size: u64, bytes: &[u8]) -> El {
    use std::fmt::Write;
    let mut dump = String::new();
    for (i, chunk) in bytes.chunks(8).enumerate() {
        let _ = write!(dump, "{:04x}  ", i * 8);
        for byte in chunk {
            let _ = write!(dump, "{byte:02x} ");
        }
        dump.push('\n');
    }
    let summary = if size > bytes.len() as u64 {
        format!("First {} of {size} bytes", bytes.len())
    } else {
        format!("Binary · {size} bytes")
    };
    let task = Task::file_preview(project, path);
    let body = col()
        .w_full()
        .grow(1.)
        .min_h(0.)
        .child(
            row()
                .w_full()
                .center_y()
                .px(8.)
                .child(ui::caption(summary, k).grow(1.))
                .child(
                    quiet_button(&ui::REFRESH, "Refresh preview")
                        .disabled(live(s).app.services.busy(&task))
                        .on_press(move |s: &mut Workspace| live_mut(s).app.task(task.clone()))
                        .build(k)
                        .key("refresh-file-preview"),
                ),
        )
        .child(
            col()
                .key(code_view::source_key(project, path))
                .w_full()
                .grow(1.)
                .min_h(0.)
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .child(
                    ui::metadata(dump, k)
                        .color(k.c.text_base)
                        .selectable(true)
                        .wrap()
                        .padding(8.)
                        .key("binary-preview"),
                ),
        );
    pending(s, k, project, body)
}

// A single file lends its tab to the toolbar. Keep it closable during slow
// remote reads and after a failed read or decode, before any actions exist.
fn pending(s: &Workspace, k: &Kit, project: &str, body: El) -> El {
    let checkout = &live(s).app.services.checkouts[project];
    col()
        .w_full()
        .grow(1.)
        .min_h(0.)
        .gap(4.)
        .children((checkout.tabs.len() == 1).then(|| super::tabs(s, k, project, checkout)))
        .child(body)
}

fn loading_image(k: &Kit) -> El {
    col()
        .w_full()
        .grow(1.)
        .center()
        .child(ui::caption("Loading image…", k).role("status"))
}

fn unavailable(s: &Workspace, k: &Kit, project: &str, path: &str, error: &str) -> El {
    let task = Task::file_preview(project, path);
    let body = col()
        .w_full()
        .grow(1.)
        .min_h(0.)
        .center()
        .gap(8.)
        .child(
            ui::caption(error, k)
                .color(k.c.danger.fg)
                .wrap_anywhere()
                .max_lines(3)
                .help(error)
                .selectable(true),
        )
        .child(
            Button::new("Retry")
                .variant(ButtonVariant::GhostMuted)
                .icon(&ui::REFRESH)
                .disabled(live(s).app.services.busy(&task))
                .on_press(move |s: &mut Workspace| live_mut(s).app.task(task.clone()))
                .build(k)
                .key("retry-file-preview"),
        );
    pending(s, k, project, body)
}

fn image(s: &Workspace, k: &Kit, project: &str, path: &str, source: media::Source<'_>) -> El {
    let name = path.rsplit('/').next().unwrap_or(path);
    let viewport = &live(s).panels.browser.viewport;
    let picture = match media::Picture::load(s, name, source, viewport) {
        Ok(Some(picture)) => picture,
        Ok(None) => return pending(s, k, project, loading_image(k)),
        Err(error) => return unavailable(s, k, project, path, &error),
    };
    let content = picture.view(s, k, false);
    col()
        .w_full()
        .grow(1.)
        .min_h(0.)
        .child(actions(s, k, project, path, content.media_actions))
        .child(content.body.grow(1.).min_h(0.).focus_ring_for(
            "image-canvas",
            1.5,
            -1.5,
            k.c.border_focus,
        ))
}

fn document(
    s: &Workspace,
    k: &Kit,
    project: &str,
    path: &str,
    file: &ProjectFileContent,
    document: &code_view::Document,
) -> El {
    let view = document.view();
    let mut mode = None;
    let svg = code_view::svg_path(path) && !file.truncated;
    if svg || code_view::markdown_path(path) {
        let kind = if svg { "SVG" } else { "Markdown" };
        let rendered = view == FileView::Rendered;
        let rendered_owner = (project.to_owned(), path.to_owned());
        let source_owner = rendered_owner.clone();
        mode = Some(
            row().w_full().child(
                ui::segmented_track()
                    .label("File view")
                    .child(
                        ui::segment("Rendered", rendered, k)
                            .key("file-view-rendered")
                            .label(format!("Rendered {kind}"))
                            .on_press(move |s: &mut Workspace| {
                                live_mut(s)
                                    .panels
                                    .set_file_view(&rendered_owner, FileView::Rendered);
                            }),
                    )
                    .child(
                        ui::segment("Source", !rendered, k)
                            .key("file-view-source")
                            .label(format!("{kind} source"))
                            .on_press(move |s: &mut Workspace| {
                                live_mut(s)
                                    .panels
                                    .set_file_view(&source_owner, FileView::Source);
                            }),
                    ),
            ),
        );
    }
    let mut browser = col().w_full().gap(4.0);
    if file.truncated {
        browser = browser.child(ui::caption("Partial file · preview size limit reached", k));
    }
    if let Some(mode) = mode {
        browser = browser.child(mode);
    }
    if view == FileView::Rendered {
        if svg {
            return browser
                .child(image(
                    s,
                    k,
                    project,
                    path,
                    media::Source::Svg(&file.content),
                ))
                .grow(1.)
                .min_h(0.);
        }
        browser = browser.child(actions(s, k, project, path, None));
    }
    if let Find::Open { cursor } = live(s).panels.finding {
        let query = live(s).panels.find.text.to_lowercase();
        let match_status = (!query.is_empty()).then(|| {
            let total = file
                .content
                .lines()
                .filter(|line| line.to_lowercase().contains(&query))
                .count();
            if total == 0 {
                "No matches".to_owned()
            } else if let Some(at) = cursor.filter(|&i| i < total) {
                format!("{}/{total}", at + 1)
            } else {
                format!("{total}")
            }
        });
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
                .children(match_status.map(|status| ui::caption(status, k).px(4.0)))
                .child(
                    quiet_button(&glyphs::CHEVRON_UP, "Previous match")
                        .on_press(|s: &mut Workspace, tx: &mut rune::Tx| {
                            super::find_next(s, true, tx)
                        })
                        .build(k),
                )
                .child(
                    quiet_button(&glyphs::CHEVRON_DOWN, "Next match")
                        .on_press(|s: &mut Workspace, tx: &mut rune::Tx| {
                            super::find_next(s, false, tx)
                        })
                        .build(k),
                )
                .child(
                    quiet_button(&glyphs::CLOSE, "Close find")
                        .on_press(|s: &mut Workspace| {
                            let l = live_mut(s);
                            l.panels.close_find();
                            l.focus();
                        })
                        .build(k)
                        .key("close-local-file-search"),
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
        document.position.capture(&key);
    } else {
        document
            .rendered_position
            .capture(&format!("{key}/rendered"));
    }
    browser.child(viewer).grow(1.0).min_h(0.0)
}

fn actions(s: &Workspace, k: &Kit, project: &str, path: &str, media_actions: Option<El>) -> El {
    let draft = Draft::for_file(live(s), project);
    let has_selection = live(s)
        .panels
        .selection
        .as_ref()
        .is_some_and(|selection| selection.project == project && selection.path == path);
    let owner = (project.to_owned(), path.to_owned());
    let refresh = Task::file_preview(project, path);
    let pdf = refresh.pdf_preview();
    let raster = refresh.visual_preview();
    let checkout = &live(s).app.services.checkouts[project];
    let single = checkout.tabs.len() == 1;
    let label = if has_selection {
        "Add selection"
    } else {
        "Add to prompt"
    };
    let disabled = draft.is_none() || (raster && matches!(draft, Some(Draft::Boat(..))));
    let attach = move |s: &mut Workspace| {
        let live = live_mut(s);
        let Some(draft) = &draft else {
            return;
        };
        if raster {
            if let Some(data) = live.app.services.images.get(&owner) {
                let attachment = Attachment::image_data(owner.1.clone(), data.clone());
                draft.attach_snapshot(live, &owner.0, attachment);
            }
            return;
        }
        let Some(file) = live
            .app
            .services
            .checkouts
            .get(&owner.0)
            .and_then(|c| c.files.get(&owner.1))
        else {
            return;
        };
        let selected = live
            .panels
            .selection
            .as_ref()
            .filter(|selection| selection.project == owner.0 && selection.path == owner.1);
        let range = selected.and_then(|selection| selection.lines);
        let attachment = Attachment::new(
            file.path.clone(),
            selected
                .map(|selection| selection.text.clone())
                .unwrap_or_else(|| file.content.clone()),
            range,
            file.truncated,
        );
        draft.attach_snapshot(live, &owner.0, attachment);
    };
    let compact = single
        && rune::memo::window_layout("file-search-bar")
            .is_some_and(|r| r[2] < if media_actions.is_some() { 350. } else { 310. });
    let add = if compact {
        quiet_button(&crate::PLUS, label)
            .disabled(disabled)
            .on_press(attach)
            .build(k)
    } else {
        Button::new(label)
            .variant(ButtonVariant::GhostMuted)
            .icon(&crate::PLUS)
            .disabled(disabled)
            .on_press(attach)
            .build(k)
            .self_center()
            .h(28.)
            .px(6.)
    };
    row()
        .w_full()
        .gap(4.0)
        .center_y()
        .children(single.then(|| super::tabs(s, k, project, checkout).grow(1.)))
        .child(if pdf {
            ui::caption("Page 1", k)
        } else {
            add.key("attach-preview")
        })
        .children((!single).then(|| rune::el().grow(1.0)))
        .child(
            quiet_button(&ui::REFRESH, "Refresh preview")
                .disabled(live(s).app.services.busy(&refresh))
                .on_press(move |s: &mut Workspace| live_mut(s).app.task(refresh.clone()))
                .build(k)
                .key("refresh-file-preview"),
        )
        .child(media_actions.unwrap_or_else(|| {
            quiet_button(&glyphs::SEARCH, "Find in file · ⌘F")
                .on_press(|s: &mut Workspace| live_mut(s).panels.open_find())
                .build(k)
                .key("find-in-file")
        }))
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
    let viewer = DiffView::new(
        move |s: &Workspace| &live(s).panels.documents[&get].diff,
        move |s: &mut Workspace| &mut live_mut(s).panels.documents.get_mut(&edit).unwrap().diff,
    )
    .key(key)
    .syntax_theme(crate::theme::syntax(k))
    .file_header(|_, _, _| rune::el())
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
    // DiffView reserves 44pt for a virtual header and mounts a sticky copy
    // once it leaves the viewport. Keep one toolbar in that space throughout.
    .child(
        actions(s, k, project, path, None)
            .absolute(0., 0.)
            .h(44.)
            .fill(k.c.layer_01)
            .border_sides([0., 0., 1., 0.], k.c.border_weak),
    )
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
