use super::menu::{Section, command_args};
use super::{Choice, EditorOwner};
use crate::live::Live;
use caelum_core::{application::commands::COMMANDS, templates::Target};

pub(super) fn choices(l: &Live, owner: &EditorOwner, query: &str) -> Vec<Choice> {
    let Some(target) = owner.target(l) else {
        return vec![];
    };
    let project = match &target {
        Target::Checkout(p) | Target::Boat(p) => p,
    };
    let make = |name: &str, detail: &str, args: &str, section: Section| Choice {
        title: format!("/{name}"),
        value: name.into(),
        detail: detail.into(),
        section,
        hint: if !args.is_empty() {
            args.into()
        } else if section == Section::Templates {
            "Insert".into()
        } else {
            "Run".into()
        },
        project: project.clone(),
    };
    let session = owner.index().map(|i| &l.app.sessions[i]);
    let mut items = Vec::new();
    if let Some(session) = session {
        items.extend(
            COMMANDS
                .iter()
                .filter(|(_, _, c)| c.available(session.scope.provider))
                .map(|(n, d, c)| make(n, d, command_args(*c), Section::Commands)),
        );
    } else if matches!(owner, EditorOwner::Boat { .. }) {
        items.extend(
            COMMANDS
                .iter()
                .filter(|(_, _, c)| c.workspace_command())
                .map(|(n, d, c)| make(n, d, command_args(*c), Section::Commands)),
        );
    }
    items.extend(l.app.templates.items(&target).iter().map(|t| {
        make(
            &t.name,
            &t.description,
            &t.argument_hint,
            Section::Templates,
        )
    }));
    if let Some(index) = owner.index() {
        for c in l.app.commands_for(index) {
            if !items.iter().any(|i| i.value == c.name) {
                items.push(make(
                    &c.name,
                    c.description.as_deref().unwrap_or_default(),
                    "",
                    Section::Custom,
                ));
            }
        }
    }
    items.retain(|i| {
        format!("{} {}", i.value, i.detail)
            .to_lowercase()
            .contains(query)
    });
    items.sort_by(|a, b| {
        a.section
            .cmp(&b.section)
            .then_with(|| (a.value != query).cmp(&(b.value != query)))
    });
    items
}
