use super::Workspace;
use crate::{
    application::{Options, Provider, Scope},
    remote::{native::checkout_id, ProviderDefaults, VmProvider},
};

impl Workspace {
    fn vm_defaults_mut(&mut self, id: &str) -> Option<&mut ProviderDefaults> {
        let checkout = self.remote.saved.checkouts.get_mut(id)?;
        Some(checkout.defaults.get_or_insert_default())
    }

    pub fn default_provider_for(&self, project: Option<&str>) -> Provider {
        if project.and_then(checkout_id).is_some() {
            Provider::for_project(project)[0]
        } else {
            let available = self.available_providers(project);
            if available.is_empty() || available.contains(&self.preferences.default_provider) {
                self.preferences.default_provider
            } else {
                available[0]
            }
        }
    }

    pub fn set_default_provider_for(&mut self, project: Option<&str>, provider: Provider) {
        if project.and_then(checkout_id).is_none() {
            let available = self.available_providers(project);
            if available.is_empty() || available.contains(&provider) {
                self.preferences.default_provider = provider;
            }
        }
    }

    pub fn provider_options(&self, scope: &Scope) -> Option<&Options> {
        let options = match checkout_id(&scope.project) {
            Some(id) => {
                &self
                    .remote
                    .saved
                    .checkouts
                    .get(id)?
                    .defaults
                    .as_ref()?
                    .options
            }
            None => &self.preferences.providers,
        };
        options.get(scope.provider.as_str())
    }

    fn options_at(
        &mut self,
        scope: &Scope,
    ) -> Option<&mut std::collections::BTreeMap<String, Options>> {
        Some(match checkout_id(&scope.project) {
            Some(id) => &mut self.vm_defaults_mut(id)?.options,
            None => &mut self.preferences.providers,
        })
    }

    pub fn edit_provider_options(&mut self, scope: &Scope, edit: impl FnOnce(&mut Options)) {
        if let Some(options) = self.options_at(scope) {
            edit(options.entry(scope.provider.as_str().into()).or_default());
        }
    }

    pub fn reset_provider_options(&mut self, scope: &Scope) {
        if let Some(options) = self.options_at(scope) {
            options.remove(scope.provider.as_str());
        }
    }

    pub fn favorite_models(&self, scope: &Scope) -> Option<&[String]> {
        self.catalogue_favorites(checkout_id(&scope.project), scope.provider.as_str())
    }

    /// Boat's public model IDs are distinct from the native catalogue on the same VM.
    pub fn vm_favorite_models(&self, id: &str, provider: VmProvider) -> Option<&[String]> {
        self.catalogue_favorites(Some(id), &format!("boat:{}", provider.as_str()))
    }

    fn catalogue_favorites(&self, checkout: Option<&str>, provider: &str) -> Option<&[String]> {
        let favorites = match checkout {
            Some(id) => {
                &self
                    .remote
                    .saved
                    .checkouts
                    .get(id)?
                    .defaults
                    .as_ref()?
                    .favorites
            }
            None => &self.preferences.favorite_models,
        };
        favorites.get(provider).map(Vec::as_slice)
    }

    pub fn toggle_favorite_model(&mut self, scope: &Scope, model: &str) {
        self.toggle_catalogue_favorite(checkout_id(&scope.project), scope.provider.as_str(), model);
    }

    pub fn toggle_vm_favorite_model(&mut self, id: &str, provider: VmProvider, model: &str) {
        self.toggle_catalogue_favorite(Some(id), &format!("boat:{}", provider.as_str()), model)
    }

    fn toggle_catalogue_favorite(&mut self, checkout: Option<&str>, provider: &str, model: &str) {
        let favorites = match checkout {
            Some(id) => {
                let Some(d) = self.vm_defaults_mut(id) else {
                    return;
                };
                &mut d.favorites
            }
            None => &mut self.preferences.favorite_models,
        };
        let list = favorites.entry(provider.into()).or_default();
        if list.iter().any(|s| s == model) {
            list.retain(|s| s != model);
        } else {
            list.push(model.into());
        }
    }
}
