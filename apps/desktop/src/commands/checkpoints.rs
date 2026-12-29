use crate::{
    Workspace,
    live::{Live, live, live_mut},
    panels::{self, Screen},
    ui::{self, Button},
};
use caelum_core::{
    application::{Scope, Task, presentation::duration},
    checkpoints::{CheckpointDiff, TurnCheckpoint, TurnEdit},
};
use rune::{El, ScrollSpec, col, row, text};
use rune_kit::{ButtonVariant, Kit, ScrollBar};

pub(super) struct Browser {
    index: usize,
    scope: Scope,
    selected: Option<String>,
    restore: Option<Restore>,
    /// The captured turn that opened this review. Its files and patches stay immutable.
    turn: Option<TurnScope>,
}

struct TurnScope {
    checkpoint_id: String,
    edits: Vec<TurnEdit>,
}

#[derive(Clone, PartialEq, Eq)]
struct Restore {
    route: u64,
    checkpoint: TurnCheckpoint,
    working_tree: String,
    paths: Vec<String>,
    edits: Option<Vec<TurnEdit>>,
}

impl Browser {
    fn checkpoints<'a>(&self, l: &'a Live) -> Option<&'a [TurnCheckpoint]> {
        let session = l.app.sessions.get(self.index)?;
        (session.scope == self.scope && !session.forgotten()).then_some(&session.checkpoints)
    }

    fn diff_task(&self, cp: &TurnCheckpoint) -> Task {
        Task::CheckpointDiff {
            project: self.scope.project.clone(),
            tree_oid: cp.tree_oid.clone(),
        }
    }

    fn restore_task(
        &self,
        cp: &TurnCheckpoint,
        working_tree: Option<String>,
        paths: Option<Vec<String>>,
        edits: Option<Vec<TurnEdit>>,
    ) -> Task {
        Task::RestoreCheckpoint {
            project: self.scope.project.clone(),
            tree_oid: cp.tree_oid.clone(),
            expected_worktree: working_tree,
            paths,
            edits,
        }
    }

    fn restore_paths(&self, diff: &CheckpointDiff) -> Vec<String> {
        diff.paths
            .iter()
            .filter(|path| {
                self.turn
                    .as_ref()
                    .is_none_or(|turn| turn.edits.iter().any(|edit| &edit.path == *path))
            })
            .cloned()
            .collect()
    }

    fn diff<'a>(&self, l: &'a Live, cp: &TurnCheckpoint) -> Option<&'a CheckpointDiff> {
        let (oid, diff) = l
            .app
            .services
            .checkouts
            .get(&self.scope.project)?
            .checkpoint_diff
            .as_ref()?;
        (oid == &cp.tree_oid).then_some(diff)
    }

    fn restorable<'a>(&self, l: &'a Live, cp: &TurnCheckpoint) -> Option<&'a CheckpointDiff> {
        if self.selected.as_ref() != Some(&cp.id)
            || !self.checkpoints(l)?.contains(cp)
            || l.app
                .sessions
                .iter()
                .any(|session| session.scope.project == self.scope.project && session.working())
            || l.app.services.busy(&self.diff_task(cp))
            || l.app
                .services
                .busy(&self.restore_task(cp, None, None, None))
        {
            return None;
        }
        self.diff(l, cp).filter(|diff| {
            !diff.paths.is_empty()
                && !diff.working_tree.is_empty()
                && !self.restore_paths(diff).is_empty()
                && self.turn.as_ref().is_none_or(|turn| !turn.edits.is_empty())
        })
    }
}

pub(crate) fn open(s: &mut Workspace) {
    let l = live_mut(s);
    let Some(index) = crate::split::composer_target(l).or(l.app.selected) else {
        return;
    };
    let session = &l.app.sessions[index];
    let browser = Browser {
        index,
        scope: session.scope.clone(),
        selected: session.checkpoints.last().map(|cp| cp.id.clone()),
        restore: None,
        turn: None,
    };
    if let Some(cp) = session.checkpoints.last() {
        l.app.task(browser.diff_task(cp));
    }
    l.commands.checkpoints = Some(browser);
    panels::open_page(l, Screen::Checkpoints);
}

