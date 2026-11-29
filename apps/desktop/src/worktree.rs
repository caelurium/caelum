//! A creation form owns its checkout and provider across navigation and async reads.
use crate::context::EditMenu;
use crate::{
    Workspace,
    live::{Live, live, live_mut},
    panels::Screen,
    select::Select,
    ui,
};
use caelum_core::application::{
    Event, Provider, Reply, Task, TaskReply, Workspace as Application, WorktreeDestination,
};
use rune::{El, Key, TextEdit, col, row, text};
use rune_kit::{ButtonVariant, Kit, ScrollBar, SelectAppearance};

pub struct Form {
    project: String,
    provider: Provider,
    destination: Destination,
    branch: TextEdit,
    search: TextEdit,
    menu: bool,
    phase: Phase,
}

#[derive(Clone, Copy)]
enum Destination {
    Session,
    Secondary(usize),
    Home(u64),
}

impl Destination {
    fn navigation(l: &Live) -> Self {
        if l.panels.screen == Screen::Home {
            Self::Home(l.app.home.generation())
        } else {
            Self::Session
        }
    }
}

enum Phase {
    Loading,
    Editing {
        base: String,
        failure: Option<String>,
    },
    Submitted(u64, Create),
    Created {
        base: String,
    },
}

struct Create {
    base: String,
    branch: String,
    directory: String,
}

impl Create {
    fn task(&self, project: &str) -> Task {
        Task::CreateWorktree {
            project: project.into(),
            branch: self.branch.clone(),
            base: self.base.clone(),
            directory: self.directory.clone(),
        }
    }
}

pub struct RenameForm {
    project: String,
    path: String,
    name: TextEdit,
}

impl Form {
    pub fn sync(&mut self, app: &Application) -> bool {
        match &self.phase {
            Phase::Submitted(_, create) if !app.services.busy(&create.task(&self.project)) => {
                self.phase = match app.services.error(&create.task(&self.project)) {
                    Some(error) => Phase::Editing {
                        base: create.base.clone(),
                        failure: Some(error.to_owned()),
                    },
                    None => Phase::Created {
                        base: create.base.clone(),
                    },
                };
                return true;
            }
            Phase::Loading => {}
            _ => return false,
        }
        let Some(listing) = app
            .services
            .checkouts
            .get(&self.project)
            .and_then(|c| c.worktrees.as_ref())
        else {
            return false;
        };
        self.phase = Phase::Editing {
            base: listing.default_base.clone(),
            failure: None,
        };
        self.branch
            .replace_text(caelum_core::worktrees::suggested_branch(listing));
        self.branch.set_selection(0, self.branch.text.len());
        self.branch.focused = true;
        true
    }

    fn create(&self, app: &Application) -> Option<Create> {
        let Phase::Editing { base, .. } = &self.phase else {
            return None;
        };
        Some(Create {
            branch: self.branch.text.trim().into(),
            base: base.clone(),
            directory: app.preferences.worktree_directory.clone(),
        })
    }

    fn base(&self) -> Option<&str> {
        match &self.phase {
            Phase::Editing { base, .. } | Phase::Created { base } => Some(base),
            Phase::Submitted(_, create) => Some(&create.base),
            Phase::Loading => None,
        }
    }
}

pub fn open(s: &mut Workspace, project: String, provider: Provider) {
    start(s, project, provider, None, Destination::navigation(live(s)))
}

pub(crate) fn open_from(
    s: &mut Workspace,
    project: String,
    provider: Provider,
    base: Option<&str>,
) {
    let l = live(s);
    let destination = if l.panels.screen == Screen::Conversation
        && let Some(i) = crate::split::composer_target(l).filter(|i| Some(*i) != l.app.selected)
    {
        Destination::Secondary(i)
    } else {
        Destination::navigation(l)
    };
    start(s, project, provider, base, destination);
}

fn start(
    s: &mut Workspace,
    project: String,
    provider: Provider,
    base: Option<&str>,
    destination: Destination,
) {
    let l = live_mut(s);
    let mut form = Form {
        project: project.clone(),
        provider,
        destination,
        branch: TextEdit::new(""),
        search: TextEdit::new(""),
        menu: false,
        phase: Phase::Loading,
    };
    form.sync(&l.app);
    if let (Some(selected), Phase::Editing { base, .. }) = (base, &mut form.phase) {
        *base = selected.into();
    }
    l.app.refresh_project_config(&project);
    l.app.task(Task::Worktrees {
        project,
        directory: l.app.preferences.worktree_directory.clone(),
    });
    l.panels.open_worktree(form);
}

