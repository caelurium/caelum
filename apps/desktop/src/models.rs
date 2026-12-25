//! Draft-owned model and agent pickers.
mod agent;
mod brand;
mod catalog;
mod effort;
mod owner;
mod pill;
mod source;
#[cfg(test)]
mod tests;
mod view;

pub(crate) use agent::cycle as cycle_agent;
pub(crate) use agent::trigger as agent_trigger;
pub(crate) use brand::glyph_for as brand_glyph;
pub(crate) use pill::pill;

use crate::{
    Workspace,
    live::{Live, live, live_mut},
};
use caelum_core::application::{Provider, Scope};
use catalog::{Model, matches};
use owner::Owner;
use rune::{Chord, ChordKey, ChordMod, El, Key, KeyEvent, TextEdit, Tx};
use rune_kit::Kit;
use source::Source;

#[derive(Clone, Default, PartialEq, Eq)]
enum Filter {
    #[default]
    All,
    Favorites,
    Connection(String),
}

enum Menu {
    Agent(Owner),
    Models(Owner, Source),
}

#[derive(Default)]
pub struct Picker {
    pub query: TextEdit,
    menu: Option<Menu>,
    selected: Option<(Source, String)>,
    visible: std::ops::Range<usize>,
    filter: Filter,
    pub reveal: Option<usize>,
}

impl Picker {
    pub fn is_open(&self) -> bool {
        self.menu.is_some()
    }

    pub fn is_open_for_defaults(&self) -> bool {
        matches!(&self.menu, Some(Menu::Models(Owner::Defaults(_), _)))
    }

    pub fn is_open_for_focus(&self) -> bool {
        matches!(&self.menu, Some(Menu::Models(Owner::Focus(_), _)))
    }

    pub fn is_open_for_subagent(&self, scope: &Scope, agent: &str) -> bool {
        matches!(
            &self.menu,
            Some(Menu::Models(Owner::Subagent(s, a), _)) if s == scope && a == agent
        )
    }

    fn browsing(&self) -> Option<(&Owner, &Source)> {
        match &self.menu {
            Some(Menu::Models(owner, source)) => Some((owner, source)),
            _ => None,
        }
    }

    fn shortcuts(&self, items: &[Model]) -> impl Iterator<Item = usize> {
        self.visible
            .clone()
            .filter(|&i| {
                items
                    .get(i)
                    .is_some_and(|m| m.available && !m.id.is_empty())
            })
            .take(9)
    }
}

fn blur(l: &mut Live, owner: &Owner) {
    l.panels.settings_menu = None;
    for draft in &mut l.drafts {
        draft.focused = false;
    }
    for editor in l.commands.side_editors.values_mut() {
        editor.focused = false;
    }
    l.home.editor.focused = false;
    if let Owner::Boat { thread, .. } = owner
        && let Some(editor) = l.composer.threads.get_mut(thread)
    {
        editor.text.focused = false;
    }
}

fn editable_composer(l: &Live) -> Option<Owner> {
    Owner::composer(l).filter(|owner| owner.editable(l))
}

pub(crate) fn can_open_composer(l: &Live) -> bool {
    editable_composer(l).is_some()
}

pub fn open(s: &mut Workspace, settings: Option<Provider>) {
    if live(s).models.is_open() {
        close(s);
        return;
    }
    let l = live_mut(s);
    let owner = if let Some(provider) = settings {
        let Some(project) = crate::settings::provider_project(l) else {
            return;
        };
        Owner::Defaults(Scope { project, provider })
    } else {
        let Some(owner) = editable_composer(l) else {
            return;
        };
        owner
    };
    if settings.is_none() {
        owner.source().refresh_providers(l);
    }
    open_owner(s, owner);
}

pub fn open_subagent(s: &mut Workspace, scope: Scope, agent: String) {
    toggle_settings(s, Owner::Subagent(scope, agent));
}

