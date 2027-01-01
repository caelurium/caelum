//! Preview off the UI thread. Only the explicit restore action may replace the
//! store; switching sources, exporting and closing the page are read-only.
use super::{Live, live, live_mut};
use crate::{
    Workspace,
    ui::{self, Button},
};
use caelum_core::application::{Provider, ProviderRuntime, RecoveryCopy, RecoveryPreview};
use rune::{El, FileDialogOptions, ScrollSpec, Tx, col, row, text};
use rune_kit::{ButtonVariant, Kit, ScrollBar, shell::Page};
use std::{
    path::PathBuf,
    rc::Rc,
    sync::mpsc::{self, Receiver},
    time::SystemTime,
};

#[derive(Default)]
pub(crate) struct State {
    visit: Rc<()>,
    copies: Vec<RecoveryCopy>,
    preview: Option<RecoveryPreview>,
    source: String,
    installed: Vec<Provider>,
    job: Option<Receiver<Result<Loaded, String>>>,
    error: Option<String>,
    exported: Option<PathBuf>,
    expanded: bool,
    details: bool,
}

struct Loaded {
    copies: Option<Vec<RecoveryCopy>>,
    source: String,
    preview: Option<RecoveryPreview>,
    installed: Vec<Provider>,
}

fn date(time: SystemTime) -> String {
    chrono::DateTime::<chrono::Local>::from(time)
        .format("%b %-d, %Y · %H:%M:%S")
        .to_string()
}

fn label(copy: &RecoveryCopy) -> String {
    let mut name = date(copy.date);
    if copy.before_migration {
        name.push_str(" · Before migration");
    }
    name
}

fn load(l: &mut Live, read: impl FnOnce() -> Result<Loaded, String> + Send + 'static) {
    let wake = l.waker();
    let Some(state) = &mut l.recovery else { return };
    let (send, recv) = mpsc::channel();
    state.job = Some(recv);
    state.visit = Rc::new(());
    state.preview = None;
    state.error = None;
    state.exported = None;
    state.expanded = false;
    state.details = false;
    std::thread::spawn(move || {
        let _ = send.send(read());
        if let Some(wake) = wake {
            wake();
        }
    });
}

pub(super) fn poll(l: &mut Live) -> bool {
    let Some(state) = &mut l.recovery else {
        return false;
    };
    let Some(job) = &state.job else { return false };
    match job.try_recv() {
        Err(mpsc::TryRecvError::Empty) => return false,
        Err(_) => state.error = Some("Workspace preview interrupted.".into()),
        Ok(Err(error)) => state.error = Some(error),
        Ok(Ok(result)) => {
            if let Some(copies) = result.copies {
                state.copies = copies;
            }
            state.installed = result.installed;
            state.source = result.source;
            state.preview = result.preview;
        }
    }
    state.job = None;
    true
}

pub(crate) fn open(l: &mut Live) {
    if l.fixture {
        l.recovery = Some(State {
            source: "Current workspace".into(),
            preview: Some(RecoveryPreview::new(l.app.snapshot())),
            installed: vec![Provider::Codex],
            ..Default::default()
        });
        return;
    }
    let Some(store) = l.app.recovery_store().cloned() else {
        return;
    };
    l.recovery = Some(State::default());
    let current = l.app.restored().then(|| l.app.snapshot());
    let installed = l.app.services.installed_providers.clone();
    load(l, move || {
        let copies = store.recovery_copies()?;
        let (source, preview) = if let Some(current) = current {
            (
                "Current workspace".into(),
                Some(RecoveryPreview::new(current)),
            )
        } else if let Some(copy) = copies.first() {
            (label(copy), Some(copy.preview()?))
        } else {
            ("No valid snapshots".into(), None)
        };
        Ok(Loaded {
            copies: Some(copies),
            source,
            preview,
            installed: installed
                .unwrap_or_else(|| ProviderRuntime::default().installed_providers()),
        })
    });
}