/// Opens the checkpoint review for one transcript turn, limiting restore to its edits.
pub(crate) fn open_turn(
    s: &mut Workspace,
    index: usize,
    checkpoint_id: &str,
    edits: Vec<TurnEdit>,
) {
    let l = live_mut(s);
    let (scope, cp) = {
        let Some(session) = l.app.sessions.get(index) else {
            return;
        };
        if session.forgotten() {
            return;
        }
        let Some(cp) = session.checkpoints.iter().find(|cp| cp.id == checkpoint_id) else {
            return;
        };
        (session.scope.clone(), cp.clone())
    };
    let browser = Browser {
        index,
        scope,
        selected: Some(cp.id.clone()),
        restore: None,
        turn: Some(TurnScope {
            checkpoint_id: cp.id.clone(),
            edits,
        }),
    };
    if browser.diff(l, &cp).is_none() {
        l.app.task(browser.diff_task(&cp));
    }
    l.commands.checkpoints = Some(browser);
    panels::open_page(l, Screen::Checkpoints);
}

fn select(s: &mut Workspace, index: usize, id: &str) {
    let l = live_mut(s);
    let Some(browser) = l.commands.checkpoints.as_ref().filter(|b| b.index == index) else {
        return;
    };
    if browser
        .turn
        .as_ref()
        .is_some_and(|turn| turn.checkpoint_id != id)
    {
        return;
    }
    let Some(cp) = browser
        .checkpoints(l)
        .and_then(|list| list.iter().find(|cp| cp.id == id))
    else {
        return;
    };
    let task = browser.diff_task(cp);
    if l.panels.overlay() != Some(Screen::Checkpoints)
        || l.app
            .services
            .busy(&browser.restore_task(cp, None, None, None))
    {
        return;
    }
    let browser = l.commands.checkpoints.as_mut().unwrap();
    browser.selected = Some(id.to_owned());
    browser.restore = None;
    l.app.task(task);
}

