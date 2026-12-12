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
            Self::Boat(..) => true,
        }
    }

    /// The focused draft can differ from the primary tab even within one checkout.
    pub(crate) fn for_file(l: &Live, project: &str) -> Option<Self> {
        let owner = Self::current(l).or_else(|| l.app.selected.map(Self::Session))?;
        (!matches!(owner, Self::Boat(..)) && owner.project(l) == Some(project) && owner.editable(l))
            .then_some(owner)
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
            Self::Boat(..) => {}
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
        Draft::Boat(..) => {}
    }
}

fn template(s: &mut Workspace, draft: &Draft, name: &str) {
    let l = live_mut(s);
    let editor = match draft {
        Draft::Session(i) => &mut l.drafts[*i],
        Draft::Home(_) => &mut l.home.editor,
        Draft::Boat(_, thread) => {
            let Some(e) = crate::remote::draft_editor_mut(l, thread) else {
                return;
            };
            e
        }
    };
    editor.set_caret(0);
    editor.insert(&format!("/{name} "));
    editor.set_caret(editor.text.len());
    let text = editor.text.clone();
    match draft {
        Draft::Home(_) => l.app.home.draft.text = text,
        Draft::Session(i) => l.app.sessions[*i].sync_draft_text(&text),
        Draft::Boat(id, _) => {
            l.app
                .remote
                .saved
                .checkouts
                .get_mut(id)
                .unwrap()
                .thread
                .draft = text
        }
    }
    l.focus();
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
            let Draft::Session(i) = *draft else {
                return vec![];
            };
            CodexPermissions::ALL
                .into_iter()
                .map(|p| {
                    Item::new(
                        format!("permission-{}", p.as_str()),
                        p.label(),
                        p.description(),
                        move |s, _| live_mut(s).app.set_permissions(i, p),
                    )
                    .current(l.app.sessions[i].options.permissions.unwrap_or_default() == p)
                })
                .collect()
        }
        _ => {
            let mut items = vec![];
            let editable = draft.editable(l);
            if !matches!(draft, Draft::Boat(..)) {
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
            items.push(
                Item::new(
                    "composer-templates",
                    "Prompt templates",
                    "Use a saved prompt",
                    |s, _| open(s, Kind::Templates),
                )
                .enabled(editable && draft.project(l).is_some()),
            );
            if matches!(draft, Draft::Session(_))
                && draft.checkout(l).is_some()
                && draft.provider(l) == Provider::Codex
            {
                items.push(
                    Item::new(
                        "permissions-trigger",
                        "Permissions",
                        "Approval and sandbox policy for this VM",
                        |s, _| open(s, Kind::Permissions),
                    )
                    .enabled(editable),
                );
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