pub fn open_focus(s: &mut Workspace, scope: Scope) {
    toggle_settings(s, Owner::Focus(scope));
}

fn toggle_settings(s: &mut Workspace, owner: Owner) {
    if matches!(
        &live(s).models.menu,
        Some(Menu::Models(current, _)) if current == &owner
    ) {
        close(s);
        return;
    }
    if owner.active(live(s)) {
        open_owner(s, owner);
    }
}

fn open_owner(s: &mut Workspace, owner: Owner) {
    let l = live_mut(s);
    blur(l, &owner);
    let source = owner.source();
    source.refresh(&mut l.app);
    l.models.selected = owner.options(l).model.map(|id| (source.clone(), id));
    l.models.visible = 0..0;
    l.models.menu = Some(Menu::Models(owner, source));
    l.models.filter = Filter::All;
    l.models.query.clear();
    l.models.query.focused = true;
    let at = selected_index(s, &matches(s));
    live_mut(s).models.reveal = at;
}

pub fn close(s: &mut Workspace) {
    let l = live_mut(s);
    l.models.query.focused = false;
    l.models.reveal = None;
    match l.models.menu.take() {
        Some(Menu::Models(Owner::Defaults(_) | Owner::Focus(_) | Owner::Subagent(..), _))
        | None => {}
        _ => l.focus(),
    }
}

pub(super) fn sync(l: &mut Live) -> bool {
    let stale = match &l.models.menu {
        Some(Menu::Agent(o)) => !o.active(l) || !o.has_agents(l),
        Some(Menu::Models(o, source)) => !o.active(l) || !o.can_browse(l, source),
        None => false,
    };
    if stale {
        l.models = Default::default();
    }
    stale
}

fn selected_index(s: &Workspace, items: &[Model]) -> Option<usize> {
    match &live(s).models.selected {
        // Keep a missing model visible, but never silently choose its replacement.
        Some((source, id)) => items
            .iter()
            .position(|m| m.source == *source && m.id == *id),
        None => items.iter().position(|m| m.available),
    }
}

fn filter(s: &mut Workspace, filter: Filter, tx: &mut Tx) {
    let l = live_mut(s);
    if filter == Filter::Favorites
        && let Some((owner, _)) = l.models.browsing()
    {
        for source in owner.tabs(l) {
            if owner.can_browse(l, &source)
                && source.favorites(&l.app).is_some_and(|f| !f.is_empty())
            {
                source.refresh(&mut l.app);
            }
        }
        // Favourites are independent of the last provider tab. Keep the
        // draft's provider as the owner of Save as default and of the menu.
        l.models.menu = Some(Menu::Models(owner.clone(), owner.source()));
    }
    l.models.filter = filter;
    reset_results(s, tx);
}

fn reset_results(s: &mut Workspace, tx: &mut Tx) {
    let picker = &mut live_mut(s).models;
    picker.selected = None;
    picker.reveal = None;
    picker.query.focused = true;
    tx.scroll_to_instant("model-scroll", 0., 0.);
}

fn browse(s: &mut Workspace, source: Source, tx: &mut Tx) {
    let l = live_mut(s);
    let Some((owner, _)) = l.models.browsing() else {
        return;
    };
    if !owner.active(l) || !owner.can_browse(l, &source) {
        return;
    }
    l.models.menu = Some(Menu::Models(owner.clone(), source.clone()));
    source.refresh(&mut l.app);
    filter(s, Filter::All, tx);
}

fn target(l: &Live, source: &Source, id: &str) -> Option<Owner> {
    let (owner, tab) = l.models.browsing()?;
    let listed = if l.models.filter == Filter::Favorites {
        source
            .favorites(&l.app)
            .is_some_and(|ids| ids.iter().any(|v| v == id))
    } else {
        tab == source
    };
    (listed && owner.active(l) && owner.can_browse(l, source)).then(|| owner.clone())
}