pub fn rename_control(
    s: &Workspace,
    k: &Kit,
    project: String,
    path: &str,
    current_name: &str,
) -> El {
    let editing = is_renaming(s, path);
    if !editing {
        let path = path.to_owned();
        let current_name = current_name.to_owned();
        let key = crate::code_view::source_key(&path, "rename-worktree");
        return ui::Button::new("Rename")
            .variant(ButtonVariant::GhostMuted)
            .on_press(move |s: &mut Workspace| {
                begin_rename(s, project.clone(), path.clone(), current_name.clone());
            })
            .build(k)
            .key(key);
    }

    let form = live(s).panels.rename_worktree.as_ref().unwrap();
    let name_key = crate::code_view::source_key(&form.path, "rename-worktree-name");
    let save_key = crate::code_view::source_key(&form.path, "save-worktree-name");
    let cancel_key = crate::code_view::source_key(&form.path, "cancel-worktree-name");
    let task = Task::RenameWorktree {
        project: form.project.clone(),
        path: form.path.clone(),
        name: form.name.text.trim().to_owned(),
        directory: live(s).app.preferences.worktree_directory.clone(),
    };
    let busy = live(s).app.services.busy(&task);
    row()
        .w_full()
        .gap(6.0)
        .center_y()
        .child(
            ui::field(&form.name, "Worktree name", "A short descriptive name", k)
                .key(name_key)
                .grow(1.0)
                .on_edit(|s: &mut Workspace| {
                    &mut live_mut(s).panels.rename_worktree.as_mut().unwrap().name
                })
                .on_input_key(|s: &mut Workspace, ev, _| {
                    if ev.key != Key::Enter {
                        return false;
                    }
                    submit_rename(s);
                    true
                }),
        )
        .child(
            ui::Button::new(if busy { "Saving…" } else { "Save" })
                .variant(ButtonVariant::Contrast)
                .disabled(busy || task_name_empty(&task))
                .on_press(submit_rename)
                .build(k)
                .key(save_key),
        )
        .child(
            ui::Button::new("Cancel")
                .variant(ButtonVariant::GhostMuted)
                .on_press(|s: &mut Workspace| live_mut(s).panels.rename_worktree = None)
                .build(k)
                .key(cancel_key),
        )
}

pub fn begin_rename(s: &mut Workspace, project: String, path: String, current_name: String) {
    let mut name = TextEdit::new(current_name);
    name.focused = true;
    live_mut(s).panels.rename_worktree = Some(RenameForm {
        project,
        path,
        name,
    });
}

pub fn is_renaming(s: &Workspace, path: &str) -> bool {
    live(s)
        .panels
        .rename_worktree
        .as_ref()
        .is_some_and(|form| form.path == path)
}

fn task_name_empty(task: &Task) -> bool {
    matches!(task, Task::RenameWorktree { name, .. } if name.is_empty())
}

fn submit_rename(s: &mut Workspace) {
    let l = live_mut(s);
    let Some(form) = &l.panels.rename_worktree else {
        return;
    };
    let task = Task::RenameWorktree {
        project: form.project.clone(),
        path: form.path.clone(),
        name: form.name.text.trim().to_owned(),
        directory: l.app.preferences.worktree_directory.clone(),
    };
    if task_name_empty(&task) || l.app.services.busy(&task) {
        return;
    }
    l.app.task(task);
    l.panels.rename_worktree = None;
}

fn submit(s: &mut Workspace) {
    let l = live_mut(s);
    let Some(form) = l.panels.worktree_mut() else {
        return;
    };
    let Some(create) = form.create(&l.app) else {
        return;
    };
    let task = create.task(&form.project);
    if form.branch.text.trim().is_empty() || l.app.services.busy(&task) {
        return;
    }
    let destination = match form.destination {
        Destination::Home(g) => WorktreeDestination::Home(g),
        Destination::Secondary(_) => WorktreeDestination::Background(form.provider),
        Destination::Session => WorktreeDestination::Session(form.provider),
    };
    let Some(request) = l.app.create_worktree(task, destination) else {
        return;
    };
    form.phase = Phase::Submitted(request, create);
    if !matches!(form.destination, Destination::Home(_)) {
        l.panels.screen = Screen::Conversation;
    }
}

impl Form {
    pub(super) fn selected_home_checkout(&self) -> bool {
        matches!(self.destination, Destination::Home(_))
            && matches!(self.phase, Phase::Created { .. })
    }
}

pub(super) struct NewSecondary {
    index: usize,
    path: String,
}

impl NewSecondary {
    pub(super) fn capture(l: &crate::live::Live, event: &Event) -> Option<Self> {
        let Event::Completed(id, Ok(Reply::Task(TaskReply::Worktree(tree)))) = event else {
            return None;
        };
        let form = l.panels.worktree()?;
        let (Destination::Secondary(owner), Phase::Submitted(request, _)) =
            (form.destination, &form.phase)
        else {
            return None;
        };
        (*id == *request && crate::split::composer_target(l) == Some(owner)).then(|| Self {
            index: l.app.sessions.len(),
            path: tree.project.path.clone(),
        })
    }