fn select(
    l: &mut Live,
    source: String,
    read: impl FnOnce() -> Result<RecoveryPreview, String> + Send + 'static,
) {
    let Some(state) = &l.recovery else { return };
    let installed = state.installed.clone();
    load(l, move || {
        Ok(Loaded {
            copies: None,
            source,
            preview: Some(read()?),
            installed,
        })
    });
}

// Native dialogs may finish after Back, a different source, or a fresh visit.
fn owner(s: &Workspace) -> Rc<()> {
    live(s).recovery.as_ref().unwrap().visit.clone()
}

fn still_open(s: &Workspace, owner: &Rc<()>) -> bool {
    live(s)
        .recovery
        .as_ref()
        .is_some_and(|r| Rc::ptr_eq(&r.visit, owner))
}

fn import(s: &mut Workspace, tx: &mut Tx) {
    let visit = owner(s);
    tx.open_file(
        FileDialogOptions::default().filter("JSON", &["json"]),
        move |s: &mut Workspace, result, _| {
            if !still_open(s, &visit) {
                return;
            }
            let l = live_mut(s);
            match result {
                Ok(Some(path)) => {
                    let name = path
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned();
                    select(l, name, move || RecoveryPreview::read(&path));
                }
                Err(e) => {
                    if let Some(state) = &mut l.recovery {
                        state.error = Some(e.to_string());
                    }
                }
                _ => {}
            }
        },
    );
}

fn export(s: &mut Workspace, tx: &mut Tx) {
    let visit = owner(s);
    let options = FileDialogOptions {
        title: "Export workspace".into(),
        file_name: Some("caelum-workspace.json".into()),
        ..Default::default()
    };
    tx.save_file(
        options.filter("JSON", &["json"]),
        move |s: &mut Workspace, result, _| {
            if !still_open(s, &visit) {
                return;
            }
            let state = live_mut(s).recovery.as_mut().expect("open recovery visit");
            let Some(preview) = &state.preview else {
                return;
            };
            match result {
                Ok(Some(path)) => match preview.export(&path) {
                    Ok(()) => {
                        state.exported = Some(path);
                        state.error = None;
                    }
                    Err(e) => state.error = Some(e),
                },
                Err(e) => state.error = Some(e.to_string()),
                _ => {}
            }
        },
    );
}

fn locate(s: &mut Workspace, old: String, tx: &mut Tx) {
    let visit = owner(s);
    tx.open_folder(
        FileDialogOptions::default(),
        move |s: &mut Workspace, result, _| {
            if !still_open(s, &visit) {
                return;
            }
            let state = live_mut(s).recovery.as_mut().expect("open recovery visit");
            let Some(preview) = &mut state.preview else {
                return;
            };
            match result {
                Ok(Some(path)) => state.error = preview.locate(&old, &path).err(),
                Err(e) => state.error = Some(e.to_string()),
                _ => {}
            }
        },
    );
}

fn restore(s: &mut Workspace) {
    let l = live_mut(s);
    let Some(store) = l.app.recovery_store().cloned() else {
        return;
    };
    let Some(state) = &mut l.recovery else { return };
    let empty;
    let preview = if let Some(preview) = &state.preview {
        preview
    } else if !l.app.restored() && state.copies.is_empty() && state.job.is_none() {
        empty = RecoveryPreview::new(caelum_core::application::Workspace::default().snapshot());
        &empty
    } else {
        return;
    };
    if l.store_lock.is_none()
        || l.app.restored()
            && (!l.app.saved_for_restart()
                || l.app.sessions.iter().any(|s| s.working())
                || l.app
                    .remote
                    .saved
                    .checkouts
                    .keys()
                    .any(|id| l.app.remote_turn_active(id)))
    {
        state.error = Some("Wait for active work and saves to finish, then try again.".into());
        return;
    }
    match store.restore(preview) {
        Ok(_) => l.reopen(store),
        Err(e) => state.error = Some(e),
    }
}

