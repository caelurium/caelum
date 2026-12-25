//! Provider defaults are shared locally and owned by a single checkout remotely.
use crate::{
    Workspace,
    live::{Live, live, live_mut},
    panels::Screen,
    remote, ui,
};
use caelum_core::{
    application::Scope,
    remote::native::{checkout_id, project_key},
};
use rune::{El, icon, row, text};
use rune_kit::{Kit, glyphs};

pub(super) fn workspace_project(l: &Live) -> Option<String> {
    match l.panels.screen {
        Screen::Home => l.app.home.draft.project.clone(),
        Screen::Conversation if l.managed_thread() => {
            l.app.remote.saved.selected.as_deref().map(project_key)
        }
        _ => crate::split::composer_target(l)
            .and_then(|i| l.app.sessions.get(i))
            .map(|s| s.scope.project.clone())
            .or_else(|| l.app.active_project.clone()),
    }
}

fn local_project(l: &Live) -> Option<&str> {
    [
        l.panels.settings_project.as_deref(),
        l.panels.settings_origin.as_deref(),
        l.app.active_project.as_deref(),
    ]
    .into_iter()
    .flatten()
    .chain(l.app.projects.iter().map(|p| p.path.as_str()))
    .find(|path| checkout_id(path).is_none())
}

pub(super) fn local_unavailable(l: &Live) -> bool {
    if l.app
        .services
        .installed_providers
        .as_ref()
        .is_some_and(|installed| !installed.contains(&l.panels.settings_provider))
    {
        return true;
    }
    !l.app.notices.is_empty()
        && local_project(l)
            .is_some_and(|project| l.app.notices.keys().any(|scope| scope.project == project))
}

pub(super) fn location(l: &Live, project: Option<&str>) -> String {
    let Some(project) = project.filter(|p| checkout_id(p).is_some()) else {
        return "Local machine".into();
    };
    let Some(checkout) = l.app.native_checkout(project) else {
        return "Remote checkout unavailable".into();
    };
    let kind = if checkout.ssh_machine_id().is_some() {
        "SSH"
    } else {
        "VM"
    };
    let machine =
        crate::checkouts::session_machine(l, project).unwrap_or_else(|| checkout.title().into());
    let folder = if checkout.root.is_some() {
        l.app.checkout_directory(project)
    } else {
        checkout.source.repository.as_str().into()
    };
    format!("Remote ({kind}) · {machine} · {folder}")
}

fn targets(l: &Live) -> Vec<(String, Option<String>)> {
    let mut entries = vec![(location(l, None), local_project(l).map(str::to_owned))];
    for (id, checkout) in &l.app.remote.saved.checkouts {
        if checkout.root.is_none() {
            continue;
        }
        // Keep the exact provider lane (and worktree) when returning to the
        // checkout that opened Settings. Other checkouts use their saved lane.
        let project = l
            .panels
            .settings_origin
            .as_ref()
            .filter(|p| checkout_id(p) == Some(id))
            .cloned()
            .unwrap_or_else(|| {
                if checkout.is_personal(id) {
                    project_key(&remote::native::personal_lane(&l.app, id, None))
                } else if checkout.opencode_runner {
                    remote::login::runner_project(id)
                } else {
                    project_key(id)
                }
            });
        let mut label = location(l, Some(&project));
        if entries.iter().any(|(name, _)| name == &label) {
            label.push_str(&format!(" · {id}"));
        }
        entries.push((label, Some(project)));
    }
    entries
}

fn switch(s: &mut Workspace, project: Option<String>) {
    let l = live_mut(s);
    if l.panels.settings_project == project {
        return;
    }
    l.panels.diagnostics = None;
    l.panels.settings_project = project.clone();
    let Some(project) = project else { return };
    let provider = super::settings_provider(l);
    let scope = Scope { project, provider };
    if !l.app.choices.contains_key(&scope)
        && !l.app.notices.contains_key(&scope)
        && l.app.project_accessible(&scope.project)
        && l.app
            .available_providers(Some(&scope.project))
            .contains(&provider)
    {
        l.app.refresh_choices_for(scope);
        l.schedule();
    }
}

pub(super) fn can_switch(l: &Live) -> bool {
    l.panels
        .settings_project
        .as_deref()
        .and_then(checkout_id)
        .is_some()
        || l.app
            .remote
            .saved
            .checkouts
            .values()
            .any(|c| c.root.is_some())
}

pub(super) fn selector(s: &Workspace, k: &Kit, layers: &mut Vec<El>) -> El {
    let l = live(s);
    let project = &l.panels.settings_project;
    let remote = project.as_deref().and_then(checkout_id).is_some();
    let face = move |k: &Kit, label: &str| {
        let glyph = if remote { &ui::SERVER } else { &ui::COMPUTER };
        row()
            .center_y()
            .gap(6.)
            .min_w(0.)
            .shrink()
            .child(icon(glyph, 14.).color(k.c.icon_muted).a11y_hidden())
            .child(
                text(label)
                    .key("settings-provider-location")
                    .font(k.ty.ui_medium)
                    .color(k.c.text_base)
                    .min_w(0.)
                    .shrink()
                    .truncate_middle(),
            )
    };
    let field = if !can_switch(l) {
        face(k, &location(l, None)).help("Provider defaults for all local projects")
    } else {
        let entries = targets(l);
        let label = entries
            .iter()
            .find(|(_, p)| p == project)
            .map(|(label, _)| label.clone())
            .unwrap_or_else(|| super::provider_location(l));
        let options: Vec<_> = entries.iter().map(|(label, _)| label.clone()).collect();
        super::picker_field(s, "provider-scope", &options, &label, move |s, value| {
            if let Some((_, project)) = entries.iter().find(|(label, _)| label == value) {
                switch(s, project.clone());
            }
        })
        .label("Provider scope")
        .compact_menu()
        .trigger_with(move |k, value, open| {
            k.interactive(
                face(k, value)
                    .px(8.)
                    .h(28.)
                    .radius(6.)
                    .fill(if open { k.c.hover } else { ui::tonal_fill(k) })
                    .child(
                        icon(&glyphs::CHEVRON_DOWN, 12.)
                            .color(k.c.icon_muted)
                            .a11y_hidden(),
                    ),
            )
            .press_on_return()
        })
        .build(k, layers)
    };
    row()
        .min_w(0.)
        .shrink()
        .center_y()
        .gap(10.)
        .child(ui::caption("Scope", k))
        .child(field)
}
