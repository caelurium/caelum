use crate::{
    Workspace,
    live::{live, live_mut},
    panels::{ReviewView, Screen},
    split::ActivePane,
    ui::picker,
};
use caelum_core::application::Review;
use rune::{El, Key, KeyEvent, Tx};
use rune_kit::Kit;

pub(super) const SCROLL: &str = "review-files-scroll";
const SEARCH: &str = "review-file-search";

pub(super) fn matching<'a>(review: &'a Review, query: &str) -> impl Iterator<Item = usize> + 'a {
    let query = query.trim().to_lowercase();
    review.files().iter().enumerate().filter_map(move |(i, f)| {
        picker::matches_terms(
            &query,
            &[&f.path, f.previous_path.as_deref().unwrap_or(""), &f.status],
        )
        .then_some(i)
    })
}

impl ReviewView {
    // A rename's previous path can also be a different file's current path.
    pub(super) fn file_index(&self, path: &str) -> Option<usize> {
        self.diff.files().iter().position(|f| f.path() == path)
    }

    // Browsing matches must not move the diff or its inline comments until Enter.
    pub(super) fn highlighted_file(&self) -> Option<&str> {
        if self.search.focused && self.cursor.is_some() {
            self.cursor.as_deref()
        } else {
            self.file.as_deref()
        }
    }
}

pub(crate) fn shortcut(s: &mut Workspace, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if !ev.is_command('f') || ev.mods.shift || ev.mods.alt {
        return false;
    }
    let l = live_mut(s);
    if !l.review_visible()
        || l.panels.review_view.tab != 1
        || l.panels.searching_sessions
        || (l.panels.screen != Screen::Review && l.split.active != ActivePane::Secondary)
    {
        return false;
    }
    l.panels.review_nav = Some(true);
    let view = &mut l.panels.review_view;
    view.search.focused = true;
    view.search.set_selection(0, view.search.text.len());
    tx.focus_when_shown(SEARCH, false);
    if let Some(path) = view.highlighted_file() {
        tx.scroll_center_in_instant(SCROLL, format!("review-file-{path}"));
    }
    true
}

pub(super) fn search(view: &ReviewView, k: &Kit) -> El {
    picker::sidebar(
        picker::input(&view.search, "Find changed file", "Find a file…", k).on_input_key(key),
        SEARCH,
        &view.search,
        |s| Some(&mut live_mut(s).panels.review_view.search),
        changed,
        k,
    )
}

fn changed(s: &mut Workspace, tx: &mut Tx) {
    let l = live_mut(s);
    let view = &mut l.panels.review_view;
    view.cursor = l.panels.review.as_ref().and_then(|target| {
        let review = l.app.services.reviews.get(target)?;
        let query = view.search.text.trim();
        if query.is_empty() {
            return None;
        }
        let first = matching(review, query).next()?;
        Some(review.files()[first].path.clone())
    });
    if view.search.text.trim().is_empty()
        && let Some(path) = &view.file
    {
        tx.scroll_center_in_instant(SCROLL, format!("review-file-{path}"));
    } else {
        tx.scroll_to_instant(SCROLL, 0., 0.);
    }
}

fn key(s: &mut Workspace, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if ev.mods != Default::default()
        || !matches!(ev.key, Key::Escape | Key::Up | Key::Down | Key::Enter)
    {
        return false;
    }
    let l = live(s);
    let view = &l.panels.review_view;
    if ev.key == Key::Escape {
        if !tx.key_repeat() {
            if view.search.text.is_empty() {
                tx.focus("diff", false);
            } else {
                live_mut(s).panels.review_view.search.clear();
                changed(s, tx);
            }
        }
        return true;
    }
    let Some(review) = l
        .panels
        .review
        .as_ref()
        .and_then(|key| l.app.services.reviews.get(key))
    else {
        return true;
    };
    let rows: Vec<_> = matching(review, &view.search.text).collect();
    if rows.is_empty() {
        return true;
    }
    let path = |i: usize| &review.files()[rows[i]].path;
    let current = (0..rows.len()).find(|&i| Some(path(i).as_str()) == view.highlighted_file());
    if ev.key == Key::Enter {
        if !tx.key_repeat()
            && let Some(i) = current
        {
            let path = path(i).clone();
            select(s, &path, tx);
        }
    } else {
        let next = match (&ev.key, current) {
            (Key::Down, Some(i)) => (i + 1).min(rows.len() - 1),
            (Key::Up, Some(i)) => i.saturating_sub(1),
            _ => 0,
        };
        tx.scroll_center_in_instant(SCROLL, format!("review-file-{}", path(next)));
        let next_path = path(next).clone();
        live_mut(s).panels.review_view.cursor = Some(next_path);
    }
    true
}

pub(super) fn select(s: &mut Workspace, path: &str, tx: &mut Tx) {
    let view = &mut live_mut(s).panels.review_view;
    if let Some(index) = view.file_index(path) {
        view.restore = None;
        view.cursor = None;
        view.active_thread = None;
        view.file = Some(path.into());
        view.diff.set_collapsed(index, false);
        view.diff.scroll_to_file(index, tx);
        tx.focus("diff", false);
    }
}
