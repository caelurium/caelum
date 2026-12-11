mod fields;

use crate::{
    Workspace,
    live::{Live, live, live_mut},
    panels::Screen,
    ui,
};
use caelum_core::{
    application::VmDestination,
    remote::{
        Lifetime, Machine, Picker, Size, Source, VmProvider, native::SessionIntent, valid_branch,
    },
};
use rune::{El, ScrollSpec, col, icon, row, text};
use rune_kit::{ButtonVariant, Kit, ScrollBar};

#[derive(Default)]
pub(super) struct Form {
    intent: SessionIntent,
    provider: VmProvider,
    size: Size,
    lifetime: Lifetime,
    tab: Tab,
    /// Only used by the generic chooser, before Boat is selected.
    pub(super) project: Option<String>,
}

#[derive(Default, PartialEq, Eq)]
enum Tab {
    #[default]
    Existing,
    New,
}

impl Form {
    pub(super) fn for_entry(l: &Live) -> Self {
        let preferred = if l.panels.screen == Screen::Home {
            l.app.home_provider()
        } else if crate::palette::destinations::shown(l) {
            l.panels.launch_provider
        } else {
            crate::split::composer_target(l)
                .and_then(|i| l.app.sessions.get(i))
                .map(|s| s.scope.provider)
                .unwrap_or_else(|| l.app.default_provider_for(None))
        };
        Self {
            intent: if crate::palette::destinations::shown(l) {
                SessionIntent::New
            } else {
                SessionIntent::Reopen
            },
            provider: if preferred == caelum_core::application::Provider::OpenCode {
                VmProvider::OpenCode
            } else {
                VmProvider::default()
            },
            ..Self::default()
        }
    }

    pub(super) fn reset_project(&mut self) {
        *self = Self {
            intent: self.intent,
            provider: self.provider,
            ..Self::default()
        };
    }

    fn ready(&self, source: &Source) -> bool {
        source.published_tip.is_some() && valid_branch(&source.base)
    }
}

/// Offer saved SSH hosts before looking up a project on Boat.
pub(crate) fn open(s: &mut Workspace, project: Option<String>) {
    let l = live_mut(s);
    let project = project.filter(|p| {
        !p.trim().is_empty()
            && !p.starts_with("ssh:")
            && !caelum_core::remote::native::checkout_id(p)
                .is_some_and(|id| l.app.personal_checkout(id))
    });
    l.app.dismiss_vm_handoff();
    l.remote.form = Form::for_entry(l);
    if !l.app.remote.saved.ssh_machines.is_empty() {
        l.remote.form.project = project;
        super::Setup::Choose.open(l);
    } else if let Some(project) = project {
        open_boat(l, project);
    }
}

fn open_boat(l: &mut Live, project: String) {
    l.app.remote_picker(project);
    super::Setup::Pick.open(l);
    l.schedule();
}

pub(crate) fn choose_view(s: &Workspace, k: &Kit) -> El {
    let l = live(s);
    let mut list = col().w_full().gap(4.0);
    if let Some(project) = l.remote.form.project.as_deref() {
        let owner = project.to_owned();
        let detail = l
            .app
            .projects
            .iter()
            .find(|candidate| candidate.path == project)
            .map_or(project, |candidate| candidate.name.as_str());
        list = list.child(
            ui::choice("Boat VM", detail, false, k)
                .key("remote-choose-boat")
                .on_press(move |s: &mut Workspace| select_boat(s, &owner)),
        );
    }
    list = list.children(super::launcher_ssh_group(
        k,
        l.app.remote.saved.ssh_machines.keys().map(String::as_str),
        None,
    ));
    col()
        .key("remote-destinations-scroll")
        .w_full()
        .min_h(0.0)
        .shrink()
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(list)
        .scroll_bar(k)
}

fn select_boat(s: &mut Workspace, project: &str) {
    let l = live_mut(s);
    if l.panels.overlay() != Some(Screen::VmSetup)
        || l.remote.setup != super::Setup::Choose
        || l.remote.form.project.as_deref() != Some(project)
    {
        return;
    }
    l.remote.form.project = None;
    open_boat(l, project.to_owned());
}

