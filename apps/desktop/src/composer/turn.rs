//! Buttons, keyboard submission and cancellation all target the focused draft.
use crate::{SEND, STOP, Workspace, ui};
use rune::{El, row};
use rune_kit::{ButtonVariant, Kit};

pub(crate) enum Submit {
    Send,
    Queue,
    Sending,
}

pub(crate) struct Stop {
    pub stopping: bool,
    pub finishing: bool,
    pub label: &'static str,
}

pub(crate) struct SendNow {
    pub index: usize,
    pub help: &'static str,
}

pub(crate) fn send_now_help(session: &caelum_core::application::Session) -> &'static str {
    if session.can_steer() {
        "Steer current turn now"
    } else if session.working() {
        "Stop current turn and send now"
    } else {
        "Send now ahead of queued messages"
    }
}

pub(crate) fn actions() -> El {
    row()
        .key("composer-actions")
        .center_y()
        .justify_end()
        .gap(6.)
}

pub(crate) fn controls(
    k: &Kit,
    prefix: &'static str,
    submit: Option<Submit>,
    enabled: bool,
    stop: Option<Stop>,
    send_now: Option<SendNow>,
) -> El {
    actions()
        .children(stop.map(|state| {
            ui::Button::new(if state.stopping {
                "Stopping…"
            } else {
                "Stop"
            })
            .icon(&STOP)
            .disabled(state.stopping || state.finishing)
            .on_press(Workspace::stop)
            .build_composer_tool(k)
            .key(format!("{prefix}stop"))
            .label(state.label)
            .help(if matches!(submit, Some(Submit::Queue)) {
                "Cancel turn and pause the queue · Escape"
            } else {
                "Stop this turn · Escape"
            })
        }))
        .children(send_now.map(|now| {
            let index = now.index;
            ui::Button::new("Send now")
                .icon(&SEND)
                .on_press_tx(move |s: &mut Workspace, tx| {
                    crate::live::live_mut(s).send_now(index, tx);
                })
                .build_composer_tool(k)
                .key(format!("{prefix}send-now"))
                .label("Send now")
                .help(now.help)
        }))
        .children(submit.map(|mode| {
            let queued = matches!(mode, Submit::Queue);
            ui::Button::new(match mode {
                Submit::Send => "Send",
                Submit::Queue => "Queue",
                Submit::Sending => "Sending…",
            })
            .icon(if queued { &ui::QUEUE } else { &SEND })
            .variant(ButtonVariant::Contrast)
            .disabled(!enabled)
            .on_press_tx(Workspace::send)
            .build_composer_action(k)
            .key(format!("{prefix}send"))
            .label(if queued {
                "Queue message"
            } else {
                "Send message"
            })
            .help(if queued {
                "Queue message · Enter\nRuns after earlier work · Shift+Enter for a new line"
            } else {
                "Send message · Enter\nShift+Enter for a new line"
            })
        }))
}
