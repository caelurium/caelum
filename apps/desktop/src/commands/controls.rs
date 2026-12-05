use crate::{Workspace, live::live_mut, panels::Screen};
use caelum_core::application::{ExportFormat, HistoryAction, SessionKey, commands::LocalCommand};
use rune::{FileDialogOptions, Tx};

pub(super) fn dispatch(
    s: &mut Workspace,
    tx: &mut Tx,
    index: usize,
    command: LocalCommand,
    args: &str,
) -> bool {
    let accepted = match command {
        LocalCommand::Fork | LocalCommand::Edit | LocalCommand::Rewind => {
            let action = match command {
                LocalCommand::Edit => HistoryAction::Edit,
                LocalCommand::Rewind => HistoryAction::Rewind,
                _ => HistoryAction::Fork,
            };
            history(s, index, action, None)
        }
        LocalCommand::Rename => {
            if args.is_empty() {
                super::rename::heading(s, index, tx)
            } else if let Some(owner) = owner(s, index) {
                live_mut(s).app.rename_session(index, &owner, args)
            } else {
                false
            }
        }
        LocalCommand::Export => {
            let format = match args {
                "" | "md" => ExportFormat::Markdown,
                "json" => ExportFormat::Json,
                _ => {
                    live_mut(s).app.sessions[index].error =
                        Some("Use /export md or /export json.".into());
                    return true;
                }
            };
            export(s, index, format, tx)
        }
        _ => return false,
    };
    if accepted {
        let l = live_mut(s);
        let draft = l.commands.previous_drafts[index].clone();
        l.drafts[index].replace_text(&draft);
        l.app.sessions[index].draft = draft;
    }
    true
}

fn owner(s: &mut Workspace, index: usize) -> Option<SessionKey> {
    let session = &mut live_mut(s).app.sessions[index];
    let key = session.key();
    if key.is_none() {
        session.error = Some("Send a message first to create a provider session.".into());
    }
    key
}

pub(crate) fn history(
    s: &mut Workspace,
    index: usize,
    action: HistoryAction,
    entry: Option<String>,
) -> bool {
    let l = live_mut(s);
    if !l.app.open_history_action(index, action, entry) {
        return false;
    }
    l.drafts[index].focused = false;
    l.commands.owner = Some(index);
    l.commands.search.clear();
    l.commands.search.focused = true;
    l.commands.fork_selected = None;
    l.panels.set_overlay(Some(Screen::Fork));
    true
}

pub(crate) fn export(s: &mut Workspace, index: usize, format: ExportFormat, tx: &mut Tx) -> bool {
    let Some(owner) = owner(s, index) else {
        return false;
    };
    tx.save_file(
        FileDialogOptions {
            title: format!("Export: {}", format.scope()),
            file_name: Some(format!("conversation.{}", format.extension())),
            ..Default::default()
        }
        .filter(
            match format {
                ExportFormat::Markdown => "Markdown",
                ExportFormat::Json => "JSON",
            },
            &[format.extension()],
        ),
        move |s: &mut Workspace, result, _| {
            let l = live_mut(s);
            if l.app.sessions[index].key().as_ref() != Some(&owner)
                || l.app.sessions[index].forgotten()
            {
                return;
            }
            match result {
                Ok(Some(path)) => {
                    l.app.export_session(index, &owner, format, path);
                }
                Ok(None) => {}
                Err(e) => l.app.sessions[index].error = Some(e.to_string()),
            }
        },
    );
    true
}
