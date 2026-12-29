use super::{Filter, Owner, Source, brand::Brand};
use crate::{
    Workspace,
    live::{Live, live},
};
use std::{borrow::Cow, cmp::Ordering, fmt::Write};

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Group {
    Default,
    Favorites,
    Company(Cow<'static, str>),
    Unavailable,
}

impl Group {
    fn rank(&self) -> u8 {
        match self {
            Self::Default => 0,
            Self::Favorites => 1,
            Self::Company(_) => 2,
            Self::Unavailable => 3,
        }
    }

    pub(super) fn label(&self) -> &str {
        match self {
            Self::Default => "",
            Self::Favorites => "Favourites",
            Self::Company(name) => name,
            Self::Unavailable => "Unavailable",
        }
    }
}

pub(super) struct Model {
    pub source: Source,
    pub id: String,
    pub name: String,
    pub connection_id: String,
    pub connection: String,
    pub brand: Option<Brand>,
    context_window: Option<u64>,
    pub effort_count: usize,
    pub available: bool,
    pub current: bool,
    pub favorite: bool,
    pub group: Group,
}

impl Model {
    pub fn key(&self) -> (Source, String) {
        (self.source.clone(), self.id.clone())
    }

    pub(super) fn company(&self) -> &str {
        match &self.group {
            Group::Company(name) => name,
            Group::Favorites => self.brand.map(Brand::name).unwrap_or(&self.connection),
            Group::Default | Group::Unavailable => "",
        }
    }

    pub(super) fn context(&self) -> String {
        let mut label = String::new();
        self.append_context(&mut label);
        label
    }

    fn append_context(&self, text: &mut String) {
        let Some(size) = self.context_window else {
            return;
        };
        if size >= 1_000_000 {
            let millions = size as f64 / 1_000_000.0;
            write!(text, "{millions:.1}").unwrap();
            if text.ends_with(".0") {
                text.truncate(text.len() - 2);
            }
            text.push_str("M context");
        } else if size >= 1000 {
            write!(text, "{}K context", size / 1000).unwrap();
        } else {
            write!(text, "{size} context").unwrap();
        }
    }
}

fn compare_labels(a: &str, b: &str) -> Ordering {
    if a == b {
        Ordering::Equal
    } else if a.is_ascii() && b.is_ascii() {
        a.bytes()
            .map(|c| c.to_ascii_lowercase())
            .cmp(b.bytes().map(|c| c.to_ascii_lowercase()))
    } else {
        a.to_lowercase().cmp(&b.to_lowercase())
    }
}

fn sort(models: &mut [Model]) {
    models.sort_by(|a, b| {
        a.group
            .rank()
            .cmp(&b.group.rank())
            .then_with(|| compare_labels(a.group.label(), b.group.label()))
            .then_with(|| compare_labels(&a.name, &b.name))
            .then_with(|| compare_labels(&a.connection, &b.connection))
            .then_with(|| a.source.id().cmp(b.source.id()))
            .then_with(|| a.id.cmp(&b.id))
    });
}

fn collect(s: &Workspace) -> Vec<Model> {
    let l = live(s);
    let Some((owner, source)) = l.models.browsing() else {
        return Vec::new();
    };
    let mut models = Vec::new();
    if l.models.filter == Filter::Favorites && !owner.settings() {
        for (tab, enabled) in owner.tab_states(l) {
            if enabled {
                append(&mut models, l, owner, &tab, true);
            }
        }
    } else {
        append(&mut models, l, owner, source, false);
    }
    models
}

pub(super) fn all(s: &Workspace) -> Vec<Model> {
    let mut models = collect(s);
    sort(&mut models);
    models
}

fn append(models: &mut Vec<Model>, l: &Live, owner: &Owner, source: &Source, starred_only: bool) {
    let favorites = source.favorites(&l.app).unwrap_or_default();
    if starred_only && favorites.is_empty() {
        return;
    }
    let options = owner.owns(source).then(|| owner.read_options(l));
    let current = options
        .as_ref()
        .map(|o| o.model.as_deref().unwrap_or_default());
    let choices = source.models(&l.app);
    models.reserve(if starred_only {
        favorites.len()
    } else {
        choices.len() + 1
    });
    let start = models.len();
    models.extend(
        choices
            .iter()
            .filter(|m| !starred_only || favorites.contains(&m.id))
            .map(|m| {
                let connection_id = m
                    .provider
                    .as_ref()
                    .map(|p| p.id.as_str())
                    .unwrap_or(source.id())
                    .to_owned();
                let connection = m
                    .provider
                    .as_ref()
                    .map(|p| p.name.as_str())
                    .unwrap_or(source.name())
                    .to_owned();
                let brand = Brand::model(&m.id, &m.name, &connection_id);
                let favorite = starred_only || favorites.contains(&m.id);
                let group = if favorite {
                    Group::Favorites
                } else {
                    Group::Company(
                        brand.map_or_else(|| connection.clone().into(), |b| b.name().into()),
                    )
                };
                Model {
                    source: source.clone(),
                    id: m.id.clone(),
                    name: m.name.clone(),
                    connection_id,
                    connection,
                    brand,
                    group,
                    favorite,
                    current: current == Some(m.id.as_str()),
                    available: true,
                    context_window: m.context_window,
                    effort_count: m.efforts.len(),
                }
            }),
    );
    // Missing stars remain removable, even if the same ID exists on another provider.
    for id in favorites
        .iter()
        .map(String::as_str)
        .chain(current.filter(|id| !starred_only && !id.is_empty()))
    {
        if !models[start..].iter().any(|m| m.id == id) {
            models.push(Model {
                source: source.clone(),
                id: id.to_owned(),
                name: id.to_owned(),
                connection_id: String::new(),
                connection: if Some(id) == current {
                    "Unavailable · current model"
                } else {
                    "Unavailable · saved favourite"
                }
                .into(),
                brand: None,
                context_window: None,
                effort_count: 0,
                available: false,
                current: Some(id) == current,
                favorite: favorites.iter().any(|favorite| favorite == id),
                group: Group::Unavailable,
            });
        }
    }
    if starred_only {
        return;
    }
    let (default_name, default_detail) = match owner {
        Owner::Focus(_) => ("Provider titles", "No extra background model calls"),
        Owner::Subagent(..) => (
            "Inherit parent model",
            "Use the orchestrator session’s model",
        ),
        Owner::Boat { .. } => ("Boat default", "Use the provider’s recommended model"),
        _ => ("Provider default", "Use the provider’s recommended model"),
    };
    models.push(Model {
        source: source.clone(),
        id: String::new(),
        name: default_name.into(),
        connection: default_detail.into(),
        connection_id: String::new(),
        brand: None,
        context_window: None,
        effort_count: 0,
        available: !matches!(source, Source::Native(scope) if !scope.provider_available()),
        current: current == Some(""),
        favorite: false,
        group: Group::Default,
    });
}

pub(super) fn matches(s: &Workspace) -> Vec<Model> {
    let mut models = filtered(s, collect(s));
    sort(&mut models);
    models
}

pub(super) fn filtered(s: &Workspace, mut models: Vec<Model>) -> Vec<Model> {
    let picker = &live(s).models;
    match &picker.filter {
        Filter::All => {}
        Filter::Favorites => models.retain(|m| m.favorite),
        Filter::Connection(id) => models.retain(|m| &m.connection_id == id),
    }
    let query = picker.query.text.trim();
    if !query.is_empty() {
        let query = query.to_lowercase();
        let mut search = String::with_capacity(128);
        models.retain(|m| {
            search.clear();
            for field in [
                m.name.as_str(),
                &m.id,
                &m.connection,
                &m.connection_id,
                m.company(),
                m.source.name(),
            ] {
                search.push_str(field);
                search.push(' ');
            }
            m.append_context(&mut search);
            if search.is_ascii() {
                search.make_ascii_lowercase();
            } else {
                search = search.to_lowercase();
            }
            query.split_whitespace().all(|term| search.contains(term))
        });
    }
    models
}
