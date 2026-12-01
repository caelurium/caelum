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
    Swarm(usize, Scope, crate::swarm::ModelTarget),
    Defaults(Scope),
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
                if l.commands.side_owner == Some(i) || crate::questions::active(l, i).is_some() {
                    return None;
                }
                Some(Self::Session(i, l.app.sessions[i].scope.clone()))
            }
            Screen::Swarm if !l.swarm.is_creating() => {
                let i = crate::split::composer_target(l)?;
                if l.commands.side_owner == Some(i) || crate::questions::active(l, i).is_some() {
                    return None;
                }
                Some(Self::Session(i, l.app.sessions[i].scope.clone()))
            }
            _ => None,
        }
    }

    pub(super) fn active(&self, l: &Live) -> bool {
        match self {
            Self::Swarm(..) => l.panels.overlay().is_none() && self.editable(l),
            Self::Defaults(scope) => {
                l.panels.overlay() == Some(Screen::Settings)
                    && crate::settings::provider_project(l).as_ref() == Some(&scope.project)
            }
            _ => {
                l.panels.overlay().is_none()
                    && Self::composer(l).as_ref() == Some(self)
                    && self.editable(l)
            }
        }
    }

    pub(super) fn editable(&self, l: &Live) -> bool {
        match self {
            Self::Swarm(i, scope, target) => {
                l.panels.screen == Screen::Swarm
                    && l.app.selected == Some(*i)
                    && l.app
                        .sessions
                        .get(*i)
                        .is_some_and(|_| &crate::swarm::catalogue(l, *i, *target) == scope)
                    && l.swarm.accepts_model(*i, *target)
            }
            Self::Home(..) => l.app.home_project_available(),
            Self::Session(i, _) => l
                .app
                .sessions
                .get(*i)
                .is_some_and(|s| !s.archived() && !s.forgotten() && !s.archiving()),
            Self::Boat { checkout, .. } => l.app.can_switch_vm_thread(checkout),
            Self::Defaults(_) => true,
        }
    }

    pub(super) fn source(&self) -> Source {
        match self {
            Self::Home(s, _) | Self::Session(_, s) | Self::Swarm(_, s, _) | Self::Defaults(s) => {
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
                .available_providers(Some(&s.project))
                .into_iter()
                .map(|provider| {
                    Source::Native(Scope {
                        provider,
                        project: s.project.clone(),
                    })
                })
                .collect(),
            Self::Boat { checkout, .. } => VmProvider::CHOICES
                .iter()
                .map(|&p| Source::Boat(checkout.clone(), p))
                .collect(),
            Self::Defaults(_) | Self::Swarm(..) => vec![],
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
                    Self::Defaults(_) | Self::Swarm(..) => false,
                    _ => true,
                })
    }

    pub(super) fn options(&self, l: &Live) -> Options {
        match self {
            Self::Home(..) => l.app.home_options(),
            Self::Swarm(i, _, target) => Options {
                model: if *target == crate::swarm::ModelTarget::Orchestrator {
                    l.app.sessions[*i].options.model.clone()
                } else {
                    l.swarm.model(*target).cloned()
                },
                effort: if *target == crate::swarm::ModelTarget::Orchestrator {
                    l.app.sessions[*i].options.effort.clone()
                } else {
                    None
                },
                ..Default::default()
            },
            Self::Session(i, _) => l.app.sessions[*i].options.clone(),
            Self::Defaults(scope) => l.app.provider_options(scope).cloned().unwrap_or_default(),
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

    pub(super) fn model_trigger(&self) -> &'static str {
        match self {
            Self::Home(..) => "home-model-trigger",
            Self::Session(..) => "model-trigger",
            Self::Swarm(_, _, target) => target.anchor(),
            Self::Defaults(_) => "settings-model-trigger",
            Self::Boat { .. } => "vm-model-trigger",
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
            Self::Defaults(_) | Self::Swarm(..) => self.model_trigger().into(),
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
                if let Self::Swarm(i, _, target) = self {
                    crate::swarm::set_model(
                        l,
                        *i,
                        *target,
                        caelum_core::application::swarm::Model { id: model, effort },
                    );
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