pub(crate) fn view(s: &Workspace, k: &Kit) -> El {
    let l = live(s);
    let Some(browser) = &l.commands.checkpoints else {
        return col();
    };
    let Some(checkpoints) = browser.checkpoints(l) else {
        return ui::caption("Session unavailable", k);
    };
    if checkpoints.is_empty() {
        return ui::caption("No checkpoints yet", k);
    }
    let index = browser.index;
    let now = caelum_core::application::presentation::now();
    let mut list = col().w_full().gap(2.0);
    let scoped = browser
        .turn
        .as_ref()
        .map(|turn| turn.checkpoint_id.as_str());
    for cp in checkpoints
        .iter()
        .rev()
        .filter(|cp| scoped.is_none_or(|id| cp.id == id))
    {
        let active = Some(&cp.id) == browser.selected.as_ref();
        let age = duration(now.saturating_sub(cp.created_at));
        let id = cp.id.clone();
        list = list.child(
            k.interactive(
                row()
                    .w_full()
                    .min_h(32.0)
                    .center_y()
                    .gap(8.0)
                    .px(8.0)
                    .radius(6.0)
                    .fill(if active {
                        k.c.pressed
                    } else {
                        rune::Color::TRANSPARENT
                    })
                    .checked(active)
                    .child(
                        text(&cp.prompt_excerpt)
                            .font(k.ty.ui_medium)
                            .color(k.c.text_base)
                            .truncate()
                            .grow(1.0)
                            .min_w(0.0),
                    )
                    .child(ui::metadata(format!("{age} ago"), k)),
            )
            .key(format!("checkpoint-item-{id}"))
            .role("button")
            .label(&cp.prompt_excerpt)
            .focusable(true)
            .focus_ring(1.5, 0.0, k.c.border_focus)
            .on_press(move |s: &mut Workspace| select(s, index, &id)),
        );
    }
    let body = col()
        .key("checkpoints-panel")
        .w_full()
        .max_w(860.0)
        .self_center()
        .h_full()
        .min_h(0.0)
        .gap(8.0)
        .child(
            list.max_h(124.0)
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .scroll_bar(k),
        )
        .child(ui::divider(k));
    let Some(cp) = checkpoints
        .iter()
        .find(|cp| Some(&cp.id) == browser.selected.as_ref())
    else {
        return body.child(ui::caption("Select a checkpoint", k));
    };
    let diff_task = browser.diff_task(cp);
    let restore_task = browser.restore_task(cp, None, None, None);
    let restoring = l.app.services.busy(&restore_task);
    let loading = l.app.services.busy(&diff_task);
    let diff = browser.diff(l, cp);
    let turn = browser.turn.is_some();
    let status = if restoring {
        "Restoring files…".into()
    } else if loading {
        "Computing diff…".into()
    } else if let Some(diff) = diff {
        let selected = browser.restore_paths(diff).len();
        let kept = diff.paths.len().saturating_sub(selected);
        match (selected, kept) {
            (0, 0) => "Working tree matches checkpoint".into(),
            (0, kept) => format!("Turn files match checkpoint · {kept} other changes kept"),
            (1, 0) if turn => "1 turn file".into(),
            (n, 0) if turn => format!("{n} turn files"),
            (1, 0) => "1 changed file".into(),
            (n, 0) => format!("{n} changed files"),
            (1, kept) => format!("1 turn file · {kept} other changes kept"),
            (n, kept) => format!("{n} turn files · {kept} other changes kept"),
        }
    } else {
        String::new()
    };
    let id = cp.id.clone();
    let checkpoint = cp.clone();
    let mut body = body.child(
        row()
            .w_full()
            .flex_wrap()
            .center_y()
            .gap(6.0)
            .child(ui::caption(status, k).grow(1.0).min_w(0.0))
            .child(
                Button::new("Refresh")
                    .variant(ButtonVariant::GhostMuted)
                    .disabled(loading || restoring)
                    .on_press(move |s: &mut Workspace| select(s, index, &id))
                    .build(k)
                    .key("checkpoint-refresh"),
            )
            .child(
                Button::new(if turn {
                    "Undo turn files…"
                } else {
                    "Restore files…"
                })
                .variant(if turn {
                    ButtonVariant::Contrast
                } else {
                    ButtonVariant::Neutral
                })
                .disabled(browser.restorable(l, cp).is_none())
                .on_press(move |s: &mut Workspace| prepare_restore(s, &checkpoint))
                .build(k)
                .key("checkpoint-restore"),
            ),
    );
    if let Some(error) = l
        .app
        .services
        .error(&restore_task)
        .or_else(|| l.app.services.error(&diff_task))
    {
        body = body.child(ui::caption(error, k).color(k.c.danger.fg).wrap());
    }
    if let Some(diff) = diff.filter(|d| !d.paths.is_empty()) {
        body = body
            .child(paths(&diff.paths, k).max_h(88.0))
            .child(ui::divider(k));
        if diff.truncated {
            body = body.child(ui::caption("Diff preview truncated to 256 KiB", k));
        }
        body = body.child(
            col()
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .key("checkpoint-diff-body")
                .child(render_diff(&diff.diff, k))
                .scroll_bar(k),
        );
    }
    body
}

fn render_diff(patch: &str, k: &Kit) -> El {
    let mut rows = col()
        .w_full()
        .py(4.0)
        .radius(8.0)
        .fill(k.c.layer_01)
        .border(1.0, k.c.border_base)
        .clip_rounded(8.0);
    let mut in_hunk = false;
    for line in patch.lines() {
        if !in_hunk
            && (line.starts_with("index ") || line.starts_with("--- ") || line.starts_with("+++ "))
        {
            continue;
        }
        if let Some(rest) = line.strip_prefix("diff --git ") {
            in_hunk = false;
            let path = rest
                .split_whitespace()
                .nth(1)
                .and_then(|p| p.strip_prefix("b/"))
                .unwrap_or(rest);
            rows = rows.child(
                row()
                    .w_full()
                    .px(10.0)
                    .py(6.0)
                    .fill(ui::tonal_fill(k))
                    .child(
                        text(path)
                            .font(k.ty.small_medium)
                            .color(k.c.text_base)
                            .min_w(0.0)
                            .truncate()
                            .help_when_truncated(path),
                    ),
            );
            continue;
        }
        let (fill, color) = if line.starts_with("@@") {
            in_hunk = true;
            (k.alpha(k.c.text_accent, 0.08), k.c.text_accent)
        } else if line.starts_with('+') {
            (k.alpha(k.c.success.fg, 0.12), k.c.success.fg)
        } else if line.starts_with('-') {
            (k.alpha(k.c.danger.fg, 0.12), k.c.danger.fg)
        } else {
            (rune::Color::TRANSPARENT, k.c.text_base)
        };
        rows = rows.child(
            row().w_full().px(10.0).py(1.0).fill(fill).child(
                text(line)
                    .font(k.ty.mono)
                    .color(color)
                    .wrap()
                    .selectable(true),
            ),
        );
    }
    rows
}

