//! The floating dock measures the editor card and its branch and execution controls together.
mod actions;
mod targets;

use crate::{
    Workspace,
    live::{Live, live, live_mut},
    panels::Screen,
    ui,
};
use caelum_core::{application::Provider, remote::Checkout, templates::Target};
use rune::{El, Icon, ScrollSpec, Tx, col, el, icon, row, text};
use rune_kit::{Kit, Placement, ScrollBar};
use std::rc::Rc;

#[derive(Clone, PartialEq, Eq)]
enum Draft {
    Home(u64),
    Session(usize),
    Boat(String, String),
}

impl Draft {
    fn current(l: &Live) -> Option<Self> {
        match l.panels.screen {
            Screen::Home => Some(Self::Home(l.app.home.generation())),
            Screen::Remote => {
                let id = l.app.remote.saved.selected.as_ref()?;
                Some(Self::Boat(
                    id.clone(),
                    l.app
                        .remote
                        .saved
                        .checkouts
                        .get(id)?
                        .thread
                        .editor_key(id)
                        .into(),
                ))
            }
            _ => crate::split::composer_target(l).map(Self::Session),
        }
    }

    fn project<'a>(&self, l: &'a Live) -> Option<&'a str> {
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

    fn provider(&self, l: &Live) -> Provider {
        match self {
            Self::Home(_) => l.app.home_provider(),
            Self::Session(i) => l.app.sessions[*i].scope.provider,
            Self::Boat(..) => Provider::Codex,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Target,
    Branch,
    Add,
    Templates,
    Permissions,
}

impl Kind {
    fn anchor(self) -> &'static str {
        match self {
            Self::Target => "composer-target",
            Self::Branch => "composer-branch",
            _ => "composer-add",
        }
    }
    fn label(self) -> &'static str {
        match self {
            Self::Target => "Execution target",
            Self::Branch => "Git branch",
            Self::Add => "Add to prompt",
            Self::Templates => "Prompt templates",
            Self::Permissions => "Permissions",
        }
    }
    fn placement(self) -> Placement {
        match self {
            Self::Target => Placement::TopEnd,
            _ => Placement::TopStart,
        }
    }
}

pub(super) struct Menu(Draft, Kind);

fn open(s: &mut Workspace, kind: Kind) {
    let l = live_mut(s);
    l.composer.menu = Draft::current(l).map(|o| Menu(o, kind));
    l.menu = None;
}

fn close(s: &mut Workspace) {
    let l = live_mut(s);
    l.composer.menu = None;
    l.focus();
}

pub(super) fn sync(l: &mut Live) -> bool {
    if l.composer.menu.as_ref().is_some_and(|Menu(d, _)| {
        l.base_obscured() || l.models.is_open() || Some(d) != Draft::current(l).as_ref()
    }) {
        l.composer.menu = None;
        return true;
    }
    false
}