pub(crate) fn picker(s: &Workspace, k: &Kit) -> El {
    let l = live(s);
    let route = l.panels.route_id();
    let standalone = l.remote.setup == super::Setup::Create;
    let handoff = l.remote.setup == super::Setup::Handoff;
    let source = match &l.app.remote.picker {
        Some(Picker::Ready(source)) => source,
        Some(Picker::Failed { project, error }) => {
            let project = project.clone();
            return col()
                .w_full()
                .gap(12.0)
                .child(ui::notice("Couldn’t open this repository on Boat", error, k).role("alert"))
                .child(
                    row()
                        .w_full()
                        .center_y()
                        .flex_wrap()
                        .gap(6.0)
                        .child(
                            ui::Button::new("Retry")
                                .icon(&ui::REFRESH)
                                .on_press(move |s: &mut Workspace| {
                                    live_mut(s).app.remote_picker(project.clone())
                                })
                                .build(k),
                        )
                        .children(standalone.then(|| super::create::change_button(k)))
                        .child(
                            ui::Button::new("Connection settings")
                                .variant(ButtonVariant::GhostMuted)
                                .on_press(|s: &mut Workspace| {
                                    let l = live_mut(s);
                                    l.panels.settings_page = crate::settings::Page::Remote;
                                    crate::panels::show(s, Screen::Settings);
                                })
                                .build(k)
                                .key("vm-connection-settings"),
                        ),
                );
        }
        _ => {
            return col()
                .w_full()
                .gap(8.0)
                .child(super::loading("Looking up the repository on Boat…", k))
                .children(standalone.then(|| super::create::change_button(k)));
        }
    };

    let tabs = !standalone && has_machines(s, source);
    let existing = tabs && l.remote.form.tab == Tab::Existing;
    let mut pane = col().w_full().h_full().min_h(0.0).gap(8.0);
    if tabs {
        let destinations = ui::segmented_track()
            .self_start()
            .label("VM destination")
            .child(
                ui::segment("Existing VM", existing, k)
                    .key("handoff-existing-vm")
                    .on_press(|s: &mut Workspace| live_mut(s).remote.form.tab = Tab::Existing),
            )
            .child(
                ui::segment("New VM", !existing, k)
                    .key("handoff-new-vm")
                    .on_press(|s: &mut Workspace| live_mut(s).remote.form.tab = Tab::New),
            );
        pane = pane.child(
            row()
                .w_full()
                .flex_wrap()
                .justify_between()
                .center_y()
                .gap(8.)
                .child(destinations)
                .children((existing && handoff).then(|| {
                    row()
                        .center_y()
                        .gap(6.0)
                        .child(ui::caption("Harness", k))
                        .child(harness(l.remote.form.provider, true, k))
                })),
        );
    }
    let mut settings = col()
        .w_full()
        .gap(12.0)
        .child(repository(source, standalone, existing, k))
        .child(ui::divider(k));
    if existing {
        settings = settings.child(machines(s, k, source, handoff));
    } else {
        settings = settings
            .child(fields::checkout(k, source))
            .child(fields::machine(s, k));
    }
    pane = pane.max_w(680.0).child(
        col()
            .key("vm-settings-scroll")
            .w_full()
            .shrink()
            .min_h(0.0)
            .scroll(ScrollSpec {
                stick_bottom: false,
            })
            .child(settings)
            .scroll_bar(k),
    );
    if existing {
        return pane;
    }

    let owner = source.clone();
    pane.child(ui::divider(k)).child(
        row()
            .key("vm-create-footer")
            .w_full()
            .flex_wrap()
            .justify_between()
            .gap(8.0)
            .center_y()
            .child(
                row()
                    .center_y()
                    .gap(6.0)
                    .child(ui::caption("Harness", k))
                    .child(harness(l.remote.form.provider, true, k)),
            )
            .child(
                ui::Button::new(if source.publish.is_some() {
                    "Publish branch & create VM"
                } else if handoff {
                    "Create VM & continue chat"
                } else {
                    "Create VM"
                })
                .variant(ButtonVariant::Contrast)
                .disabled(!l.remote.form.ready(source))
                .on_press(move |s: &mut Workspace| submit(s, &owner, route))
                .build(k)
                .key("create-remote"),
            ),
    )
}