    pub(super) fn reveal(self, l: &mut crate::live::Live) {
        if l.app
            .sessions
            .get(self.index)
            .is_some_and(|s| s.scope.project == self.path)
        {
            l.split.push_pane(
                crate::split::SecondaryPane::Session(self.index),
                l.split.orientation,
            );
            l.app.focus_project_context(&self.path);
            l.panels.set_overlay(None);
            l.focus();
        }
    }
}

pub fn view(s: &Workspace, k: &Kit, layers: &mut Vec<El>) -> El {
    let l = live(s);
    let Some(form) = l.panels.worktree() else {
        return col();
    };
    let task = form.create(&l.app).map(|create| create.task(&form.project));
    let busy = matches!(form.phase, Phase::Submitted(..))
        || task.as_ref().is_some_and(|task| l.app.services.busy(task));
    let editable = task.is_some() && !busy;
    let refresh = Task::Worktrees {
        project: form.project.clone(),
        directory: l.app.preferences.worktree_directory.clone(),
    };
    let listing = l
        .app
        .services
        .checkouts
        .get(&form.project)
        .and_then(|c| c.worktrees.as_ref());
    let mut fields = col().w_full().gap(10.0).child(ui::caption(
        format!(
            "{} · {}",
            form.project.rsplit('/').next().unwrap_or(&form.project),
            ui::provider_name(form.provider)
        ),
        k,
    ));
    let error = match &form.phase {
        Phase::Editing { failure, .. } => failure.as_deref(),
        _ => None,
    };
    if let Some(error) = error.or_else(|| l.app.services.error(&refresh)) {
        fields = fields.child(ui::notice("Couldn't create worktree", error, k));
    }
    if let Some(listing) = listing {
        let query = form.search.text.to_lowercase();
        let mut branches = listing.branches.clone();
        if !branches.contains(&listing.default_base) {
            branches.insert(0, listing.default_base.clone());
        }
        branches.retain(|b| b.to_lowercase().contains(&query));
        let picker = Select::new("worktree-base", &branches)
            .label("Start from")
            .current(form.base())
            .appearance(SelectAppearance::Field)
            .width(360.0)
            .disabled(!editable)
            .open(form.menu)
            .on_toggle(|s: &mut Workspace| {
                let Some(f) = live_mut(s).panels.worktree_mut() else {
                    return;
                };
                f.menu = !f.menu;
                f.search.clear();
                f.search.focused = f.menu;
            })
            .on_close(|s: &mut Workspace| {
                let Some(f) = live_mut(s).panels.worktree_mut() else {
                    return;
                };
                f.menu = false;
                f.search.focused = false;
            })
            .on_choose(|s: &mut Workspace, value, _| {
                let Some(f) = live_mut(s).panels.worktree_mut() else {
                    return;
                };
                if let Phase::Editing { base, .. } = &mut f.phase {
                    *base = value.into();
                }
                f.menu = false;
                f.search.focused = false;
            })
            .search(
                ui::field(&form.search, "Find base branch", "Search branches…", k)
                    .edit_menu("worktree-base-search", |s| {
                        Some(&mut live_mut(s).panels.worktree_mut()?.search)
                    }),
            )
            .build(k, layers)
            .w_full();
        fields = fields
            .child(ui::caption("New branch", k))
            .child(
                ui::field(&form.branch, "New branch", "work/my-change", k)
                    .disabled(!editable)
                    .edit_menu("worktree-branch", |s| {
                        Some(&mut live_mut(s).panels.worktree_mut()?.branch)
                    })
                    .on_input_key(|s: &mut Workspace, ev, _| {
                        if ev.key != Key::Enter {
                            return false;
                        }
                        submit(s);
                        true
                    }),
            )
            .child(ui::caption("Start from", k))
            .child(picker)
            .child(ui::caption("Location", k))
            .child(
                text(
                    caelum_core::worktrees::destination_preview(listing, &form.branch.text)
                        .to_string_lossy(),
                )
                .font(k.ty.mono)
                .color(k.c.text_muted)
                .wrap()
                .selectable(true)
                .key("worktree-location"),
            );
        if let Some(cfg) = l
            .app
            .project_config(&form.project)
            .filter(|c| !c.worktree.setup.is_empty())
        {
            let trusted = l.app.is_worktree_setup_trusted(&form.project);
            let mut setup = col()
                .w_full()
                .gap(4.0)
                .padding(10.0)
                .radius(8.0)
                .fill(k.c.layer_01)
                .border(1.0, k.c.border_base)
                .child(
                    row()
                        .w_full()
                        .center_y()
                        .justify_between()
                        .child(
                            text("Worktree setup (.caelum/config.toml)")
                                .font(k.ty.small_medium)
                                .color(k.c.text_base),
                        )
                        .child(
                            text(if trusted {
                                "Trusted · auto-runs"
                            } else {
                                "Prompts before running"
                            })
                            .font(k.ty.small)
                            .color(if trusted {
                                k.c.success.fg
                            } else {
                                k.c.text_muted
                            }),
                        ),
                );
            for cmd in &cfg.worktree.setup {
                setup = setup.child(
                    text(format!("$ {cmd}"))
                        .font(k.ty.mono)
                        .color(k.c.text_muted)
                        .wrap(),
                );
            }
            fields = fields.child(setup.key("worktree-setup-preview"));
        }
    } else if l.app.services.busy(&refresh) {
        fields = fields.child(ui::skeleton("Loading branches", 3, k));
    } else {
        fields = fields
            .child(ui::caption(
                "Choose a Git repository with at least one commit.",
                k,
            ))
            .child(
                ui::Button::new("Reload branches")
                    .on_press(move |s: &mut Workspace| live_mut(s).app.task(refresh.clone()))
                    .build(k),
            );
    }
    if matches!(form.phase, Phase::Created { .. }) {
        fields = fields.child(ui::caption(
            "Worktree created. It's available in the sidebar worktree list.",
            k,
        ));
    }
    col()
        .w_full()
        .h_full()
        .min_h(0.0)
        .gap(14.0)
        .child(
            col()
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(rune::ScrollSpec {
                    stick_bottom: false,
                })
                .child(fields)
                .scroll_bar(k),
        )
        .child(ui::divider(k))
        .child(
            row()
                .w_full()
                .gap(8.0)
                .center_y()
                .child(rune::el().grow(1.0))
                .child(
                    ui::Button::new("Cancel")
                        .variant(ButtonVariant::GhostMuted)
                        .on_press(|s: &mut Workspace| live_mut(s).panels.set_overlay(None))
                        .build(k),
                )
                .child(
                    ui::Button::new(if busy {
                        "Creating…"
                    } else {
                        "Create worktree"
                    })
                    .variant(ButtonVariant::Contrast)
                    .disabled(!editable || form.branch.text.trim().is_empty())
                    .on_press(submit)
                    .build(k)
                    .key("create-worktree"),
                ),
        )
}

