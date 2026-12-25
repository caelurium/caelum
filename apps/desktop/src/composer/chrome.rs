//! The floating dock measures the editor card and its branch and execution controls together.
mod actions;
pub(super) use actions::edit;
mod menu;
mod projects;
mod targets;

use crate::{
    Workspace,
    live::{Live, live, live_mut},
    panels::Screen,
    ui,
};
use caelum_core::{application::Provider, remote::Checkout, templates::Target};
use rune::{El, Icon, TextEdit, Tx, col, icon, row, text};
use rune_kit::Kit;

#[derive(Clone, PartialEq, Eq)]
pub(crate) enum Draft {
    Home(u64),
    Session(usize),
    Boat(String, String),
}

impl Draft {
    pub(crate) fn scroll_state<'a>(&self, l: &'a Live) -> Option<&'a super::Editor> {
        match self {
            Self::Session(i) => l.composer.editors.get(*i),
            Self::Boat(_, thread) => Some(&l.composer.threads.get(thread)?.editor),
            Self::Home(_) => None,
        }
    }

    pub(crate) fn text<'a>(&self, l: &'a Live) -> Option<&'a TextEdit> {
        match self {
            Self::Session(i) => l.drafts.get(*i),
            Self::Boat(_, thread) => Some(&l.composer.threads.get(thread)?.text),
            Self::Home(_) => Some(&l.home.editor),
        }
    }

    pub(crate) fn text_mut<'a>(&self, l: &'a mut Live) -> Option<&'a mut TextEdit> {
        match self {
            Self::Session(i) => l.drafts.get_mut(*i),
            Self::Boat(_, thread) => Some(&mut l.composer.threads.get_mut(thread)?.text),
            Self::Home(_) => Some(&mut l.home.editor),
        }
    }

    fn launching(&self, l: &Live) -> bool {
        matches!(self, Self::Session(i) if l.app.sessions[*i].composer_draft())
    }

    pub(crate) fn current(l: &Live) -> Option<Self> {
        use caelum_core::application::FeedSession;
        if l.panels.screen == Screen::Home {
            return Some(Self::Home(l.app.home.generation()));
        }
        Some(match l.focused_session()? {
            FeedSession::Local(i) => Self::Session(i),
            FeedSession::Vm(link) => Self::Boat(link.checkout, link.thread),
        })
    }

    pub(crate) fn project<'a>(&self, l: &'a Live) -> Option<&'a str> {
        match self {
            Self::Home(_) => l.app.home.draft.project.as_deref(),
            Self::Session(i) => {
                (!l.app.sessions[*i].unbound).then_some(&l.app.sessions[*i].scope.project)
            }
            Self::Boat(id, _) => Some(&l.app.remote.saved.checkouts.get(id)?.source.project),
        }
    }

    fn checkout<'a>(&self, l: &'a Live) -> Option<&'a Checkout> {
        match self {
            Self::Boat(id, _) => l.app.remote.saved.checkouts.get(id),
            _ => l.app.native_checkout(self.project(l)?),
        }
    }

    pub(crate) fn provider(&self, l: &Live) -> Provider {
        match self {
            Self::Home(_) => l.app.home_provider(),
            Self::Session(i) => l.app.sessions[*i].scope.provider,
            Self::Boat(..) => Provider::Codex,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Project,
    Projects,
    SaveGroup,
    Branch,
    Target,
    Add,
    Templates,
    Permissions,
}

impl Kind {
    fn anchor(self) -> &'static str {
        match self {
            Self::Project => "composer-project",
            Self::Projects | Self::SaveGroup => "composer-projects",
            Self::Branch => "composer-branch",
            Self::Target => "composer-target",
            _ => "composer-add",
        }
    }

    fn expanded(self, l: &Live) -> bool {
        l.composer.menu.as_ref().is_some_and(|menu| {
            Draft::current(l).as_ref() == Some(&menu.owner) && menu.anchor(l) == self.anchor()
        })
    }

    fn label(self) -> &'static str {
        match self {
            Self::Project => "Primary project",
            Self::Projects => "Session projects",
            Self::SaveGroup => "Save as group",
            Self::Branch => "Branches & worktrees",
            Self::Target => "Execution target",
            Self::Add => "Add to prompt",
            Self::Templates => "Prompt templates",
            Self::Permissions => "Permissions",
        }
    }
}

