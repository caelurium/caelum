use super::source::Source;
use crate::{composer::chrome::Draft, live::Live, panels::Screen};
use caelum_core::{
    application::{Options, Provider, Scope},
    remote::VmProvider,
};
use caelum_protocol::{ModelServiceTier, ProviderModelChoice};
use std::borrow::Cow;

#[derive(Clone, PartialEq, Eq)]
pub(super) enum Owner {
    Home(Scope, u64),
    Session(usize, Scope),
    Defaults(Scope),
    Focus(Scope),
    Subagent(Scope, String),
    Boat {
        checkout: String,
        thread: String,
        provider: VmProvider,
        model: Option<String>,
    },
}

impl Owner {
    pub(super) fn composer(l: &Live) -> Option<Self> {
        match Draft::current(l)? {
            Draft::Home(generation) => Some(Self::Home(l.app.home_scope()?, generation)),
            Draft::Boat(checkout, key) => {
                let thread = &l.app.remote.saved.checkouts.get(&checkout)?.thread;
                Some(Self::Boat {
                    checkout,
                    thread: key,
                    provider: thread.provider,
                    model: thread.model.clone(),
                })
            }
            Draft::Session(i) => {
                if l.commands.side_editors.contains_key(&i)
                    || crate::questions::active(l, i).is_some()
                {
                    return None;
                }
                Some(Self::Session(i, l.app.sessions[i].scope.clone()))
            }
        }
    }

    pub(super) fn active(&self, l: &Live) -> bool {
        match self {
            Self::Defaults(scope) | Self::Focus(scope) | Self::Subagent(scope, _) => {
                l.panels.overlay() == Some(Screen::Settings)
                    && crate::settings::provider_project(l).as_ref() == Some(&scope.project)
            }
            _ => !l.base_obscured() && Self::composer(l).as_ref() == Some(self) && self.editable(l),
        }
    }

    pub(super) fn editable(&self, l: &Live) -> bool {
        match self {
            Self::Home(..) => l.app.home_project_available(),
            Self::Session(i, _) => Draft::Session(*i).editable(l),
            Self::Boat { checkout, .. } => l.app.can_switch_vm_thread(checkout),
            Self::Defaults(_) | Self::Focus(_) | Self::Subagent(..) => true,
        }
    }

    pub(super) fn source(&self) -> Source {
        match self {
            Self::Home(s, _)
            | Self::Session(_, s)
            | Self::Defaults(s)
            | Self::Focus(s)
            | Self::Subagent(s, _) => Source::Native(s.clone()),
            Self::Boat {
                checkout, provider, ..
            } => Source::Boat(checkout.clone(), *provider),
        }
    }

    pub(super) fn owns(&self, source: &Source) -> bool {
        match (self, source) {
            (
                Self::Boat {
                    checkout, provider, ..
                },
                Source::Boat(id, p),
            ) => checkout == id && provider == p,
            (
                Self::Home(s, _)
                | Self::Session(_, s)
                | Self::Defaults(s)
                | Self::Focus(s)
                | Self::Subagent(s, _),
                Source::Native(scope),
            ) => s == scope,
            _ => false,
        }
    }

    pub(super) fn settings(&self) -> bool {
        matches!(
            self,
            Self::Defaults(_) | Self::Focus(_) | Self::Subagent(..)
        )
    }

    pub(super) fn tabs(&self, l: &Live) -> Vec<Source> {
        let mut tabs = match self {
            Self::Session(_, s) | Self::Home(s, _) => l
                .app
                .composer_scopes(&s.project)
                .into_iter()
                .map(Source::Native)
                .collect(),
            Self::Boat { checkout, .. } => VmProvider::CHOICES
                .iter()
                .map(|&p| Source::Boat(checkout.clone(), p))
                .collect(),
            Self::Defaults(_) | Self::Focus(_) | Self::Subagent(..) => vec![],
        };
        if !tabs.iter().any(|tab| self.owns(tab)) {
            tabs.push(self.source());
        }
        tabs
    }

    fn can_switch(&self, l: &Live) -> bool {
        match self {
            Self::Session(i, _) => l.app.can_switch_provider(*i),
            Self::Defaults(_) | Self::Focus(_) | Self::Subagent(..) => false,
            _ => true,
        }
    }

