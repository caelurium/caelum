//! Project handoffs stay in their checkout. A chat may target any available
//! checkout or another chat, preferring the current provider where possible.
use super::{Form, form};
use crate::{Workspace, live::live, ui};
use caelum_core::application::{Provider, Scope, Workspace as Application, handoff::Snapshot};
use rune::{El, row};
use rune_kit::Kit;

#[derive(Clone, PartialEq, Eq)]
pub(super) enum Target {
    Project(Scope),
    General(Provider),
}

impl Target {
    fn provider(&self) -> Provider {
        match self {
            Self::Project(scope) => scope.provider,
            Self::General(provider) => *provider,
        }
    }

    fn choices(app: &Application, project: Option<&str>) -> Vec<Self> {
        match project {
            Some(path) => app
                .composer_scopes(path)
                .into_iter()
                .map(Self::Project)
                .collect(),
            None => app
                .selectable_providers(None)
                .into_iter()
                .map(Self::General)
                .collect(),
        }
    }

    fn preferred(app: &Application, project: Option<&str>, provider: Provider) -> Option<Self> {
        Self::choices(app, project)
            .into_iter()
            .min_by_key(|target| target.provider() != provider)
    }

    pub(super) fn initial(app: &Application, source: &Snapshot) -> Option<Self> {
        let scope = &source.owner.scope;
        if !source.unbound {
            return app
                .composer_scopes(&scope.project)
                .into_iter()
                .min_by_key(|candidate| candidate != scope)
                .map(Self::Project);
        }
        let project = app
            .active_project
            .as_deref()
            .filter(|p| app.checkout_available(p))
            .or_else(|| {
                app.projects
                    .iter()
                    .find(|p| app.group_path(&p.path) == p.path && app.checkout_available(&p.path))
                    .or_else(|| {
                        app.projects
                            .iter()
                            .find(|p| app.checkout_available(&p.path))
                    })
                    .map(|p| p.path.as_str())
            });
        project
            .and_then(|p| Self::preferred(app, Some(p), scope.provider))
            .or_else(|| Self::preferred(app, None, scope.provider))
    }
}

impl Form {
    fn target_project(&self) -> Option<&str> {
        if !self.source.unbound {
            return Some(&self.source.owner.scope.project);
        }
        match &self.destination {
            Some(Target::Project(scope)) => Some(&scope.project),
            _ => None,
        }
    }

    pub(super) fn destination_row(&self, app: &Application, k: &Kit) -> El {
        let preferred = self
            .destination
            .as_ref()
            .map_or(self.source.owner.scope.provider, Target::provider);
        let current = self.target_project();
        let choice = |label: &str, path: Option<String>| {
            let key = format!("handoff-project-{}", path.as_deref().unwrap_or("general"));
            ui::segment(label, current == path.as_deref(), k)
                .key(key)
                .on_press(move |s: &mut Workspace| {
                    let target = Target::preferred(&live(s).app, path.as_deref(), preferred);
                    if let Some(f) = form(s) {
                        f.destination = target;
                        f.error = None;
                    }
                })
        };
        let projects = app
            .projects
            .iter()
            .filter(|p| app.checkout_available(&p.path))
            .map(|p| {
                choice(
                    &crate::checkouts::checkout_label(app, &p.path),
                    Some(p.path.clone()),
                )
            });
        row()
            .w_full()
            .center_y()
            .gap(12.)
            .child(ui::caption("Destination", k))
            .child(
                ui::segmented_track()
                    .label("Destination project")
                    .flex_wrap()
                    .children(projects)
                    .child(choice("Chats", None)),
            )
    }

    pub(super) fn provider_row(&self, app: &Application, k: &Kit) -> El {
        let choices = Target::choices(app, self.target_project())
            .into_iter()
            .map(|target| {
                let name = target.provider().name();
                ui::segment(name, self.destination.as_ref() == Some(&target), k)
                    .key(format!("handoff-provider-{name}"))
                    .on_press(move |s: &mut Workspace| {
                        if let Some(f) = form(s) {
                            f.destination = Some(target.clone());
                        }
                    })
            });
        row()
            .w_full()
            .center_y()
            .flex_wrap()
            .gap(12.)
            .child(ui::caption("New session", k))
            .child(
                ui::segmented_track()
                    .label("Destination provider")
                    .children(choices),
            )
    }
}