pub(super) struct Menu {
    owner: Draft,
    kind: Kind,
    query: TextEdit,
    active: Option<String>,
    checkout: Option<String>,
}

impl Menu {
    fn anchor(&self, l: &Live) -> &'static str {
        if matches!(self.kind, Kind::Projects | Kind::SaveGroup)
            && projects::bindings(l, &self.owner).is_empty()
        {
            Kind::Add.anchor()
        } else {
            self.kind.anchor()
        }
    }
}

pub(crate) fn open_permissions(s: &mut Workspace) {
    open(s, Kind::Permissions);
}

fn open(s: &mut Workspace, kind: Kind) {
    let l = live_mut(s);
    if kind == Kind::Projects && l.panels.screen == Screen::Home && !crate::home::project_draft(l) {
        return;
    }
    let owner = Draft::current(l);
    if matches!(kind, Kind::Target | Kind::Branch)
        && let Some(draft) = &owner
        && draft
            .checkout(l)
            .is_some_and(|c| c.ssh_machine_id().is_some())
        && let Some(project) = draft.project(l)
        && crate::remote::native::project_ready(l, project)
    {
        l.app.task(caelum_core::application::Task::Worktrees {
            project: project.into(),
            directory: String::new(),
        });
    }
    l.composer.menu = owner.map(|owner| Menu {
        owner,
        kind,
        query: TextEdit::default(),
        active: None,
        checkout: None,
    });
}

fn close(s: &mut Workspace) {
    let l = live_mut(s);
    l.composer.menu = None;
    l.focus();
}

pub(super) fn sync(l: &mut Live) -> bool {
    if l.composer.menu.as_ref().is_some_and(|menu| {
        l.base_obscured() || l.models.is_open() || Some(&menu.owner) != Draft::current(l).as_ref()
    }) {
        l.composer.menu = None;
        return true;
    }
    false
}

pub(crate) fn template_target(l: &Live) -> Option<Target> {
    let Menu {
        owner: draft,
        kind: Kind::Templates,
        ..
    } = l.composer.menu.as_ref()?
    else {
        return None;
    };
    match draft {
        Draft::Boat(id, _) => Some(Target::Boat(id.clone())),
        _ => Some(Target::Checkout(draft.project(l)?.into())),
    }
}

type Press = Box<dyn Fn(&mut Workspace, &mut Tx)>;

struct Item {
    key: String,
    name: String,
    detail: String,
    compact: bool,
    selected: bool,
    enabled: bool,
    press: Press,
}

impl Item {
    fn new(
        key: impl Into<String>,
        name: impl Into<String>,
        detail: impl Into<String>,
        press: impl Fn(&mut Workspace, &mut Tx) + 'static,
    ) -> Self {
        Self {
            key: key.into(),
            name: name.into(),
            detail: detail.into(),
            compact: false,
            selected: false,
            enabled: true,
            press: Box::new(press),
        }
    }
    fn current(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }
    fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }
    fn compact(mut self, compact: bool) -> Self {
        self.compact = compact;
        self
    }
    fn height(&self) -> f32 {
        if self.compact { 32. } else { 46. }
    }
    fn view(&self, active: Option<&str>, k: &Kit) -> El {
        let choice = if self.compact {
            ui::choice(&self.name, "", self.selected, k)
                .min_h(32.)
                .py(0.)
                .description(&self.detail)
                .help(&self.detail)
        } else {
            ui::choice(&self.name, &self.detail, self.selected, k)
        };
        let choice = if let Some(key) = active {
            choice.fill(if key == self.key {
                k.c.hover
            } else {
                rune::Color::TRANSPARENT
            })
        } else {
            choice
        };
        choice
            .h(self.height())
            .focus_selected(self.selected)
            .opacity(if self.enabled { 1. } else { 0.55 })
            .disabled(!self.enabled)
            .focusable(self.enabled)
    }

    fn activate(&self, s: &mut Workspace, tx: &mut Tx, owner: &Draft, kind: Kind) {
        let l = live(s);
        if self.enabled
            && Draft::current(l).as_ref() == Some(owner)
            && l.composer
                .menu
                .as_ref()
                .is_some_and(|m| m.kind == kind && &m.owner == owner)
        {
            close(s);
            (self.press)(s, tx);
        }
    }
}