fn paths(paths: &[String], k: &Kit) -> El {
    col()
        .w_full()
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(
            text(paths.join("\n"))
                .font(k.ty.mono)
                .color(k.c.text_base)
                .wrap(),
        )
        .scroll_bar(k)
}

fn prepare_restore(s: &mut Workspace, cp: &TurnCheckpoint) {
    let l = live_mut(s);
    if l.panels.overlay() != Some(Screen::Checkpoints) {
        return;
    }
    let Some(browser) = &l.commands.checkpoints else {
        return;
    };
    let Some(diff) = browser.restorable(l, cp) else {
        return;
    };
    let paths = browser.restore_paths(diff);
    let edits = browser.turn.as_ref().map(|turn| turn.edits.clone());
    let Some(route) = l.panels.route_id() else {
        return;
    };
    let confirm = Restore {
        route,
        checkpoint: cp.clone(),
        working_tree: diff.working_tree.clone(),
        paths,
        edits,
    };
    l.commands.checkpoints.as_mut().unwrap().restore = Some(confirm);
    l.panels.set_overlay(Some(Screen::RestoreCheckpoint));
}

pub(crate) fn confirmation(s: &Workspace, k: &Kit) -> El {
    let l = live(s);
    let Some(browser) = &l.commands.checkpoints else {
        return col();
    };
    let Some(restore) = browser.restore.as_ref() else {
        return col();
    };
    let confirm = restore.clone();
    let valid = l.panels.route_id() == Some(confirm.route)
        && browser
            .restorable(l, &confirm.checkpoint)
            .is_some_and(|d| d.working_tree == confirm.working_tree);
    col()
        .w_full()
        .gap(10.0)
        .child(
            text(&browser.scope.project)
                .font(k.ty.mono)
                .color(k.c.text_base)
                .wrap(),
        )
        .child(
            ui::caption(
                format!(
                    "{} · {}",
                    restore.checkpoint.prompt_excerpt,
                    restore
                        .checkpoint
                        .tree_oid
                        .chars()
                        .take(7)
                        .collect::<String>()
                ),
                k,
            )
            .wrap(),
        )
        .child(ui::divider(k))
        .child(paths(&restore.paths, k).max_h(210.0))
        .children((!valid).then(|| {
            ui::caption("Working tree changed — close and refresh to restore.", k)
                .color(k.c.danger.fg)
                .wrap()
        }))
        .child(
            row()
                .w_full()
                .justify_end()
                .gap(6.0)
                .child(
                    Button::new("Cancel")
                        .variant(ButtonVariant::GhostMuted)
                        .on_press(|s: &mut Workspace| live_mut(s).panels.set_overlay(None))
                        .build(k)
                        .key("cancel-checkpoint-restore"),
                )
                .child(
                    Button::new(if browser.turn.is_some() {
                        "Undo turn files"
                    } else {
                        "Restore files"
                    })
                    .variant(ButtonVariant::Contrast)
                    .disabled(!valid)
                    .on_press(move |s: &mut Workspace| {
                        let l = live_mut(s);
                        let Some(browser) = &l.commands.checkpoints else {
                            return;
                        };
                        if l.panels.modal() != Some(Screen::RestoreCheckpoint)
                            || l.panels.route_id() != Some(confirm.route)
                            || browser.restore.as_ref() != Some(&confirm)
                            || browser
                                .restorable(l, &confirm.checkpoint)
                                .is_none_or(|d| d.working_tree != confirm.working_tree)
                        {
                            return;
                        }
                        let task = browser.restore_task(
                            &confirm.checkpoint,
                            Some(confirm.working_tree.clone()),
                            Some(confirm.paths.clone()),
                            confirm.edits.clone(),
                        );
                        l.panels.set_overlay(None);
                        l.app.task(task);
                    })
                    .build(k)
                    .key("confirm-checkpoint-restore"),
                ),
        )
}
