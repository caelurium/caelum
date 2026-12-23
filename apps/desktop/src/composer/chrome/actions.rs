use super::{Draft, Item, Kind, open};
use crate::{
    Workspace,
    live::{Live, live, live_mut},
    panels::Screen,
};
use caelum_core::application::{Attachment, CodexPermissions, Provider};
use rune::{FileDialogOptions, Tx};

impl Draft {
    fn editable(&self, l: &Live) -> bool {
        match self {
            Self::Session(i) => {
                let s = &l.app.sessions[*i];
                !s.archived() && !s.archiving() && !s.forgotten()
            }
            Self::Home(_) => l.app.home_project_available(),
            Self::Boat(..) => crate::remote::has_draft(l),
        }
    }

    /// The focused draft can differ from the primary tab even within one checkout.
    pub(crate) fn for_file(l: &Live, project: &str) -> Option<Self> {
        let owner = Self::current(l).or_else(|| l.app.selected.map(Self::Session))?;
        let matches = match &owner {
            Self::Boat(id, _) => caelum_core::remote::native::project_key(id) == project,
            _ => owner.project(l) == Some(project),
        };
        (matches && owner.editable(l)).then_some(owner)
    }

    pub(crate) fn attach_snapshot(&self, l: &mut Live, project: &str, attachment: Attachment) {
        if Self::for_file(l, project).as_ref() != Some(self) {
            return;
        }
        match self {
            Self::Home(_) => l.app.home.attach(attachment),
            Self::Session(i) => {
                l.app.attach(*i, attachment);
            }
            Self::Boat(id, _) => {
                if attachment.kind == caelum_core::application::AttachmentKind::File
                    && let Some(c) = l.app.remote.saved.checkouts.get_mut(id)
                {
                    c.thread.attachments.retain(|a| {
                        a.path != attachment.path
                            || a.start_line != attachment.start_line
                            || a.end_line != attachment.end_line
                    });
                    c.thread.attachments.push(attachment);
                }
            }
        }
    }
}

fn attach(s: &mut Workspace, tx: &mut Tx, draft: &Draft) {
    match draft {
        Draft::Home(_) => crate::home::choose_file(s, tx),
        Draft::Session(i) => {
            let i = *i;
            let project = live(s).app.sessions[i].scope.project.clone();
            if caelum_core::remote::native::checkout_id(&project).is_some() {
                crate::panels::show(s, Screen::Files);
                return;
            }
            tx.open_file(
                FileDialogOptions {
                    title: "Attach a project file".into(),
                    ..Default::default()
                },
                move |s: &mut Workspace, result, _| {
                    let l = live_mut(s);
                    if !l.app.sessions.get(i).is_some_and(|s| {
                        s.scope.project == project
                            && !s.forgotten()
                            && !s.archived()
                            && !s.archiving()
                    }) {
                        return;
                    }
                    match result {
                        Ok(Some(file)) => match file.strip_prefix(&project) {
                            Ok(path) => l.app.attach_file(i, path.to_string_lossy().into_owned()),
                            Err(_) => l.app.sessions[i].attachment_error(
                                file.to_string_lossy().into_owned(),
                                "Choose a file from this checkout".into(),
                            ),
                        },
                        Err(e) => l.app.sessions[i].attachment_error("File".into(), e.to_string()),
                        Ok(None) => {}
                    }
                },
            );
        }
        Draft::Boat(..) => crate::panels::show(s, Screen::Files),
    }
}

pub(in crate::composer) fn edit(
    l: &mut Live,
    draft: &Draft,
    change: impl FnOnce(&mut rune::TextEdit),
) {
    if Draft::current(l).as_ref() != Some(draft) {
        return;
    }
    let Some(editor) = draft.text_mut(l) else {
        return;
    };
    change(editor);
    let text = editor.text.clone();
    match draft {
        Draft::Home(_) => l.app.home.draft.text = text,
        Draft::Session(i) => l.app.sessions[*i].sync_draft_text(&text),
        Draft::Boat(_, thread) => crate::remote::draft_changed(l, thread),
    }
    l.focus();
}

