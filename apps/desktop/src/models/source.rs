use crate::live::Live;
use caelum_core::{
    application::{Scope, Workspace},
    remote::{ModelCatalogue, VmProvider},
};
use caelum_protocol::ProviderModelChoice;

#[derive(Clone, PartialEq, Eq)]
pub(super) enum Source {
    Native(Scope),
    Boat(String, VmProvider),
}

impl Source {
    pub(super) fn id(&self) -> &'static str {
        match self {
            Self::Native(s) => s.provider.as_str(),
            Self::Boat(_, p) => p.as_str(),
        }
    }

    pub(super) fn name(&self) -> &'static str {
        match self {
            Self::Native(s) => s.provider.name(),
            Self::Boat(_, p) => p.name(),
        }
    }

    pub(super) fn models<'a>(&self, app: &'a Workspace) -> &'a [ProviderModelChoice] {
        match self {
            Self::Native(scope) => app.choices.get(scope).map(|c| c.models.as_slice()),
            Self::Boat(_, p) => match &app.remote.models {
                ModelCatalogue::Ready(lists) => lists.get(p).map(|list| list.as_ref()),
                _ => None,
            },
        }
        .unwrap_or_default()
    }

    pub(super) fn default_model<'a>(&self, app: &'a Workspace) -> Option<&'a str> {
        match self {
            Self::Native(scope) => app.choices.get(scope)?.default_model.as_deref(),
            Self::Boat(..) => None,
        }
    }

    pub(super) fn model<'a>(
        &self,
        app: &'a Workspace,
        id: &str,
    ) -> Option<&'a ProviderModelChoice> {
        let id = if id.is_empty() {
            self.default_model(app)?
        } else {
            id
        };
        self.models(app).iter().find(|m| m.id == id)
    }

    pub(super) fn refresh(&self, app: &mut Workspace) {
        match self {
            Self::Native(scope) if scope.provider_available() && self.models(app).is_empty() => {
                app.enable_personal_lane(scope);
                app.refresh_choices_for(scope.clone())
            }
            Self::Boat(..) if !matches!(app.remote.models, ModelCatalogue::Ready(_)) => {
                app.refresh_vm_models()
            }
            _ => {}
        }
    }

    pub(super) fn refresh_providers(&self, l: &mut Live) {
        if matches!(self, Self::Native(scope) if caelum_core::remote::native::checkout_id(&scope.project).is_none())
        {
            l.refresh_installed_providers();
        }
    }

    pub(super) fn notice<'a>(&self, app: &'a Workspace) -> Option<&'a str> {
        match self {
            Self::Native(scope) => app.notices.get(scope).map(String::as_str),
            Self::Boat(..) => match &app.remote.models {
                ModelCatalogue::Failed(e) => Some(e),
                ModelCatalogue::Loading(_) | ModelCatalogue::Unloaded => {
                    Some("Loading Boat models…")
                }
                ModelCatalogue::Ready(_) => None,
            },
        }
    }

    pub(super) fn favorites<'a>(&self, app: &'a Workspace) -> Option<&'a [String]> {
        match self {
            Self::Native(scope) => app.favorite_models(scope),
            Self::Boat(id, p) => app.vm_favorite_models(id, *p),
        }
    }

    pub(super) fn star(&self, l: &mut Live, model: &str) {
        match self {
            Self::Native(scope) => l.app.toggle_favorite_model(scope, model),
            Self::Boat(id, p) => l.app.toggle_vm_favorite_model(id, *p, model),
        }
    }
}