pub(crate) fn view(s: &Workspace, k: &Kit, inset: f32) -> El {
    let l = live(s);
    let state = l.recovery.as_ref().unwrap();
    let mut body = col().w_full().max_w(680.0).padding(24.0).gap(12.0);
    if let Some(error) = l.app.persistence_error() {
        body = body.child(ui::notice("Couldn’t load workspace", error, k));
    }
    let mut actions = row().w_full().center_y().flex_wrap().gap(8.0);
    if l.app.restored() {
        actions = actions.child(
            Button::new("Back")
                .on_press(|s: &mut Workspace| live_mut(s).recovery = None)
                .build(k)
                .key("recovery-back"),
        );
    } else if !l.fixture {
        actions = actions.child(
            Button::new("Retry load")
                .on_press(|s: &mut Workspace| {
                    let l = live_mut(s);
                    if let Some(store) = l.app.recovery_store().cloned() {
                        l.reopen(store);
                    }
                })
                .build(k)
                .key("recovery-retry"),
        );
    }
    actions = actions.child(
        Button::new("Import JSON…")
            .on_press_tx(import)
            .build(k)
            .key("recovery-import"),
    );
    if !state.copies.is_empty() {
        let count = state.copies.len();
        actions = actions.child(
            Button::new(if state.expanded {
                "Hide snapshots".into()
            } else {
                format!("Snapshots ({count})")
            })
            .on_press(|s: &mut Workspace| {
                let state = live_mut(s).recovery.as_mut().unwrap();
                state.expanded = !state.expanded;
            })
            .build(k)
            .key("recovery-copies"),
        );
    }
    body = body.child(actions);
    if state.expanded {
        for (i, copy) in state.copies.iter().enumerate() {
            let copy = copy.clone();
            body = body.child(
                Button::new(label(&copy))
                    .on_press(move |s: &mut Workspace| {
                        let copy = copy.clone();
                        select(live_mut(s), label(&copy), move || copy.preview());
                    })
                    .build(k)
                    .key(format!("recovery-copy-{i}")),
            );
        }
    }
    if let Some(error) = &state.error {
        body = body.child(ui::caption(error, k).color(k.c.danger.fg).role("alert"));
    }
    if state.job.is_some() {
        body = body.child(ui::caption("Reading workspace…", k));
    } else if let Some(preview) = &state.preview {
        let is_current = l.app.restored() && state.source == "Current workspace";
        body = body.child(ui::divider(k)).child(summary(state, preview, k));
        let actions = row()
            .flex_wrap()
            .gap(8.0)
            .child(
                Button::new("Restore workspace")
                    .variant(ButtonVariant::Contrast)
                    .disabled(is_current)
                    .on_press(restore)
                    .build(k)
                    .key("recovery-restore"),
            )
            .child(
                Button::new("Export JSON…")
                    .on_press_tx(export)
                    .build(k)
                    .key("recovery-export"),
            );
        body = body
            .child(ui::divider(k))
            .children((!is_current).then(|| ui::caption("Original file kept · queues paused", k)))
            .child(actions);
        if let Some(path) = &state.exported {
            body = body.child(ui::selectable_caption(
                format!("Exported to {}", path.display()),
                k,
            ));
        }
    } else if state.error.is_none() {
        body = body
            .child(ui::caption(
                "No valid snapshots. Import a workspace file or retry after reconnecting storage.",
                k,
            ))
            .child(
                Button::new("Start empty and keep original")
                    .on_press(restore)
                    .build(k)
                    .key("recovery-empty"),
            );
    }
    let content = col()
        .w_full()
        .h_full()
        .min_h(0.0)
        .items_center()
        .fill(k.c.layer_01)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(body)
        .key("recovery-scroll")
        .scroll_bar(k);
    Page::new(content)
        .title("Workspace recovery")
        .titlebar_inset(inset)
        .flat_main(true)
        .build(k)
}

