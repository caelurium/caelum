use super::open_stats;
use crate::{
    Workspace,
    live::{live, live_mut},
    panels::{self, Screen},
};
use caelum_core::application::commands::{COMMANDS, LocalCommand};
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
        let name = draft.text.text.trim().strip_prefix('/');
        let Some(&(_, _, command)) = COMMANDS
            .iter()
            .find(|(n, _, c)| name == Some(*n) && c.workspace_command())
        else {
            return false;
        };
        draft.text.clone_from(&draft.previous);
        crate::remote::draft_changed(l, &thread);
        return workspace_command(s, command);
    }
    let Some(index) = crate::split::composer_target(live(s)) else {
        return false;
    };
    if !live(s).app.sessions[index].scope.provider_available() {
        return false;
    }
    let input = live(s).drafts[index].text.clone();
    let command = match LocalCommand::parse(&input, live(s).app.sessions[index].scope.provider) {
        Ok(Some(command)) => command,
        Ok(None) => {
            crate::completion::sync_templates(live_mut(s));
            return false;
        }
        Err(error) => {
            live_mut(s).app.sessions[index].error = Some(error);
            return true;
        }
    };
    let (command, args) = command;
    if super::controls::dispatch(s, tx, index, command, args) {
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
        LocalCommand::Variants => open_variants(s, index),
        LocalCommand::Effort => {
            if args.is_empty() {
                open_variants(s, index);
            } else {
                set_effort(s, index, args);
            }
        }
        LocalCommand::Timeline | LocalCommand::Checkpoints => {
            unreachable!("history navigation dispatched above")
        }
        LocalCommand::Usage => super::open_session_usage(s, index),
        LocalCommand::SideQuestion => super::open_side(s, index, args, tx),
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

fn open_variants(s: &mut Workspace, index: usize) {
    let session = &live(s).app.sessions[index];
    let choices = live(s).app.choices.get(&session.scope);
    let model_id = session
        .options
        .model
        .as_ref()
        .or_else(|| choices.and_then(|choices| choices.default_model.as_ref()));
    let has_variants = choices
        .and_then(|choices| {
            choices
                .models
                .iter()
                .find(|model| Some(&model.id) == model_id)
        })
        .is_some_and(|model| !model.efforts.is_empty());
    if has_variants {
        crate::models::open(s, None);
    } else {
        live_mut(s).app.sessions[index].error =
            Some("No model effort variants are available for the selected model.".into());
    }
}

fn set_effort(s: &mut Workspace, index: usize, value: &str) {
    let scope = live(s).app.sessions[index].scope.clone();
    let choices = live(s).app.choices.get(&scope);
    let model_id = live(s).app.sessions[index]
        .options
        .model
        .clone()
        .or_else(|| choices.and_then(|choices| choices.default_model.clone()));
    let reset = matches!(
        value.to_ascii_lowercase().as_str(),
        "default" | "model default"
    );

    let effort = if reset {
        Some(None)
    } else {
        choices
            .and_then(|choices| {
                choices
                    .models
                    .iter()
                    .find(|model| Some(&model.id) == model_id.as_ref())
            })
            .and_then(|model| {
                model
                    .efforts
                    .iter()
                    .find(|effort| {
                        effort.id.eq_ignore_ascii_case(value)
                            || effort.name.eq_ignore_ascii_case(value)
                    })
                    .map(|effort| Some(effort.id.clone()))
            })
    };

    if let Some(effort) = effort {
        live_mut(s).app.set_effort(index, effort);
        return;
    }

    let available = choices
        .and_then(|choices| {
            choices
                .models
                .iter()
                .find(|model| Some(&model.id) == model_id.as_ref())
        })
        .map(|model| {
            model
                .efforts
                .iter()
                .map(|effort| effort.id.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        })
        .filter(|values| !values.is_empty())
        .unwrap_or_else(|| "none".into());
    live_mut(s).app.sessions[index].error = Some(format!(
        "Unknown effort ‘{value}’. Available efforts: {available}. Use /effort default to reset."
    ));
}
