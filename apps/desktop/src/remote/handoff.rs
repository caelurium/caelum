use crate::{
    Workspace,
    live::{live, live_mut},
    panels::Screen,
    ui,
};
use caelum_core::application::{HandoffPhase, HandoffSource};
use rune::{El, ScrollSpec, col, row};
use rune_kit::{ButtonVariant, Kit, ScrollBar};

pub(crate) fn open(s: &mut Workspace, source: HandoffSource) {
    let l = live_mut(s);
    if source
        .session()
        .is_some_and(|i| super::inspection::inspect_local(l, i))
        || l.app.handoff_blocker(source).is_some()
    {
        return;
    }
    l.app.dismiss_vm_handoff();
    if source.session().is_some() {
        begin(s, source);
    } else {
        super::Setup::Handoff.open(l);
    }
}

/// Starts the normal Home draft handoff for the exact VM the caller chose.
pub(crate) fn begin_home(s: &mut Workspace, target: caelum_core::remote::Machine) {
    if live(s)
        .app
        .handoff_blocker(HandoffSource::HomeDraft)
        .is_none()
    {
        begin_to(s, HandoffSource::HomeDraft, Some(target));
    }
}

pub(super) fn begin(s: &mut Workspace, source: HandoffSource) {
    begin_to(s, source, None);
}

fn begin_to(
    s: &mut Workspace,
    source: HandoffSource,
    target: Option<caelum_core::remote::Machine>,
) {
    let l = live_mut(s);
    if let Some(i) = source.session() {
        if let Some(editor) = l.drafts.get(i) {
            l.app.sessions[i].draft.clone_from(&editor.text);
        }
    } else {
        l.app.home.draft.text.clone_from(&l.home.editor.text);
    }
    l.remote.form = super::picker::Form::for_entry(l);
    if l.panels.overlay() != Some(Screen::VmSetup) || l.remote.setup != super::Setup::Handoff {
        super::Setup::Handoff.open(l);
    }
    if let Some(target) = target {
        l.app.begin_vm_handoff_to(source, target);
    } else {
        l.app.begin_vm_handoff(source);
    }
    l.schedule();
}

pub(crate) fn view(s: &Workspace, k: &Kit) -> El {
    let l = live(s);
    let Some(h) = l.app.vm_handoff() else {
        return if l.panels.screen == Screen::Home {
            sources(s, k)
        } else {
            ui::caption(
                "The local session changed. Reopen Continue on VM when it’s ready.",
                k,
            )
            .wrap()
        };
    };
    let target = h.target().cloned();
    let header_row = row()
        .w_full()
        .center_y()
        .gap(8.0)
        .child(
            rune::text(&h.title)
                .font(k.ty.ui_medium)
                .color(k.c.text_base)
                .truncate()
                .min_w(0.0)
                .grow(1.0),
        )
        .children(
            (l.panels.screen == Screen::Home && target.is_none()).then(|| {
                ui::Button::new("Change source…")
                    .variant(ButtonVariant::GhostMuted)
                    .on_press(|s: &mut Workspace| live_mut(s).app.dismiss_vm_handoff())
                    .build(k)
            }),
        );
    let mut body = col().w_full().h_full().min_h(0.0).gap(10.0);
    match &h.phase {
        HandoffPhase::Reading(_) => {
            return body
                .child(header_row)
                .child(super::loading("Reading local chat…", k));
        }
        HandoffPhase::Checking(..) | HandoffPhase::Verified(..) => {
            return body
                .child(header_row)
                .child(super::loading("Checking the published branch…", k));
        }
        HandoffPhase::Failed(error) => {
            let source = h.source();
            let retry = target.clone();
            return body
                .child(header_row)
                .child(ui::notice("Couldn’t prepare the handoff", error, k).role("alert"))
                .child(
                    row().w_full().justify_end().child(
                        ui::Button::new("Reload VM setup")
                            .icon(&ui::REFRESH)
                            .on_press(move |s: &mut Workspace| begin_to(s, source, retry.clone()))
                            .build(k),
                    ),
                );
        }
        HandoffPhase::Ready(chat) => {
            let n = chat.messages.len();
            let summary = if chat.clipped {
                format!("First send includes the latest {n} messages.")
            } else if n == 0 {
                "Your draft will be ready before you send.".into()
            } else {
                format!(
                    "First send includes {n} chat {}.",
                    if n == 1 { "message" } else { "messages" }
                )
            };
            let local_only = if matches!(h.source(), HandoffSource::HomeDraft)
                && !l.app.home.draft.attachments.is_empty()
            {
                "Attachments and unpublished Git work stay local."
            } else {
                "Unpublished Git work stays local."
            };
            body = body
                .child(
                    col()
                        .w_full()
                        .gap(4.0)
                        .pb(2.0)
                        .child(header_row)
                        .child(ui::caption(format!("{summary} {local_only}"), k).wrap()),
                )
                .child(ui::divider(k));
        }
    }
    if l.app.remote.inventory.is_none() {
        body.child(super::connection(s, k))
    } else if let Some(target) = &target {
        body.child(super::picker::target(s, k, target).grow(1.0).min_h(0.0))
    } else {
        body.child(super::picker(s, k).grow(1.0).min_h(0.0))
    }
}

fn sources(s: &Workspace, k: &Kit) -> El {
    let app = &live(s).app;
    let project = app.home.draft.project.as_deref();
    let blocker = app.handoff_blocker(HandoffSource::HomeDraft);
    let mut list = col().w_full().gap(4.0).child(
        ui::choice(
            "Home draft",
            blocker.or(project).unwrap_or_default(),
            false,
            k,
        )
        .key("vm-home-draft")
        .disabled(blocker.is_some())
        .focusable(blocker.is_none())
        .on_press(|s: &mut Workspace| begin(s, HandoffSource::HomeDraft)),
    );
    let Some(project) = project else { return list };
    list = list.child(ui::caption("Recent sessions", k));
    let mut recent = app
        .session_feed(Some(project), "", false)
        .into_iter()
        .filter(|&i| app.sessions[i].remote_id.is_some() || !app.sessions[i].draft.is_empty())
        .take(12)
        .peekable();
    if recent.peek().is_none() {
        list = list.child(ui::caption("No recent sessions in this project.", k));
    }
    for i in recent {
        let session = &app.sessions[i];
        let linked = app.linked_vm(i);
        let blocker = if linked.is_some() {
            None
        } else {
            app.handoff_blocker(HandoffSource::Recent(i))
        };
        let machine = linked.map(|v| {
            format!(
                "Machine stats · {}",
                app.remote.saved.checkouts[&v.checkout].title()
            )
        });
        list = list.child(
            ui::choice(
                &session.title,
                machine
                    .as_deref()
                    .or(blocker)
                    .unwrap_or(&session.scope.project),
                false,
                k,
            )
            .key(format!("vm-session-{i}"))
            .disabled(blocker.is_some())
            .focusable(blocker.is_none())
            .on_press(move |s: &mut Workspace| {
                if !super::inspection::inspect_local(live_mut(s), i) {
                    begin(s, HandoffSource::Recent(i));
                }
            }),
        );
    }
    col()
        .w_full()
        .h_full()
        .min_h(0.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(list)
        .scroll_bar(k)
}