fn summary(state: &State, preview: &RecoveryPreview, k: &Kit) -> El {
    let snapshot = preview.snapshot();
    let settings = &snapshot.preferences;
    let family = crate::theme::FAMILIES
        .iter()
        .find_map(|(id, name)| (*id == settings.theme_family).then_some(*name))
        .unwrap_or(&settings.theme_family);
    let mode = match settings.theme.as_str() {
        "light" => "Light",
        "dark" => "Dark",
        "system" => "System",
        other => other,
    };
    let mut body = col()
        .w_full()
        .gap(10.0)
        .child(
            text(&state.source)
                .font(crate::theme::section_title())
                .color(k.c.text_base)
                .truncate(),
        )
        .child(
            text(format!(
                "Projects: {}  ·  Session links: {}  ·  Drafts: {}  ·  Queued: {}",
                snapshot.projects.len() + snapshot.remote.checkouts.len(),
                preview.links,
                preview.drafts,
                preview.queued
            ))
            .font(k.ty.ui_medium)
            .color(k.c.text_base)
            .wrap(),
        )
        .child(ui::caption(
            format!("{family} · {mode} · {}", settings.default_provider.name()),
            k,
        ));
    if !snapshot.projects.is_empty()
        || !snapshot.sessions.is_empty()
        || !snapshot.remote.checkouts.is_empty()
        || preview.missing.len() > 2
    {
        body = body.child(
            Button::new(if state.details {
                "Hide details"
            } else {
                "Show projects and sessions"
            })
            .on_press(|s: &mut Workspace| {
                let state = live_mut(s).recovery.as_mut().unwrap();
                state.details = !state.details;
            })
            .build(k)
            .key("recovery-details"),
        );
        if state.details {
            for project in &snapshot.projects {
                body = body.child(ui::caption(&project.path, k));
            }
            for c in snapshot.remote.checkouts.values() {
                body = body.child(ui::caption(
                    format!("{} · {}", c.title(), c.source.repository),
                    k,
                ));
            }
            for s in &snapshot.sessions {
                body = body.child(ui::caption(
                    format!(
                        "{} · {} · {}{}",
                        s.scope.provider.name(),
                        s.title,
                        s.scope.project,
                        if s.draft.is_empty() { "" } else { " · Draft" }
                    ),
                    k,
                ));
            }
        }
    }
    if preview.missing.len() > 2 && !state.details {
        body = body.child(ui::caption(
            format!(
                "{} offline checkouts · Show details to locate",
                preview.missing.len()
            ),
            k,
        ));
    } else {
        for (i, path) in preview.missing.iter().enumerate() {
            let old = path.clone();
            body = body.child(
                row()
                    .w_full()
                    .gap(8.0)
                    .center_y()
                    .child(
                        ui::caption(format!("Offline · {path}"), k)
                            .grow(1.0)
                            .min_w(0.0)
                            .truncate()
                            .help(path),
                    )
                    .child(
                        Button::new("Locate…")
                            .on_press_tx(move |s, tx| locate(s, old.clone(), tx))
                            .build(k)
                            .key(format!("recovery-locate-{i}")),
                    ),
            );
        }
    }
    for provider in Provider::ALL {
        if !preview.uses(provider) || state.installed.contains(&provider) {
            continue;
        }
        let mut line = row().w_full().gap(8.0).center_y().flex_wrap().child(
            ui::caption(
                format!("{} unavailable · Session links kept", provider.name()),
                k,
            )
            .min_w(0.0)
            .grow(1.0),
        );
        if let Some(&to) = state.installed.first()
            && (settings.default_provider == provider
                || snapshot.home.provider == Some(provider)
                || snapshot
                    .sessions
                    .iter()
                    .any(|s| s.scope.provider == provider && s.remote_id.is_none()))
        {
            line = line.child(
                Button::new(format!("Use {} for unlinked drafts", to.name()))
                    .on_press(move |s: &mut Workspace| {
                        if let Some(p) = live_mut(s)
                            .recovery
                            .as_mut()
                            .and_then(|r| r.preview.as_mut())
                        {
                            p.use_for_drafts(provider, to);
                        }
                    })
                    .build(k)
                    .key(format!("recovery-provider-{}", provider.as_str())),
            );
        }
        body = body.child(line);
    }
    body
}

pub(crate) fn scene(s: &mut Workspace) {
    let l = live_mut(s);
    if l.fixture {
        open(l);
        l.recovery.as_mut().unwrap().source = "Dec 19, 2026 · 10:35:00".into();
    }
}