fn harness(selected: VmProvider, runners: bool, k: &Kit) -> El {
    let mut choices = ui::segmented_track()
        .self_start()
        .role("radiogroup")
        .label("VM harness");
    for provider in VmProvider::CHOICES
        .into_iter()
        .chain(runners.then_some(VmProvider::OpenCode))
    {
        choices = choices.child(
            ui::segment(provider.name(), selected == provider, k)
                .role("radio")
                .checked(selected == provider)
                .key(format!("vm-harness-{}", provider.as_str()))
                .on_press(move |s: &mut Workspace| live_mut(s).remote.form.provider = provider),
        );
    }
    choices
}

fn submit(s: &mut Workspace, owner: &Source, route: Option<u64>) {
    let l = live_mut(s);
    let handoff = l.remote.setup == super::Setup::Handoff;
    if l.panels.overlay() != Some(Screen::VmSetup)
        || l.panels.route_id() != route
        || !matches!(&l.app.remote.picker,Some(Picker::Ready(source)) if source==owner)
        || !l.remote.form.ready(owner)
    {
        return;
    }
    let f = &l.remote.form;
    if handoff {
        l.app.confirm_vm_handoff(
            VmDestination::Create {
                size: f.size,
                lifetime: f.lifetime,
            },
            f.provider,
        );
        l.schedule();
    } else if let Some(id) = l.app.create_remote(f.size, f.lifetime, f.provider) {
        if f.provider == VmProvider::Pi {
            super::checkout::enter_new(s);
        } else {
            super::checkout::session(s, &id, SessionIntent::New);
        }
    }
}

fn repository(source: &Source, standalone: bool, existing: bool, k: &Kit) -> El {
    let environment = if existing {
        "GitHub repository".into()
    } else {
        source.environment.as_ref().map_or_else(
            || "Creates a new Boat environment".into(),
            |name| format!("Boat environment · {name}"),
        )
    };
    let help = if !existing && source.environment.is_none() {
        "Creating this repository’s environment requires environment.write on the Boat key."
    } else {
        &environment
    };
    let summary = row()
        .w_full()
        .center_y()
        .gap(10.0)
        .child(icon(&ui::FOLDER, 14.0).color(k.c.icon_muted))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(
                    text(&source.repository)
                        .font(k.ty.ui_medium)
                        .color(k.c.text_base)
                        .truncate()
                        .help(&source.project),
                )
                .child(ui::caption(&environment, k).truncate().help(help)),
        )
        .children(standalone.then(|| super::create::change_button(k)));
    col().key("vm-repository").w_full().py(2.0).child(summary)
}

fn has_machines(s: &Workspace, source: &Source) -> bool {
    live(s)
        .app
        .remote
        .inventory
        .as_ref()
        .is_some_and(|i| i.machines.iter().any(|m| m.key.account == source.account))
}

fn machines(s: &Workspace, k: &Kit, source: &Source, handoff: bool) -> El {
    machine_list(s, k, source, handoff, None)
}

/// A targeted handoff shows exactly the chosen machine, or its blocked state.
pub(super) fn target(s: &Workspace, k: &Kit, target: &Machine) -> El {
    let l = live(s);
    let source = match &l.app.remote.picker {
        Some(Picker::Ready(source)) => source,
        Some(Picker::Failed { project, error }) => {
            let project = project.clone();
            return col()
                .w_full()
                .gap(12.0)
                .child(ui::notice("Couldn’t open this repository on Boat", error, k).role("alert"))
                .child(
                    row().w_full().justify_end().child(
                        ui::Button::new("Retry")
                            .icon(&ui::REFRESH)
                            .on_press(move |s: &mut Workspace| {
                                live_mut(s).app.remote_picker(project.clone())
                            })
                            .build(k)
                            .key("retry-handoff-target"),
                    ),
                );
        }
        _ => return super::loading("Checking the VM setup…", k),
    };
    machine_list(s, k, source, true, Some(target))
}

