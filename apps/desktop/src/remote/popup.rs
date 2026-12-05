use crate::{
    Workspace,
    live::{Live, live, live_mut},
    panels::Screen,
    ui,
};
use caelum_core::{
    application::HandoffSource,
    remote::{Job, MachineId, Monitor, VmLink},
};
use rune::{El, ScrollSpec, col, row};
use rune_kit::{ButtonVariant, Kit, Placement, ScrollBar, popover};

pub(crate) enum Inspection {
    Local {
        index: usize,
        link: VmLink,
        home: Option<u64>,
        machine: Option<MachineId>,
    },
    Remote {
        checkout: String,
        machine: Option<MachineId>,
    },
}

pub(super) fn owner(l: &Live) -> Option<&str> {
    match l.panels.vm_stats()? {
        Inspection::Local {
            index,
            link,
            home,
            machine,
        } if l.app.linked_vm(*index) == Some(link)
            && l.app
                .remote
                .saved
                .checkouts
                .get(&link.checkout)?
                .machine()
                .map(|m| &m.key)
                == machine.as_ref()
            && match home {
                Some(g) => l.panels.screen == Screen::Home && *g == l.app.home.generation(),
                None => crate::split::composer_target(l) == Some(*index),
            } =>
        {
            Some(&link.checkout)
        }
        Inspection::Remote {
            checkout: id,
            machine,
        } if (l.panels.screen == Screen::Remote
            && l.app.remote.saved.selected.as_ref() == Some(id))
            || (l.panels.screen == Screen::Conversation
                && super::native::selected(l) == Some(id))
            || (l.panels.screen == Screen::Home
                && l.app
                    .home
                    .draft
                    .project
                    .as_deref()
                    .and_then(caelum_core::remote::native::checkout_id)
                    == Some(id)) =>
        {
            let current = l.app.remote.saved.checkouts.get(id)?;
            (current.machine().map(|m| &m.key) == machine.as_ref()).then_some(id)
        }
        _ => None,
    }
}

pub(super) fn inspect_local(l: &mut Live, index: usize) -> bool {
    let Some(link) = l.app.linked_vm(index).cloned() else {
        return false;
    };
    l.app.dismiss_vm_handoff();
    l.panels.open_vm_stats(Inspection::Local {
        index,
        machine: l
            .app
            .remote
            .saved
            .checkouts
            .get(&link.checkout)
            .and_then(|c| c.machine())
            .map(|m| m.key.clone()),
        link,
        home: (l.panels.screen == Screen::Home).then(|| l.app.home.generation()),
    });
    crate::panels::open_detail(l, Screen::VmStats);
    true
}

pub(crate) fn inspect_remote(l: &mut Live, id: &str) {
    let Some(c) = l.app.remote.saved.checkouts.get(id) else {
        return;
    };
    l.panels.open_vm_stats(Inspection::Remote {
        checkout: id.into(),
        machine: c.machine().map(|m| m.key.clone()),
    });
    crate::panels::open_detail(l, Screen::VmStats);
}

pub(crate) fn clear(l: &mut Live) {
    l.app.remote.monitor = Monitor::Off;
}

pub(crate) fn machine(s: &Workspace, k: &Kit) -> El {
    let l = live(s);
    let Some(id) = owner(l) else { return col() };
    let c = &l.app.remote.saved.checkouts[id];
    let route = l.panels.route_id();
    let mut body = col().w_full().gap(8.0);
    if let Some(Inspection::Local { index, home, .. }) = l.panels.vm_stats() {
        let index = *index;
        let source = if home.is_some() {
            HandoffSource::Recent(index)
        } else {
            HandoffSource::Composer(index)
        };
        body = body
            .child(
                row()
                    .flex_wrap()
                    .gap(4.0)
                    .child(
                        ui::Button::new("Open VM conversation")
                            .disabled(!l.app.can_open_linked_vm(index))
                            .on_press(move |s: &mut Workspace| {
                                if live(s).panels.route_id() == route
                                    && owner(live(s)).is_some()
                                    && live_mut(s).app.open_linked_vm(index)
                                {
                                    super::checkout::enter(s);
                                }
                            })
                            .build(k)
                            .key("open-linked-vm"),
                    )
                    .child(
                        ui::Button::new("Choose another VM…")
                            .variant(ButtonVariant::GhostMuted)
                            .disabled(l.app.handoff_blocker(source).is_some())
                            .on_press(move |s: &mut Workspace| super::handoff::begin(s, source))
                            .build(k),
                    ),
            )
            .child(ui::divider(k));
    }
    if matches!(l.panels.vm_stats(), Some(Inspection::Remote { .. }))
        && l.panels.screen == Screen::Home
    {
        let id = id.to_owned();
        body = body.child(
            ui::Button::new("Open VM conversation")
                .on_press(move |s: &mut Workspace| {
                    if live(s).panels.route_id() == route && owner(live(s)) == Some(&id) {
                        super::select(s, &id);
                    }
                })
                .build(k)
                .key("open-inspected-vm"),
        );
    }
    if c.machine().is_some() {
        body = body.child(super::stats::details(s, k, id, c));
    } else {
        body = body.child(super::status::status(&l.app.remote, id, c).view(k));
    }
    if let Some(Job::Failed(error)) = l.app.remote.jobs.get(id) {
        body = body.child(ui::notice("VM operation failed", error, k).role("alert"));
    }
    col()
        .w_full()
        .min_h(0.0)
        .grow(1.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(body)
        .scroll_bar(k)
}

pub(crate) fn view(s: &Workspace, k: &Kit, layers: &mut Vec<El>, close: fn(&mut Workspace)) {
    let (title, body, height) = (
        "Continue on VM",
        super::handoff::view(s, k),
        super::picker::handoff_height(s),
    );
    let anchor = "composer-target";
    let window = rune::memo::window_layout("shell").unwrap_or([0., 0., 800., 620.]);
    let content = col()
        .key("vm-popover")
        .label(title)
        .role("dialog")
        .modal(true, close)
        .focus_return(anchor)
        .focus_group()
        .w((window[2] - 16.0).clamp(1.0, 420.0))
        .h(height.min((window[3] - 16.0).max(1.0)))
        .min_h(0.0)
        .padding(10.0)
        .gap(8.0)
        .child(ui::popup_header(
            title,
            None,
            Some(
                crate::quiet_button(k.glyph.close, "Close")
                    .on_press(close)
                    .build(k)
                    .key("vm-popover-close"),
            ),
            k,
        ))
        .child(body.px(4.0).min_h(0.0).grow(1.0));
    layers.push(ui::popup_scrim("vm-scrim", close));
    layers.push(popover::anchored(
        k,
        popover::raised(k, content, ui::POPUP_RADIUS),
        anchor,
        Placement::TopEnd,
        ui::POPUP_OFFSET,
    ));
}
