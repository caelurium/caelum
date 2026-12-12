use super::source::Source;
use crate::{live::Live, panels::Screen};
use caelum_core::{
    application::{Options, Scope},
    remote::VmProvider,
};

#[derive(Clone, PartialEq, Eq)]
pub(super) enum Owner {
    Home(Scope, u64),
    Session(usize, Scope),
    Defaults(Scope),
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
        match l.panels.screen {
            Screen::Home => Some(Self::Home(l.app.home_scope()?, l.app.home.generation())),
            Screen::Remote => {
                let checkout = l.app.remote.saved.selected.as_ref()?;
                let thread = &l.app.remote.saved.checkouts.get(checkout)?.thread;
                Some(Self::Boat {
                    checkout: checkout.clone(),
                    thread: thread.editor_key(checkout).into(),
                    provider: thread.provider,
                    model: thread.model.clone(),
                })
            }
            Screen::Conversation => {
                let i = crate::split::composer_target(l)?;
                if l.commands.side_editors.contains_key(&i)
                    || crate::questions::active(l, i).is_some()
                {
                    return None;
                }
                Some(Self::Session(i, l.app.sessions[i].scope.clone()))
            }
            _ => None,
        }
    }

    pub(super) fn active(&self, l: &Live) -> bool {
        match self {
            Self::Defaults(scope) | Self::Subagent(scope, _) => {
                l.panels.overlay() == Some(Screen::Settings)
                    && crate::settings::provider_project(l).as_ref() == Some(&scope.project)
            }
            _ => !l.base_obscured() && Self::composer(l).as_ref() == Some(self) && self.editable(l),
        }
    }

    pub(super) fn editable(&self, l: &Live) -> bool {
        match self {
            Self::Home(..) => l.app.home_project_available(),
            Self::Session(i, _) => l
                .app
                .sessions
                .get(*i)
                .is_some_and(|s| !s.archived() && !s.forgotten() && !s.archiving()),
            Self::Boat { checkout, .. } => l.app.can_switch_vm_thread(checkout),
            Self::Defaults(_) | Self::Subagent(..) => true,
        }
    }

    pub(super) fn source(&self) -> Source {
        match self {
            Self::Home(s, _) | Self::Session(_, s) | Self::Defaults(s) | Self::Subagent(s, _) => {
                Source::Native(s.clone())
            }
            Self::Boat {
                checkout, provider, ..
            } => Source::Boat(checkout.clone(), *provider),
        }
    }

    pub(super) fn providers(&self, l: &Live) -> Vec<Source> {
        match self {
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
            Self::Defaults(_) | Self::Subagent(..) => vec![],
        }
    }

    pub(super) fn tabs(&self, l: &Live) -> Vec<Source> {
        let mut tabs = self.providers(l);
        let current = self.source();
        if !tabs.contains(&current) {
            tabs.push(current);
        }
        tabs
    }

    pub(super) fn can_browse(&self, l: &Live, source: &Source) -> bool {
        self.source() == *source
            || (self.tabs(l).contains(source)
                && match self {
                    Self::Session(i, _) => l.app.can_switch_provider(*i),
                    Self::Defaults(_) | Self::Subagent(..) => false,
                    _ => true,
                })
    }

    pub(super) fn options(&self, l: &Live) -> Options {
        match self {
            Self::Home(..) => l.app.home_options(),
            Self::Session(i, _) => l.app.sessions[*i].options.clone(),
            Self::Defaults(scope) => l.app.provider_options(scope).cloned().unwrap_or_default(),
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
        }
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
                    && saved.agent == current.agent
            })
    }

    pub(super) fn save_defaults(&self, l: &mut Live) {
        let Self::Session(i, scope) = self else {
            return;
        };
        if !self.active(l)
            || !l
                .models
                .browsing()
                .is_some_and(|(owner, tab)| owner == self && *tab == self.source())
        {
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
            saved.agent = options.agent;
        });
        l.app
            .set_default_provider_for(Some(&scope.project), scope.provider);
        l.models.query.focused = true;
    }

    pub(super) fn model_trigger(&self) -> String {
        match self {
            Self::Home(..) => "home-model-trigger".into(),
            Self::Session(..) => "model-trigger".into(),
            Self::Defaults(_) => "settings-model-trigger".into(),
            Self::Subagent(_, agent) => format!("settings-subagent-{agent}-trigger"),
            Self::Boat { .. } => "vm-model-trigger".into(),
        }
    }

    pub(super) fn effort_trigger(&self) -> &'static str {
        match self {
            Self::Home(..) => "home-effort-trigger",
            Self::Boat { .. } => "vm-effort-trigger",
            _ => "effort-trigger",
        }
    }

    pub(super) fn editor_key(&self) -> String {
        match self {
            Self::Home(..) => "home-draft".into(),
            Self::Session(i, _) => format!("live-draft-{i}"),
            Self::Boat { thread, .. } => format!("remote-draft-{thread}"),
            Self::Defaults(_) | Self::Subagent(..) => self.model_trigger(),
        }
    }

    pub(super) fn select_source(&self, l: &mut Live, source: &Source) -> bool {
        if !self.active(l) || !self.can_browse(l, source) {
            return false;
        }
        if self.source() == *source {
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

    pub(super) fn choose(&self, l: &mut Live, source: &Source, id: &str) {
        if (!id.is_empty() && !source.models(&l.app).iter().any(|m| m.id == id))
            || !self.select_source(l, source)
        {
            return;
        }
        let model = (!id.is_empty()).then(|| id.to_owned());
        match (self, source) {
            (
                Self::Boat {
                    checkout, thread, ..
                },
                Source::Boat(_, p),
            ) => {
                l.app.set_vm_model(checkout, thread, *p, model.as_deref());
            }
            (_, Source::Native(scope)) if scope.provider_available() => {
                let model = model.or_else(|| {
                    matches!(self, Self::Session(..))
                        .then(|| source.default_model(&l.app).map(str::to_owned))
                        .flatten()
                });
                let effort = source
                    .models(&l.app)
                    .iter()
                    .find(|m| Some(&m.id) == model.as_ref())
                    .and_then(|m| m.default_effort.clone());
                if let Self::Subagent(_, agent) = self {
                    l.app
                        .set_subagent_model(scope.clone(), agent.clone(), model, effort);
                    l.schedule();
                    return;
                }
                let update = |o: &mut Options| {
                    o.model = model;
                    o.effort = effort;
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
            _ => {}
        }
    }
}