fn machine_list(
    s: &Workspace,
    k: &Kit,
    source: &Source,
    handoff: bool,
    only: Option<&Machine>,
) -> El {
    let l = live(s);
    let app = &l.app;
    let intent = l.remote.form.intent;
    let mut list = col().w_full().gap(6.0);
    if handoff || intent == SessionIntent::New {
        list = list.child(ui::caption(
            format!(
                "The VM checkout must match {} at {}.",
                source.base,
                source
                    .published_tip
                    .as_deref()
                    .and_then(|tip| tip.get(..8))
                    .unwrap_or("the published commit")
            ),
            k,
        ));
    }
    let rows: Vec<Machine> = if let Some(target) = only {
        let current = app
            .remote
            .inventory
            .as_ref()
            .and_then(|inventory| {
                inventory
                    .machines
                    .iter()
                    .find(|item| item.key == target.key)
            })
            .cloned();
        vec![current.unwrap_or_else(|| target.clone())]
    } else {
        app.remote
            .inventory
            .iter()
            .flat_map(|inventory| &inventory.machines)
            .filter(|machine| machine.key.account == source.account)
            .cloned()
            .collect()
    };
    for machine in rows {
        let blocker = if only.is_some() {
            app.handoff_target_blocker(&machine)
        } else if handoff {
            app.handoff_machine_blocker(&machine)
        } else if intent == SessionIntent::New {
            app.vm_session_machine_blocker(&machine)
        } else {
            app.reopen_machine_blocker(&machine)
        };
        let detail = blocker
            .map(str::to_owned)
            .unwrap_or_else(|| machine.key.id.clone());
        let state_badge = row()
            .center_y()
            .gap(5.0)
            .px(7.0)
            .py(2.0)
            .radius(5.0)
            .fill(k.c.layer_02)
            .child(
                rune::el()
                    .size(6.0, 6.0)
                    .radius(3.0)
                    .fill(super::machine_dot_color(&machine.state, k))
                    .a11y_hidden(),
            )
            .child(ui::caption(&machine.state, k));
        let owner = machine.clone();
        let expected = source.clone();
        let route = l.panels.route_id();
        let action = if handoff {
            "Continue chat"
        } else if intent == SessionIntent::New {
            "New chat"
        } else {
            "Open chat"
        };
        list = list.child(
            k.interactive(
                col().w_full().px(8.0).py(8.0).radius(8.0).child(
                    row()
                        .w_full()
                        .min_h(32.0)
                        .center_y()
                        .gap(10.0)
                        .child(icon(&ui::SERVER, 14.0).color(k.c.icon_muted))
                        .child(
                            col()
                                .min_w(0.0)
                                .grow(1.0)
                                .gap(2.0)
                                .child(
                                    text(&machine.name)
                                        .font(k.ty.ui_medium)
                                        .color(k.c.text_base)
                                        .truncate(),
                                )
                                .child(
                                    ui::caption(&detail, k)
                                        .color(if blocker.is_some() {
                                            k.c.warning.fg
                                        } else {
                                            k.c.text_muted
                                        })
                                        .wrap(),
                                ),
                        )
                        .child(state_badge)
                        .child(
                            text(action)
                                .font(k.ty.small_medium)
                                .color(if blocker.is_some() {
                                    k.c.text_muted
                                } else {
                                    k.c.text_base
                                })
                                .px(8.0)
                                .py(4.0)
                                .radius(6.0)
                                .fill(ui::tonal_fill(k)),
                        ),
                ),
            )
            .role("button")
            .label(format!("{action} on {}", machine.name))
            .description(&detail)
            .disabled(blocker.is_some())
            .focusable(blocker.is_none())
            .focus_ring(1.5, 0.0, k.c.border_focus)
            .key(format!("attach-vm-{}", machine.key.id))
            .on_press(move |s: &mut Workspace| {
                let l = live_mut(s);
                if l.panels.overlay() != Some(Screen::VmSetup) || l.panels.route_id() != route
                    || !matches!(&l.app.remote.picker, Some(Picker::Ready(source)) if source == &expected)
                    || !l.app.remote.inventory.as_ref().is_some_and(|inv| inv.machines.contains(&owner)) {
                    return;
                }
                if handoff {
                    let target = l
                        .app
                        .vm_handoff()
                        .and_then(|handoff| handoff.target())
                        .map(|target| target.key.clone());
                    if target.as_ref().is_some_and(|target| target != &owner.key) {
                        return;
                    }
                    l.app.confirm_vm_handoff(
                        VmDestination::Existing(owner.clone()),
                        l.remote.form.provider,
                    );
                    l.schedule();
                } else if let Some(id) = l.app.attach_remote(owner.clone(), intent) {
                    super::checkout::session(s, &id, intent);
                }
            }),
        );
    }
    list
}