pub(crate) fn setup_banner(s: &Workspace, k: &Kit, project: &str) -> Option<El> {
    let pending = live(s).app.pending_worktree_setup(project)?;
    let worktree_trust = pending.worktree.clone();
    let worktree_once = pending.worktree.clone();
    let worktree_dismiss = pending.worktree.clone();
    let commands = pending.commands.join(" && ");
    Some(
        col()
            .key("worktree-setup-banner")
            .w_full()
            .gap(6.0)
            .padding(10.0)
            .radius(8.0)
            .fill(k.c.layer_01)
            .border(1.0, k.c.border_strong)
            .child(
                row()
                    .w_full()
                    .center_y()
                    .justify_between()
                    .gap(8.0)
                    .child(
                        text("Run worktree setup commands from .caelum/config.toml?")
                            .font(k.ty.small_medium)
                            .color(k.c.text_base)
                            .grow(1.0)
                            .min_w(0.0)
                            .truncate(),
                    )
                    .child(
                        row()
                            .center_y()
                            .gap(6.0)
                            .child(
                                ui::Button::new("Trust & Run")
                                    .variant(ButtonVariant::Contrast)
                                    .on_press(move |s: &mut Workspace| {
                                        if live_mut(s)
                                            .app
                                            .run_pending_worktree_setup(&worktree_trust, true)
                                        {
                                            crate::runner::open_for(s, worktree_trust.clone());
                                        }
                                    })
                                    .build(k)
                                    .key("worktree-setup-trust-run"),
                            )
                            .child(
                                ui::Button::new("Run once")
                                    .variant(ButtonVariant::Outline)
                                    .on_press(move |s: &mut Workspace| {
                                        if live_mut(s)
                                            .app
                                            .run_pending_worktree_setup(&worktree_once, false)
                                        {
                                            crate::runner::open_for(s, worktree_once.clone());
                                        }
                                    })
                                    .build(k)
                                    .key("worktree-setup-run-once"),
                            )
                            .child(
                                ui::Button::new("Dismiss")
                                    .variant(ButtonVariant::GhostMuted)
                                    .on_press(move |s: &mut Workspace| {
                                        live_mut(s)
                                            .app
                                            .dismiss_pending_worktree_setup(&worktree_dismiss);
                                    })
                                    .build(k)
                                    .key("worktree-setup-dismiss"),
                            ),
                    ),
            )
            .child(
                text(format!("$ {commands}"))
                    .font(k.ty.mono)
                    .color(k.c.text_muted)
                    .truncate()
                    .w_full(),
            ),
    )
}
