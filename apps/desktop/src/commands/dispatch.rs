use super::open_stats;
use crate::{
    Workspace,
    live::{live, live_mut},
    panels::{self, Screen},
};
use caelum_core::application::commands::{COMMANDS, LocalCommand};
use caelum_protocol::ProviderChoice;
use rune::Tx;

pub fn dispatch(s: &mut Workspace, tx: &mut Tx) -> bool {
    if let Some(crate::composer::chrome::Draft::Boat(_, thread)) =
        crate::composer::chrome::Draft::current(live(s))
    {
        let l = live_mut(s);
        crate::completion::sync_templates(l);
        if !crate::remote::has_draft(l) {
            return false;
        }
        let Some(draft) = l.composer.threads.get_mut(&thread) else {
            return false;
        };
        let Some(name) = draft.text.text.trim().strip_prefix('/') else {
            return false;
        };
        let Some(&(_, _, command)) = COMMANDS
            .iter()
            .find(|(n, _, c)| name == *n && c.workspace_command())
        else {
            return false;
        };
        draft.text.clone_from(&draft.previous);
        crate::remote::draft_changed(l, &thread);
        return workspace_command(s, command);
    }
    let l = live(s);
    let Some(index) = crate::split::composer_target(l) else {
        return false;
    };
    let scope = &l.app.sessions[index].scope;
    if !scope.provider_available() {
        return false;
    }
    let (command, args) = match LocalCommand::parse(&l.drafts[index].text, scope.provider) {
        Ok(Some((command, args))) => (command, args.to_owned()),
        Ok(None) => {
            crate::completion::sync_templates(live_mut(s));
            return false;
        }
        Err(error) => {
            live_mut(s).app.sessions[index].error = Some(error);
            return true;
        }
    };
    if super::controls::dispatch(s, tx, index, command, &args) {
        return true;
    }
    let l = live_mut(s);
    if matches!(command, LocalCommand::Timeline | LocalCommand::Checkpoints) {
        super::restore_draft(l, index);
        if command == LocalCommand::Timeline {
            super::browse_turns(l, index, None);
        } else {
            super::open_checkpoints(s);
        }
        return true;
    }
    if command == LocalCommand::SideQuestion && l.app.sessions[index].remote_id.is_none() {
        l.app.sessions[index].error = Some("Start a session before asking a side question.".into());
        return true;
    }
    l.app.sessions[index].error = None;
    if matches!(
        command,
        LocalCommand::Usage
            | LocalCommand::Handoff
            | LocalCommand::Stats
            | LocalCommand::Sessions
            | LocalCommand::Settings
            | LocalCommand::SideQuestion
            | LocalCommand::Files
            | LocalCommand::Changes
    ) {
        super::restore_draft(l, index);
    } else {
        l.drafts[index].clear();
        l.app.sessions[index].draft.clear();
    }
    match command {
        LocalCommand::New => l.new_session(),
        LocalCommand::Handoff => panels::handoff::open(s, index),
        LocalCommand::Fork
        | LocalCommand::Edit
        | LocalCommand::Export
        | LocalCommand::Rename
        | LocalCommand::Rewind => unreachable!("conversation control dispatched above"),
        LocalCommand::Sessions => super::sessions::open_history(s, index, tx),
        LocalCommand::Effort if !args.is_empty() => set_effort(s, index, &args),
        LocalCommand::Variants | LocalCommand::Effort => {
            if efforts(s, index).is_empty() {
                live_mut(s).app.sessions[index].error =
                    Some("No model effort variants are available for the selected model.".into());
            } else {
                crate::models::open(s, None);
            }
        }
        LocalCommand::Timeline | LocalCommand::Checkpoints => {
            unreachable!("history navigation dispatched above")
        }
        LocalCommand::Usage => super::open_session_usage(s, index),
        LocalCommand::SideQuestion => super::open_side(s, index, &args, tx),
        other => return workspace_command(s, other),
    }
    true
}

fn workspace_command(s: &mut Workspace, command: LocalCommand) -> bool {
    match command {
        LocalCommand::Models => crate::models::open(s, None),
        LocalCommand::Files => panels::show(s, Screen::Files),
        LocalCommand::Changes => panels::show(s, Screen::Changes),
        LocalCommand::Settings => panels::show(s, Screen::Settings),
        LocalCommand::Stats => open_stats(s),
        _ => return false,
    }
    true
}

fn efforts(s: &Workspace, index: usize) -> &[ProviderChoice] {
    let app = &live(s).app;
    let session = &app.sessions[index];
    let Some(choices) = app.choices.get(&session.scope) else {
        return &[];
    };
    let id = session
        .options
        .model
        .as_ref()
        .or(choices.default_model.as_ref());
    choices
        .models
        .iter()
        .find(|m| Some(&m.id) == id)
        .map_or(&[], |m| &m.efforts)
}

fn set_effort(s: &mut Workspace, index: usize, value: &str) {
    if value.eq_ignore_ascii_case("default") || value.eq_ignore_ascii_case("model default") {
        live_mut(s).app.set_effort(index, None);
        return;
    }
    let choices = efforts(s, index);
    if let Some(effort) = choices
        .iter()
        .find(|e| e.id.eq_ignore_ascii_case(value) || e.name.eq_ignore_ascii_case(value))
    {
        let id = effort.id.clone();
        live_mut(s).app.set_effort(index, Some(id));
        return;
    }

    let available = choices
        .iter()
        .map(|e| e.id.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    let available = if available.is_empty() {
        "none"
    } else {
        &available
    };
    live_mut(s).app.sessions[index].error = Some(format!(
        "Unknown effort ‘{value}’. Available efforts: {available}. Use /effort default to reset."
    ));
}