fn favorite(s: &mut Workspace, source: &Source, id: &str) {
    let l = live_mut(s);
    if target(l, source, id).is_none() {
        return;
    }
    source.star(l, id);
    l.models.selected = Some((source.clone(), id.to_owned()));
    l.models.query.focused = true;
    let items = matches(s);
    if selected_index(s, &items).is_none() {
        live_mut(s).models.selected = None;
    }
    live_mut(s).models.reveal = selected_index(s, &items);
}

fn choose(s: &mut Workspace, source: &Source, id: &str) {
    let l = live_mut(s);
    if let Some(owner) = target(l, source, id)
        && owner.choose(l, source, id)
    {
        close(s);
    }
}

pub fn key(s: &mut Workspace, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if ev.key == Key::Escape {
        close(s);
        return true;
    }
    let l = live(s);
    let Some((owner, source)) = l.models.browsing() else {
        return false;
    };
    if let Some(n) = ('1'..='9').position(|c| {
        Chord::new(ChordKey::Char(c))
            .with(ChordMod::Primary)
            .matches_tx(ev, tx)
    }) {
        let items = matches(s);
        let row = l.models.shortcuts(&items).nth(n);
        if let Some(i) = row
            && !tx.key_repeat()
        {
            choose(s, &items[i].source, &items[i].id);
        }
        return true;
    }
    if matches!(ev.key, Key::Left | Key::Right)
        && (ev.mods.alt || tx.focused().is_some_and(|k| k.starts_with("model-tab-")))
    {
        let tabs: Vec<_> = owner
            .tabs(l)
            .into_iter()
            .filter(|p| owner.can_browse(l, p))
            .collect();
        if l.models.filter == Filter::Favorites {
            let tab = if ev.key == Key::Right {
                tabs.first()
            } else {
                tabs.last()
            };
            if let Some(tab) = tab {
                browse(s, tab.clone(), tx);
            }
        } else if let Some(i) = tabs.iter().position(|p| p == source) {
            let next = if ev.key == Key::Right {
                i + 1
            } else {
                i + tabs.len() - 1
            };
            browse(s, tabs[next % tabs.len()].clone(), tx);
        }
        return true;
    }
    if tx.focus_within("effort-list") {
        if ev.key == Key::Left {
            live_mut(s).models.query.focused = true;
            return true;
        }
        return false;
    }
    if ev.key == Key::Right
        && l.models.query.focused
        && l.models.query.text.is_empty()
        && !owner.settings()
    {
        return effort::focus(s, owner, tx);
    }
    match ev.key {
        Key::Enter if !l.models.query.focused => false,
        Key::Down | Key::Up | Key::Enter => {
            let items = matches(s);
            let current = selected_index(s, &items);
            if ev.key == Key::Enter {
                if let Some(i) = current
                    && items[i].available
                    && !tx.key_repeat()
                {
                    let m = &items[i];
                    choose(s, &m.source, &m.id);
                }
            } else {
                let next = if ev.key == Key::Down {
                    (current.map_or(0, |i| i + 1)..items.len()).find(|&i| items[i].available)
                } else {
                    (0..current.unwrap_or(items.len()))
                        .rev()
                        .find(|&i| items[i].available)
                };
                if let Some(i) = next {
                    let picker = &mut live_mut(s).models;
                    picker.selected = Some(items[i].key());
                    picker.query.focused = true;
                    tx.scroll_center_in_instant("model-scroll", format!("option{i}"));
                }
            }
            true
        }
        _ => ['n', 'p', 'o', 'l', 'k', ',', 'i']
            .iter()
            .any(|c| ev.is_command(*c)),
    }
}

pub fn overlay(s: &Workspace, k: &Kit, layers: &mut Vec<El>) {
    match &live(s).models.menu {
        Some(Menu::Agent(owner)) if owner.active(live(s)) => agent::overlay(s, k, layers, owner),
        Some(Menu::Models(owner, source)) if owner.active(live(s)) => {
            view::overlay(s, k, layers, owner, source)
        }
        _ => {}
    }
}