pub(crate) fn template_target(l: &Live) -> Option<Target> {
    let Menu(draft, Kind::Templates) = l.composer.menu.as_ref()? else {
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
}

fn popup(s: &Workspace, k: &Kit, draft: &Draft, layers: &mut Vec<El>) {
    let Some(Menu(owner, kind)) = &live(s).composer.menu else {
        return;
    };
    if owner != draft {
        return;
    }
    let kind = *kind;
    let list = match kind {
        Kind::Target => targets::target(s, draft),
        Kind::Branch => targets::branches(s, draft),
        Kind::Add | Kind::Templates | Kind::Permissions => actions::items(s, draft, kind),
    };
    let count = list.len();
    let list = Rc::new(list);
    let keys = list.clone();
    let kit = k.clone();
    let target = owner.clone();
    let rows = col()
        .w_full()
        .growth(rune::GrowthSpec::default())
        .focus_group()
        .role("list")
        .virtual_rows(
            count,
            46.,
            move |_: &Workspace, i| keys[i].key.clone().into(),
            move |_: &Workspace, i| {
                let item = &list[i];
                let actions = list.clone();
                let draft = target.clone();
                ui::choice(&item.name, &item.detail, item.selected, &kit)
                    .h(46.)
                    .disabled(!item.enabled)
                    .focusable(item.enabled)
                    .on_press_tx(move |s: &mut Workspace, tx| {
                        if Draft::current(live(s)).as_ref() == Some(&draft)
                            && live(s).composer.menu.as_ref().is_some_and(|m| m.1 == kind)
                        {
                            close(s);
                            (actions[i].press)(s, tx);
                        }
                    })
            },
        );
    let anchor = kind.anchor();
    let window = rune::memo::window_layout("shell").unwrap_or([0., 0., 800., 620.]);
    let room = rune::memo::window_layout(anchor).map_or(300., |r| {
        (r[1] - window[1]).max(window[1] + window[3] - r[1] - r[3])
    });
    let height = (count as f32 * 46.).min((room - 62.).clamp(46., 276.));
    let body = col()
        .w((window[2] - 16.).clamp(1., 308.))
        .gap(4.)
        .child(ui::popup_header(kind.label(), None, None, k))
        .child(if count == 0 {
            let message = if kind == Kind::Templates {
                match &live(s).app.templates {
                    caelum_core::templates::Catalog::Loading { .. } => "Loading templates…",
                    caelum_core::templates::Catalog::Failed { error, .. } => error,
                    _ => "No prompt templates available.",
                }
            } else {
                "No choices available."
            };
            ui::caption(message, k).padding(8.)
        } else {
            col()
                .w_full()
                .h(height)
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .child(rows)
                .scroll_bar(k)
        });
    ui::popup(
        "composer-context-menu",
        anchor,
        body,
        kind.placement(),
        close,
        k,
        layers,
    );
}

fn chip(kind: Kind, glyph: &'static Icon, value: &str, k: &Kit) -> El {
    let w = (rune::text::measure(value, &[], k.ty.small_medium, None).0 + 36.).clamp(42., 158.);
    k.interactive(
        row()
            .w(w)
            .min_w(0.)
            .shrink()
            .h(28.)
            .px(8.)
            .gap(5.)
            .center_y()
            .radius(6.)
            .fill(rune::Color::TRANSPARENT)
            .child(icon(glyph, 13.).color(k.c.icon_muted).a11y_hidden())
            .child(
                text(value)
                    .font(k.ty.small_medium)
                    .color(k.c.text_muted)
                    .min_w(0.)
                    .truncate(),
            ),
    )
    .role("button")
    .label(kind.label())
    .a11y_value(value)
    .help(format!("{}: {value}", kind.label()))
    .focusable(true)
    .focus_ring(1.5, 0., k.c.border_focus)
    .key(kind.anchor())
    .on_press(move |s| open(s, kind))
}

pub(crate) fn toolbar(s: &Workspace, k: &Kit, actions: El) -> El {
    let width = rune::memo::window_layout("composer-controls").map_or(600., |r| r[2]);
    let actions_width = rune::memo::window_layout("composer-submit-actions").map_or(72., |r| r[2]);
    let tools = row()
        .min_w(0.)
        .center_y()
        .gap(4.)
        .child(
            crate::quiet_button(&crate::PLUS, "Add to prompt")
                .on_press(|s| open(s, Kind::Add))
                .build(k)
                .size(32., 32.)
                .radius(16.)
                .key("composer-add"),
        )
        .child(crate::models::agent_trigger(s, k));
    let submit = row()
        .min_w(0.)
        .shrink()
        .center_y()
        .justify_end()
        .gap(6.)
        .child(crate::models::pill(s, k))
        .child(
            row()
                .key("composer-submit-actions")
                .center_y()
                .child(actions),
        );
    if width < actions_width + 250. {
        col().gap(4.).child(tools).child(submit.w_full())
    } else {
        row()
            .center_y()
            .gap(6.)
            .child(tools)
            .child(el().grow(1.).min_w(0.))
            .child(submit)
    }
    .key("composer-controls")
    .w_full()
    .min_w(0.)
}

pub(crate) fn dock(
    s: &Workspace,
    k: &Kit,
    card: El,
    padding: Option<f32>,
    status: Option<El>,
    layers: &mut Vec<El>,
) -> El {
    let l = live(s);
    let Some(draft) = Draft::current(l) else {
        return card;
    };
    let vm = draft.checkout(l);
    let branch_project = draft.project(l);
    let switch_task = branch_project.map(|project| caelum_core::application::Task::SwitchBranch {
        project: project.into(),
        branch: String::new(),
    });
    let switching_branch = switch_task
        .as_ref()
        .is_some_and(|task| l.app.services.busy(task));
    let branch_error = switch_task
        .as_ref()
        .and_then(|task| l.app.services.error(task));
    let left = row()
        .min_w(0.)
        .shrink()
        .center_y()
        .gap(5.)
        .children(branch_project.map(|_| {
            chip(
                Kind::Branch,
                &ui::BRANCH,
                if switching_branch {
                    "Switching…"
                } else {
                    targets::branch(l, &draft).unwrap_or("No branch")
                },
                k,
            )
        }));
    let right = row()
        .min_w(0.)
        .shrink()
        .center_y()
        .justify_end()
        .gap(5.)
        .child(chip(
            Kind::Target,
            if vm.is_some() {
                &ui::SERVER
            } else {
                &ui::TERMINAL
            },
            vm.map_or("Local", Checkout::title),
            k,
        ))
        .children(status);
    let bottom = row()
        .key("composer-bottom-rail")
        .w_full()
        .min_w(0.)
        .px(4.)
        .center_y()
        .gap(6.)
        .child(left)
        .child(el().grow(1.).min_w(0.))
        .child(right);
    popup(s, k, &draft, layers);
    let stack = col()
        .w_full()
        .min_w(0.)
        .gap(6.)
        .child(card)
        .child(bottom)
        .children(branch_error.map(|error| {
            ui::caption(error, k)
                .color(k.c.danger.fg)
                .wrap()
                .px(4.)
                .key("composer-branch-error")
        }));
    if let Some(p) = padding {
        stack.max_w(840.).px(p).pb(12.)
    } else {
        stack
    }
}
