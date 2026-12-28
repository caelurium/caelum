use caelum_core::application::{Attachment, Task};
use caelum_protocol::ProjectFileContent;
use rune::{El, Key, ScrollSpec, Tx, col, row};
use rune_kit::{
    ButtonVariant, Kit,
    diff::{self, DiffView},
    glyphs,
};
use std::rc::Rc;

use crate::code_view::{self, FileView};
use crate::composer::chrome::Draft;
use crate::live::{Live, live, live_mut};
use crate::panels::{Panels, ScrollRestore, ScrollTarget, Selection, Target};
use crate::ui::Button;
use crate::{Workspace, media, quiet_button, ui};

use super::super::links::open_file_link;

pub(super) fn selected(s: &Workspace, k: &Kit, project: &str, path: &str) -> El {
    let l = live(s);
    let services = &l.app.services;
    let task = Task::file_preview(project, path);
    if let Some(error) = services.error(&task) {
        return unavailable(s, k, project, task, error);
    }
    let checkout = &services.checkouts[project];
    if let Some((size, bytes)) = checkout.binaries.get(path) {
        return binary(s, k, project, path, task, *size, bytes);
    }
    let owner = (project.into(), path.into());
    let body = if task.visual_preview() {
        if let Some(data) = services.images.get(&owner) {
            return image(s, k, Rc::new(owner), task, media::Source::Data(data));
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
    } else if let Some(file) = checkout.files.get(path) {
        if let Some(doc) = l.panels.documents.get(&owner) {
            return document(s, k, Rc::new(owner), task, file, doc);
        }
        super::super::label("Preparing file…", k)
    } else {
        ui::skeleton("Loading preview", 4, k)
    };
    pending(s, k, project, body)
}

fn refresh_button(l: &Live, k: &Kit, task: Task) -> El {
    quiet_button(&ui::REFRESH, "Refresh preview")
        .disabled(l.app.services.busy(&task))
        .on_press(move |s: &mut Workspace| live_mut(s).app.task(task.clone()))
        .build(k)
        .key("refresh-file-preview")
}

fn binary(
    s: &Workspace,
    k: &Kit,
    project: &str,
    path: &str,
    task: Task,
    size: u64,
    bytes: &[u8],
) -> El {
    use std::fmt::Write;
    let mut dump = String::with_capacity(bytes.len() * 3 + bytes.len().div_ceil(8) * 7);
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
                .child(refresh_button(live(s), k, task)),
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

fn unavailable(s: &Workspace, k: &Kit, project: &str, task: Task, error: &str) -> El {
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

fn image(s: &Workspace, k: &Kit, owner: Rc<Target>, task: Task, source: media::Source<'_>) -> El {
    let (project, path) = owner.as_ref();
    let name = path.rsplit('/').next().unwrap_or(path);
    let viewport = &live(s).panels.browser.viewport;
    let picture = match media::Picture::load(s, name, source, viewport) {
        Ok(Some(picture)) => picture,
        Ok(None) => return pending(s, k, project, loading_image(k)),
        Err(error) => return unavailable(s, k, project, task, &error),
    };
    let content = picture.view(s, k, false);
    col()
        .w_full()
        .grow(1.)
        .min_h(0.)
        .child(actions(s, k, owner, task, content.media_actions))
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
    owner: Rc<Target>,
    task: Task,
    file: &ProjectFileContent,
    document: &code_view::Document,
) -> El {
    let (project, path) = owner.as_ref();
    let view = document.view();
    let svg = code_view::svg_path(path) && !file.truncated;
    let markdown = code_view::markdown_path(path);
    let mut browser = col().w_full().gap(4.0).grow(1.).min_h(0.);
    if file.truncated {
        browser = browser.child(ui::caption("Partial file · preview size limit reached", k));
    }
    if svg || markdown {
        let kind = if svg { "SVG" } else { "Markdown" };
        let segment = |name: &str, target, key: &str, label: String| {
            let owner = owner.clone();
            ui::segment(name, view == target, k)
                .key(key)
                .label(label)
                .on_press(move |s: &mut Workspace| live_mut(s).panels.set_file_view(&owner, target))
        };
        browser = browser.child(
            row().w_full().child(
                ui::segmented_track()
                    .label("File view")
                    .child(segment(
                        "Rendered",
                        FileView::Rendered,
                        "file-view-rendered",
                        format!("Rendered {kind}"),
                    ))
                    .child(segment(
                        "Source",
                        FileView::Source,
                        "file-view-source",
                        format!("{kind} source"),
                    )),
            ),
        );
    }
    if view == FileView::Rendered && svg {
        return browser.child(image(s, k, owner, task, media::Source::Svg(&file.content)));
    }
    let find = super::find::bar(live(s), &owner, &file.content, k);
    let key = code_view::source_key(project, path);
    if view == FileView::Rendered && markdown {
        let key = format!("{key}/rendered");
        document.rendered_position.capture(&key);
        return browser
            .child(actions(s, k, owner.clone(), task, None))
            .children(find)
            .child(rendered(s, k, owner, file, &key));
    }
    document.position.capture(&key);
    browser
        .children(find)
        .child(source(s, k, owner, task, file, &key))
}

fn attach_button(l: &Live, k: &Kit, owner: Rc<Target>, raster: bool, compact: bool) -> El {
    let draft = Draft::for_file(l, &owner.0);
    let label = if l.panels.file_selection(&owner).is_some() {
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
            if let Some(data) = live.app.services.images.get(owner.as_ref()) {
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
        let selected = live.panels.file_selection(&owner);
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
    if compact {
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
    }
}

fn actions(
    s: &Workspace,
    k: &Kit,
    owner: Rc<Target>,
    refresh: Task,
    media_actions: Option<El>,
) -> El {
    let l = live(s);
    let checkout = &l.app.services.checkouts[&owner.0];
    let single = checkout.tabs.len() == 1;
    let tab = single.then(|| super::tabs(s, k, &owner.0, checkout).grow(1.));
    row()
        .w_full()
        .gap(4.0)
        .center_y()
        .children(tab)
        .child(if refresh.pdf_preview() {
            ui::caption("Page 1", k)
        } else {
            let compact = single
                && rune::memo::window_layout("file-search-bar")
                    .is_some_and(|r| r[2] < if media_actions.is_some() { 350. } else { 310. });
            attach_button(l, k, owner, refresh.visual_preview(), compact).key("attach-preview")
        })
        .children((!single).then(|| rune::el().grow(1.0)))
        .child(refresh_button(l, k, refresh))
        .child(media_actions.unwrap_or_else(|| {
            quiet_button(&glyphs::SEARCH, "Find in file · ⌘F")
                .on_press(|s: &mut Workspace| live_mut(s).panels.open_find())
                .build(k)
                .key("find-in-file")
        }))
}

fn track_selection(viewer: El, owner: Rc<Target>) -> El {
    viewer.on_selection_change(move |s: &mut Workspace, change, _| {
        live_mut(s).panels.selection = change.selection().map(|selection| Selection {
            project: owner.0.clone(),
            path: owner.1.clone(),
            text: selection.text().into(),
            lines: None,
        });
    })
}

fn source(
    s: &Workspace,
    k: &Kit,
    owner: Rc<Target>,
    task: Task,
    file: &ProjectFileContent,
    key: &str,
) -> El {
    let get = owner.clone();
    let edit = owner.clone();
    let keyboard = owner.clone();
    let selected = owner.clone();
    let viewer = DiffView::new(
        move |s: &Workspace| &live(s).panels.documents[get.as_ref()].diff,
        move |s: &mut Workspace| {
            &mut live_mut(s)
                .panels
                .documents
                .get_mut(edit.as_ref())
                .unwrap()
                .diff
        },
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
        actions(s, k, owner.clone(), task, None)
            .absolute(0., 0.)
            .h(44.)
            .fill(k.c.layer_01)
            .border_sides([0., 0., 1., 0.], k.c.border_weak),
    )
    .focusable(true)
    .on_key(move |s: &mut Workspace, ev, tx| {
        let p = &mut live_mut(s).panels;
        let handled = code_view::key(
            &mut p.documents.get_mut(keyboard.as_ref()).unwrap().diff,
            ev,
            tx,
        );
        if handled && ev.key == Key::Escape {
            p.selection = None;
        }
        handled
    });
    let selection = live(s).panels.file_selection(&owner);
    crate::context::file(
        track_selection(viewer, owner.clone()),
        owner.0.clone(),
        owner.1.clone(),
        selection
            .map(|s| s.text.clone())
            .unwrap_or_else(|| file.content.clone()),
        selection.and_then(|s| s.lines),
        key.to_owned(),
    )
}

fn rendered(s: &Workspace, k: &Kit, owner: Rc<Target>, file: &ProjectFileContent, key: &str) -> El {
    let style = crate::theme::markdown(k);
    let render = || {
        let link = owner.clone();
        let escape = owner.clone();
        let viewer = crate::diagrams::markdown(s, k, owner.as_ref(), &file.content)
            .selectable(true)
            .on_link_tx(move |s: &mut Workspace, url, tx| {
                open_file_link(s, &link.0, &link.1, url, tx)
            })
            .render(&style)
            .role("document")
            .label(format!("Rendered {}", owner.1))
            .focusable(true)
            .on_key(move |s: &mut Workspace, ev, _| {
                let panels = &mut live_mut(s).panels;
                ev.key == Key::Escape
                    && panels
                        .selection
                        .take_if(|selection| {
                            selection.project == escape.0 && selection.path == escape.1
                        })
                        .is_some()
            });
        track_selection(viewer, owner.clone())
    };
    // Diagram workers can replace a code block without changing the Markdown.
    let id = format!("{key}/markdown");
    let rendered = if crate::diagrams::may_contain(&file.content) {
        render().key(id)
    } else {
        let version = (
            &owner,
            &file.content,
            &style,
            s.copy_feedback.code_status(s.clock),
        );
        rune::memo(id, version, render)
    };
    col()
        .key(key)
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

impl Panels {
    fn file_selection(&self, owner: &Target) -> Option<&Selection> {
        self.selection
            .as_ref()
            .filter(|s| s.project == owner.0 && s.path == owner.1)
    }

    pub(in crate::panels) fn set_file_view(&mut self, owner: &Target, view: FileView) {
        let Some(document) = self.documents.get_mut(owner) else {
            return;
        };
        if document.view() == view {
            return;
        }
        document.set_view(view);
        match view {
            FileView::Source => {
                self.selection = self.source_selections.remove(owner);
                if let Some(offset) = document.position.get() {
                    self.pending_scroll = Some(ScrollRestore {
                        target: ScrollTarget::Document(owner.clone()),
                        offset,
                    });
                }
            }
            FileView::Rendered => {
                if let Some(offset) = document.rendered_position.get() {
                    self.pending_scroll = Some(ScrollRestore {
                        target: ScrollTarget::Rendered(owner.clone()),
                        offset,
                    });
                }
                if let Some(selection) = self
                    .selection
                    .take_if(|selection| selection.project == owner.0 && selection.path == owner.1)
                {
                    self.source_selections.insert(owner.clone(), selection);
                }
                self.close_find();
            }
        }
    }

    pub(in crate::panels) fn reveal_source_line(
        &mut self,
        owner: &Target,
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
