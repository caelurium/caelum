use super::{Filter, Owner, Source, brand::Brand};
use crate::{
    Workspace,
    live::{Live, live},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Group {
    Default,
    Favorites,
    Company(String),
    Unavailable,
}

impl Group {
    pub(super) fn label(&self) -> &str {
        match self {
            Self::Default => "",
            Self::Favorites => "Favourites",
            Self::Company(name) => name,
            Self::Unavailable => "Unavailable",
        }
    }
}

#[derive(Clone)]
pub(super) struct Model {
    pub source: Source,
    pub id: String,
    pub name: String,
    pub connection_id: String,
    pub connection: String,
    pub brand: Option<Brand>,
    pub company: String,
    pub context: String,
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
}

pub(super) fn all(s: &Workspace) -> Vec<Model> {
    let l = live(s);
    let Some((owner, source)) = l.models.browsing() else {
        return Vec::new();
    };
    let mut models = Vec::new();
    if l.models.filter == Filter::Favorites && !owner.settings() {
        for tab in owner.tabs(l) {
            if owner.can_browse(l, &tab) && tab.favorites(&l.app).is_some_and(|f| !f.is_empty()) {
                append(&mut models, l, owner, &tab, true);
            }
        }
    } else {
        append(&mut models, l, owner, source, false);
    }
    models.sort_by_cached_key(|m| {
        (
            match m.group {
                Group::Default => 0,
                Group::Favorites => 1,
                Group::Company(_) => 2,
                Group::Unavailable => 3,
            },
            m.group.label().to_lowercase(),
            m.name.to_lowercase(),
            m.connection.to_lowercase(),
            m.source.id(),
            m.id.clone(),
        )
    });
    models
}

fn append(models: &mut Vec<Model>, l: &Live, owner: &Owner, source: &Source, starred_only: bool) {
    let favorites = source.favorites(&l.app).unwrap_or_default();
    let current = (owner.source() == *source).then(|| owner.options(l).model.unwrap_or_default());
    let start = models.len();
    models.extend(
        source
            .models(&l.app)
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
                let company =
                    brand.map_or_else(|| connection.clone(), |brand| brand.name().to_owned());
                let favorite = starred_only || favorites.contains(&m.id);
                Model {
                    source: source.clone(),
                    id: m.id.clone(),
                    name: m.name.clone(),
                    connection_id,
                    connection,
                    brand,
                    group: if favorite {
                        Group::Favorites
                    } else {
                        Group::Company(company.clone())
                    },
                    company,
                    favorite,
                    current: current.as_ref() == Some(&m.id),
                    available: true,
                    context: m.context_window.map(context).unwrap_or_default(),
                    effort_count: m.efforts.len(),
                }
            }),
    );
    // Missing stars remain removable, even if the same ID exists on another provider.
    for id in favorites
        .iter()
        .chain(current.iter().filter(|id| !starred_only && !id.is_empty()))
    {
        if !models[start..].iter().any(|m| &m.id == id) {
            models.push(Model {
                source: source.clone(),
                id: id.clone(),
                name: id.clone(),
                connection_id: String::new(),
                connection: if Some(id) == current.as_ref() {
                    "Unavailable · current model"
                } else {
                    "Unavailable · saved favourite"
                }
                .into(),
                brand: None,
                company: String::new(),
                context: String::new(),
                effort_count: 0,
                available: false,
                current: Some(id) == current.as_ref(),
                favorite: favorites.contains(id),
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
        company: String::new(),
        context: String::new(),
        effort_count: 0,
        available: !matches!(source, Source::Native(scope) if !scope.provider_available()),
        current: current.as_deref() == Some(""),
        favorite: false,
        group: Group::Default,
    });
}

pub(super) fn matches(s: &Workspace) -> Vec<Model> {
    filtered(s, all(s))
}

pub(super) fn filtered(s: &Workspace, mut models: Vec<Model>) -> Vec<Model> {
    let l = live(s);
    let query = l.models.query.text.to_lowercase();
    models.retain(|m| {
        let filter = match &l.models.filter {
            Filter::All => true,
            Filter::Favorites => m.favorite,
            Filter::Connection(id) => &m.connection_id == id,
        };
        if !filter || query.trim().is_empty() {
            return filter;
        }
        crate::ui::picker::matches_terms(
            &query,
            &[
                &m.name,
                &m.id,
                &m.connection,
                &m.connection_id,
                &m.company,
                &m.context,
                m.source.name(),
            ],
        )
    });
    models
}

fn context(size: u64) -> String {
    if size >= 1_000_000 {
        let millions = size as f64 / 1_000_000.0;
        format!(
            "{}M context",
            format!("{millions:.1}").trim_end_matches(".0")
        )
    } else if size >= 1000 {
        format!("{}K context", size / 1000)
    } else {
        format!("{size} context")
    }
}