    pub(super) fn tab_states(&self, l: &Live) -> impl Iterator<Item = (Source, bool)> {
        let tabs = self.tabs(l);
        let switch = tabs.len() > 1 && self.can_switch(l);
        tabs.into_iter().map(move |tab| {
            let enabled = switch || self.owns(&tab);
            (tab, enabled)
        })
    }

    pub(super) fn can_browse(&self, l: &Live, source: &Source) -> bool {
        self.owns(source) || (self.tabs(l).contains(source) && self.can_switch(l))
    }

    pub(super) fn options(&self, l: &Live) -> Options {
        self.read_options(l).into_owned()
    }

    pub(super) fn read_options<'a>(&self, l: &'a Live) -> Cow<'a, Options> {
        Cow::Owned(match self {
            Self::Home(..) => l.app.home_options(),
            Self::Session(i, _) => return Cow::Borrowed(&l.app.sessions[*i].options),
            Self::Defaults(scope) => {
                return l
                    .app
                    .provider_options(scope)
                    .map(Cow::Borrowed)
                    .unwrap_or_default();
            }
            Self::Focus(scope) => Options {
                model: l.app.focus_model(scope).map(str::to_owned),
                ..Default::default()
            },
            Self::Subagent(scope, agent) => l
                .app
                .choices
                .get(scope)
                .and_then(|c| c.subagents.iter().find(|a| a.id == *agent))
                .map(|a| Options {
                    model: a.model.clone(),
                    effort: a.effort.clone(),
                    ..Default::default()
                })
                .unwrap_or_default(),
            Self::Boat { checkout, .. } => {
                let thread = &l.app.remote.saved.checkouts[checkout].thread;
                Options {
                    model: thread.model.clone(),
                    effort: thread.effort.clone(),
                    ..Default::default()
                }
            }
        })
    }

    pub(super) fn defaults_saved(&self, l: &Live) -> bool {
        let Self::Session(i, scope) = self else {
            return false;
        };
        let current = &l.app.sessions[*i].options;
        let remote = caelum_core::remote::native::checkout_id(&scope.project).is_some();
        (remote || l.app.preferences.default_provider == scope.provider)
            && l.app.provider_options(scope).is_some_and(|saved| {
                saved.model == current.model
                    && saved.effort == current.effort
                    && saved.service_tier == current.service_tier
                    && saved.agent == current.agent
            })
    }

    fn browsing_current(&self, l: &Live) -> bool {
        self.active(l)
            && l.models
                .browsing()
                .is_some_and(|(owner, tab)| owner == self && self.owns(tab))
    }

    pub(super) fn save_defaults(&self, l: &mut Live) {
        let Self::Session(i, scope) = self else {
            return;
        };
        if !self.browsing_current(l) {
            return;
        }
        // Permissions have their own setting. Never promote a session override.
        let options = l.app.sessions[*i].options.clone();
        if !scope.provider_available()
            || options
                .model
                .as_ref()
                .is_some_and(|id| !self.source().models(&l.app).iter().any(|m| &m.id == id))
        {
            return;
        }
        l.app.edit_provider_options(scope, |saved| {
            saved.model = options.model;
            saved.effort = options.effort;
            saved.service_tier = options.service_tier;
            saved.agent = options.agent;
        });
        l.app
            .set_default_provider_for(Some(&scope.project), scope.provider);
        l.models.query.focused = true;
    }

    pub(super) fn supports_fast_mode(&self) -> bool {
        matches!(self, Self::Home(scope, _) | Self::Session(_, scope)
            if scope.provider == Provider::Codex)
    }

    pub(super) fn fast_mode<'a>(&self, l: &'a Live) -> Option<(&'a ModelServiceTier, bool)> {
        if !self.supports_fast_mode() {
            return None;
        }
        let options = self.read_options(l);
        let (_, source) = l.models.browsing()?;
        let model = source.model(&l.app, options.model.as_deref().unwrap_or_default())?;
        Self::fast_tier(model, &options)
    }

    pub(super) fn fast_tier<'a>(
        model: &'a ProviderModelChoice,
        options: &Options,
    ) -> Option<(&'a ModelServiceTier, bool)> {
        let fast = model.service_tiers.iter().find(|tier| tier.is_fast())?;
        let tier = options
            .service_tier
            .as_deref()
            .or(model.default_service_tier.as_deref())
            .and_then(|id| model.service_tier_id(id));
        Some((fast, tier == Some(fast.id.as_str())))
    }

    pub(super) fn toggle_fast_mode(&self, l: &mut Live) {
        if !self.browsing_current(l) {
            return;
        }
        let Some((fast, enabled)) = self.fast_mode(l) else {
            return;
        };
        let tier = Some(if enabled {
            "default".into()
        } else {
            fast.id.clone()
        });
        match self {
            Self::Session(i, _) => {
                l.app.sessions[*i].options.service_tier = tier;
                l.app.options_changed(*i);
            }
            Self::Home(scope, _) => {
                let mut options = l.app.home_options();
                options.service_tier = tier;
                l.app.home.draft.options = options;
                l.app.home.draft.provider = Some(scope.provider);
            }
            _ => return,
        }
        l.schedule();
    }

    pub(super) fn model_trigger(&self) -> String {
        match self {
            Self::Home(..) => "home-model-trigger".into(),
            Self::Session(..) => "model-trigger".into(),
            Self::Defaults(_) => "settings-model-trigger".into(),
            Self::Focus(_) => "settings-focus-model-trigger".into(),
            Self::Subagent(_, agent) => format!("settings-subagent-{agent}-trigger"),
            Self::Boat { .. } => "vm-model-trigger".into(),
        }
    }

    pub(super) fn editor_key(&self) -> String {
        match self {
            Self::Home(..) => "home-draft".into(),
            Self::Session(i, _) => format!("live-draft-{i}"),
            Self::Boat { thread, .. } => format!("remote-draft-{thread}"),
            Self::Defaults(_) | Self::Focus(_) | Self::Subagent(..) => self.model_trigger(),
        }
    }

    fn select_source(&self, l: &mut Live, source: &Source) -> bool {
        if !self.active(l) || !self.can_browse(l, source) {
            return false;
        }
        if self.owns(source) {
            return true;
        }
        match (self, source) {
            (Self::Home(..), Source::Native(scope)) => {
                l.app.home_set_provider(scope.provider);
                l.app.home_provider() == scope.provider
            }
            (Self::Session(i, _), Source::Native(scope)) => {
                l.app.switch_provider(*i, scope.provider)
            }
            (
                Self::Boat {
                    checkout, thread, ..
                },
                Source::Boat(_, p),
            ) => l.app.set_vm_provider(checkout, thread, *p),
            _ => false,
        }
    }

    pub(super) fn choose(&self, l: &mut Live, source: &Source, id: &str) -> bool {
        if (!id.is_empty() && !source.models(&l.app).iter().any(|m| m.id == id))
            || matches!(source, Source::Native(scope) if !scope.provider_available())
            || !self.select_source(l, source)
        {
            return false;
        }
        let model = (!id.is_empty()).then(|| id.to_owned());
        if !self.settings() && self.owns(source) && self.read_options(l).model == model {
            // Confirming the highlighted model must not reset its effort.
            return true;
        }
        match (self, source) {
            (
                Self::Boat {
                    checkout, thread, ..
                },
                Source::Boat(_, p),
            ) => {
                l.app.set_vm_model(checkout, thread, *p, model.as_deref());
            }
            (_, Source::Native(scope)) => {
                if matches!(self, Self::Focus(_)) {
                    l.app.set_focus_model(scope, model);
                    l.schedule();
                    return true;
                }
                let model = model.or_else(|| {
                    matches!(self, Self::Session(..))
                        .then(|| source.default_model(&l.app).map(str::to_owned))
                        .flatten()
                });
                let choice = model.as_deref().and_then(|id| source.model(&l.app, id));
                let effort = choice.and_then(|m| m.default_effort.clone());
                let tier = choice.and_then(|m| m.default_service_tier.clone());
                if let Self::Subagent(_, agent) = self {
                    l.app
                        .set_subagent_model(scope.clone(), agent.clone(), model, effort);
                    l.schedule();
                    return true;
                }
                let update = |o: &mut Options| {
                    o.model = model;
                    o.effort = effort;
                    o.service_tier = tier;
                };
                match self {
                    Self::Home(..) => {
                        let mut options = l.app.home_options();
                        update(&mut options);
                        l.app.home.draft.provider = Some(scope.provider);
                        l.app.home.draft.options = options;
                    }
                    Self::Session(i, _) => {
                        update(&mut l.app.sessions[*i].options);
                        l.app.options_changed(*i);
                        l.schedule();
                    }
                    Self::Defaults(_) => l.app.edit_provider_options(scope, update),
                    _ => {}
                }
            }
            _ => return false,
        }
        true
    }
}