fn target_button(l: &Live, kind: Kind, glyph: &'static Icon, value: &str, k: &Kit) -> El {
    let expanded = kind.expanded(l);
    let control = row()
        .min_w(0.)
        .max_w(158.)
        .shrink()
        .gap(5.)
        .center_y()
        .child(
            icon(glyph, 14.)
                .color(k.c.icon_muted)
                .group_color(k.c.icon_base)
                .a11y_hidden(),
        )
        .child(
            text(value)
                .font(k.ty.small_medium)
                .color(k.c.text_muted)
                .group_color(k.c.text_base)
                .min_w(0.)
                .shrink()
                .truncate_middle(),
        );
    ui::composer_control(control, expanded, k)
        .expanded(expanded)
        .role("button")
        .label(kind.label())
        .a11y_value(value)
        .help(format!("{}: {value}", kind.label()))
        .focusable(true)
        .focus_ring(1.5, 0., k.c.border_focus)
        .key(kind.anchor())
        .on_press(move |s: &mut Workspace| open(s, kind))
}

fn target_chip(l: &Live, draft: &Draft, k: &Kit) -> Option<El> {
    if let Some(pending) = &l.remote.ssh_switch {
        let label = format!("Opening {}…", pending.name());
        return Some(
            target_button(l, Kind::Target, &ui::SERVER, &label, k)
                .label("Cancel target switch")
                .help(format!("{label} Click to cancel"))
                .on_press(crate::remote::ssh_target::cancel),
        );
    }
    let checkout = draft.checkout(l);
    let switching = draft.project(l).is_some_and(|project| {
        l.app
            .services
            .busy(&caelum_core::application::Task::SwitchBranch {
                project: project.into(),
                branch: String::new(),
            })
    });
    let value = if switching {
        "Switching…".to_owned()
    } else if let Some(remote) = checkout {
        let kind = if remote.ssh_machine_id().is_some() {
            "SSH"
        } else {
            "VM"
        };
        format!("{kind} · {}", remote.title())
    } else {
        "Local".to_owned()
    };
    let glyph = if checkout.is_some() {
        &ui::SERVER
    } else {
        &ui::COMPUTER
    };
    let target = target_button(l, Kind::Target, glyph, &value, k);
    let count = projects::bindings(l, draft).len();
    let project = || {
        draft.project(l).map_or("No project", |path| {
            crate::checkouts::project_name(&l.app, l.app.session_group(path))
        })
    };
    let projects = || {
        target_button(
            l,
            Kind::Projects,
            &ui::FOLDER,
            &format!("{} +{count}", project()),
            k,
        )
        .help("Manage session projects and saved groups")
    };
    if draft.launching(l) {
        let branch = draft.project(l).map(|_| {
            let name = targets::branch(l, draft).unwrap_or("Branch");
            target_button(l, Kind::Branch, &ui::BRANCH, name, k)
        });
        return Some(
            row()
                .w_full()
                .min_w(0.)
                .gap(4.)
                .center_y()
                .child(if count > 0 {
                    projects()
                } else {
                    target_button(l, Kind::Project, &ui::FOLDER, project(), k)
                })
                .child(target)
                .children(branch),
        );
    }
    let mut context = match draft {
        _ if switching => return Some(target),
        Draft::Session(i) => {
            let location = crate::checkouts::session_location(l, &l.app.sessions[*i]);
            match checkout {
                Some(remote) if remote.ssh_machine_id().is_some() => format!("SSH · {location}"),
                Some(_) => location,
                None => format!("Local machine\n{location}"),
            }
        }
        Draft::Boat(..) => crate::checkouts::vm_location(&l.app, checkout?),
        Draft::Home(_) => value,
    };
    if let Some(branch) = targets::branch(l, draft) {
        context.push_str(" · ");
        context.push_str(branch);
    }
    let target = target
        .a11y_value(&context)
        .help(format!("{context}\nChoose a machine, branch or worktree"));
    Some(if count > 0 {
        row()
            .min_w(0.)
            .shrink()
            .center_y()
            .gap(4.)
            .child(projects())
            .child(target)
    } else {
        target
    })
}