fn template(s: &mut Workspace, draft: &Draft, name: &str) {
    edit(live_mut(s), draft, |editor| {
        editor.set_caret(0);
        editor.insert(&format!("/{name} "));
        editor.set_caret(editor.text.len());
    });
}

pub(super) fn items(s: &Workspace, draft: &Draft, kind: Kind) -> Vec<Item> {
    let l = live(s);
    match kind {
        Kind::Templates => {
            let Some(target) = super::template_target(l) else {
                return vec![];
            };
            l.app
                .templates
                .items(&target)
                .iter()
                .map(|t| {
                    let name = t.name.clone();
                    let owner = draft.clone();
                    Item::new(
                        format!("template-{name}"),
                        format!("/{name}"),
                        &t.description,
                        move |s, _| template(s, &owner, &name),
                    )
                })
                .collect()
        }
        Kind::Permissions => {
            let current = match *draft {
                Draft::Session(i) => l.app.sessions[i].options.permissions.unwrap_or_default(),
                Draft::Home(_) => l.app.home_options().permissions.unwrap_or_default(),
                Draft::Boat(..) => return vec![],
            };
            let owner = draft.clone();
            CodexPermissions::ALL
                .into_iter()
                .map(|p| {
                    let owner = owner.clone();
                    let blocked = p == CodexPermissions::FullAccess
                        && !super::projects::bindings(l, draft).is_empty();
                    Item::new(
                        format!("permission-{}", p.as_str()),
                        p.label(),
                        if blocked {
                            "Remove additional projects first"
                        } else {
                            p.description()
                        },
                        move |s, _| match owner {
                            Draft::Session(i) => live_mut(s).app.set_permissions(i, p),
                            Draft::Home(_) => live_mut(s).app.set_home_permissions(p),
                            Draft::Boat(..) => {}
                        },
                    )
                    .current(current == p)
                    .enabled(!blocked)
                })
                .collect()
        }
        _ => {
            let mut items = vec![];
            let editable = draft.editable(l);
            {
                let owner = draft.clone();
                items.push(
                    Item::new(
                        "composer-attach-file",
                        "Attach a file…",
                        "Add a snapshot from this checkout",
                        move |s, tx| attach(s, tx, &owner),
                    )
                    .enabled(editable && draft.project(l).is_some()),
                );
            }
            if super::projects::supported(l, draft) {
                let working = matches!(draft, Draft::Session(i) if l.app.sessions[*i].working());
                let count = super::projects::bindings(l, draft).len();
                items.push(
                    Item::new(
                        "composer-add-projects",
                        if count > 0 {
                            "Session projects…"
                        } else {
                            "Add projects…"
                        },
                        "Add projects or choose a saved group",
                        |s, _| open(s, Kind::Projects),
                    )
                    .enabled(editable && !working),
                );
            }
            items.push(
                Item::new(
                    "composer-templates",
                    "Prompt templates",
                    "Use a saved prompt",
                    |s, _| open(s, Kind::Templates),
                )
                .enabled(editable && draft.project(l).is_some()),
            );
            if matches!(draft, Draft::Session(_) | Draft::Home(_))
                && draft.provider(l) == Provider::Codex
            {
                items.push(
                    Item::new(
                        "permissions-trigger",
                        "Permissions",
                        "Approval and sandbox policy",
                        |s, _| open(s, Kind::Permissions),
                    )
                    .enabled(editable),
                );
            }
            if !l.composer.hex_available {
                items.push(Item::new(
                    "voice-setup",
                    "Set up voice notes…",
                    "Get Hex for local transcription",
                    |_, tx| {
                        let _ = tx.open_url("https://github.com/anomalyco/hex#downloads");
                    },
                ));
            }
            items.push(Item::new(
                "composer-command-palette",
                "Workspace actions…",
                "Search commands and shortcuts",
                |s, _| crate::palette::open(s),
            ));
            items
        }
    }
}