pub(crate) fn toolbar(s: &Workspace, k: &Kit, actions: El, status: Option<El>) -> El {
    let l = live(s);
    let inline_target = Draft::current(l)
        .filter(|draft| !draft.launching(l))
        .and_then(|draft| target_chip(l, &draft, k));
    let adding = Kind::Add.expanded(l);
    let add = crate::quiet_button(&crate::PLUS, "Add to prompt")
        .on_press(|s: &mut Workspace| open(s, Kind::Add))
        .build(k)
        .w(32.)
        .expanded(adding)
        .key(Kind::Add.anchor());
    let tools = row()
        .min_w(0.)
        .shrink()
        .center_y()
        .gap(4.)
        .child(ui::composer_control(add, adding, k))
        .children(super::voice::trigger(l, k))
        .children(crate::models::agent_trigger(s, k))
        .children(inline_target);
    let submit = row()
        .min_w(0.)
        .shrink()
        .center_y()
        .justify_end()
        .gap(6.)
        .child(crate::models::pill(s, k, status))
        .child(
            row()
                .key("composer-submit-actions")
                .center_y()
                .child(actions),
        );
    // The spacer has a gap on each side: leave 6pt total before wrapping the groups.
    let controls = row()
        .key("composer-controls")
        .w_full()
        .min_w(0.)
        .flex_wrap()
        .gaps(4., 3.)
        .center_y()
        .justify_end()
        .child(tools)
        .child(rune::el().grow(1.).min_w(0.))
        .child(submit);
    match super::voice::review(l, k) {
        Some(note) => col().w_full().gap(4.).child(note).child(controls),
        None => controls,
    }
}

pub(crate) fn dock(
    s: &Workspace,
    k: &Kit,
    card: El,
    padding: Option<f32>,
    layers: &mut Vec<El>,
) -> El {
    let l = live(s);
    let Some(draft) = Draft::current(l) else {
        return card;
    };
    let branch_error = draft
        .project(l)
        .map(|project| caelum_core::application::Task::SwitchBranch {
            project: project.into(),
            branch: String::new(),
        })
        .as_ref()
        .and_then(|task| l.app.services.error(task));
    menu::popup(s, k, &draft, layers);
    let stack = col()
        .w_full()
        .min_w(0.)
        .gap(6.)
        .child(card)
        .children(if draft.launching(l) {
            target_chip(l, &draft, k)
        } else {
            None
        })
        .children(branch_error.map(|error| {
            ui::caption(error, k)
                .color(k.c.danger.fg)
                .wrap()
                .px(4.)
                .key("composer-branch-error")
        }));
    if let Some(p) = padding {
        stack.max_w(crate::theme::READING_WIDTH).px(p).pb(18.)
    } else {
        stack
    }
}
