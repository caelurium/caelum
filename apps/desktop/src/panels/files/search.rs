//! Keep path and content results scoped to the checkout, mode and exact query
//! that produced them, including between an edit and its debounced request.
use super::{Application, Task, Workspace, live, live_mut, open, tree};
use crate::{code_view, ui, ui::picker};
use caelum_protocol::{ProjectSearchMatch as Hit, ProjectSearchMode as Mode, ProjectSearchResults};
use regex::{Regex, RegexBuilder};
use rune::{El, Key, KeyEvent, ScrollSpec, Span, TextEdit, Tx, col, icon, row, text};
use rune_kit::{Kit, ScrollBar, file_icon};
use std::time::Duration;

const FIELD: &str = "file-search";
const LIST: &str = "file-results";

pub(crate) fn file_search_scene(l: &mut super::Live, query: &str, results: ProjectSearchResults) {
    super::focus_search(l, true);
    let browser = &mut l.panels.browser;
    browser.search.query = TextEdit::new(query);
    let checkout = l
        .app
        .services
        .checkouts
        .get_mut(browser.project.as_ref().unwrap())
        .unwrap();
    checkout.search = Some(results);
    checkout.search_mode = Some(Mode::Content);
    checkout.search_query = query.into();
}

#[derive(Default)]
pub(super) struct Search {
    query: TextEdit,
    content: bool,
    due: Option<f64>,
    cursor: Option<(String, Option<usize>)>,
    highlight: Option<Regex>,
}

fn id(hit: &Hit) -> String {
    format!("file-result-{}-{}", hit.path, hit.line.unwrap_or_default())
}

impl Search {
    fn selected(&self, hit: &Hit) -> bool {
        self.cursor
            .as_ref()
            .is_some_and(|(path, line)| *path == hit.path && *line == hit.line)
    }

    pub(super) fn active(&self) -> bool {
        !self.query.text.trim().is_empty()
    }

    pub(super) fn focus(&mut self, content: bool, now: f64) {
        if self.content != content {
            self.content = content;
            self.cursor = None;
            self.due = self.active().then_some(now);
        }
        self.query.focused = true;
        self.query.set_selection(0, self.query.text.len());
    }

    fn mode(&self) -> Mode {
        if self.content {
            Mode::Content
        } else {
            Mode::Files
        }
    }

    fn task(&self, project: &str) -> Task {
        Task::Search {
            project: project.into(),
            query: self.query.text.clone(),
            mode: self.mode(),
        }
    }

    pub(super) fn run(&mut self, app: &mut Application, project: &str) {
        self.due = None;
        app.task(self.task(project));
    }

    pub(super) fn poll(
        &mut self,
        app: &mut Application,
        project: &str,
        now: f64,
        tx: &mut Tx,
    ) -> bool {
        if let Some(at) = self.due {
            if now < at {
                tx.wake_after(Duration::from_secs_f64(at - now));
                return false;
            }
            self.run(app, project);
            // The workspace has already dispatched commands for this frame.
            tx.wake_after(Duration::ZERO);
            return true;
        }
        if self.cursor.is_none()
            && let Some(first) = self.matches(app, project).and_then(|r| r.matches.first())
        {
            self.highlight = self
                .content
                .then(|| {
                    RegexBuilder::new(&regex::escape(&self.query.text))
                        .case_insensitive(true)
                        .build()
                        .ok()
                })
                .flatten();
            self.cursor = Some((first.path.clone(), first.line));
            return true;
        }
        false
    }

    fn cached<'a>(&self, app: &'a Application, project: &str) -> Option<&'a ProjectSearchResults> {
        let checkout = app.services.checkouts.get(project)?;
        if self.due.is_some()
            || checkout.search_query != self.query.text
            || checkout.search_mode != Some(self.mode())
        {
            return None;
        }
        checkout.search.as_ref()
    }

    fn matches<'a>(&self, app: &'a Application, project: &str) -> Option<&'a ProjectSearchResults> {
        let results = self.cached(app, project)?;
        let task = self.task(project);
        if app.services.busy(&task) || app.services.error(&task).is_some() {
            return None;
        }
        Some(results)
    }

    pub(super) fn position(&self, app: &Application, project: &str, k: &Kit) -> Option<El> {
        let results = self.matches(app, project)?;
        let pos = results.matches.iter().position(|hit| self.selected(hit))?;
        let bound = if results.truncated { "+" } else { "" };
        Some(
            ui::caption(format!("{} / {}{bound}", pos + 1, results.matches.len()), k)
                .role("status")
                .key("file-match-position"),
        )
    }

    pub(super) fn field(&self, k: &Kit) -> El {
        let label = if self.content {
            "Find text"
        } else {
            "Find a file"
        };
        let input = picker::input(&self.query, label, &format!("{label}…"), k).on_input_key(key);
        let field = picker::sidebar(
            input,
            FIELD,
            &self.query,
            |s| Some(&mut live_mut(s).panels.browser.search.query),
            changed,
            k,
        );
        let modes = ui::segmented_track().label("Search mode").children(
            [
                ("Paths", false, "Find a file · ⌘P"),
                ("Text", true, "Find text · ⇧⌘F"),
            ]
            .map(|(name, content, help)| {
                ui::segment(name, self.content == content, k)
                    .key(format!("file-mode-{}", name.to_lowercase()))
                    .help(ui::shortcut(help))
                    .on_press_tx(move |s: &mut Workspace, tx| {
                        super::focus_search(live_mut(s), content);
                        tx.scroll_to_instant(LIST, 0., 0.);
                        tx.focus(FIELD, true);
                    })
            }),
        );
        row()
            .w_full()
            .center_y()
            .gap(6.)
            .child(field.min_w(0.).shrink().grow(1.))
            .child(modes)
    }

    pub(super) fn row_height(&self) -> f32 {
        if self.content { 48. } else { tree::ROW }
    }

    pub(super) fn results(&self, app: &Application, project: &str, k: &Kit) -> El {
        let mut list = col().key(LIST).w_full().min_h(0.).scroll(ScrollSpec {
            stick_bottom: false,
        });
        let Some(results) = self.matches(app, project) else {
            let failed = self.due.is_none() && app.services.error(&self.task(project)).is_some();
            let status = if failed {
                "Search failed"
            } else {
                "Searching…"
            };
            return list.child(ui::caption(status, k).padding(8.).role("status"));
        };
        let len = results.matches.len();
        let height = self.row_height();
        if len == 0 {
            list = list.child(ui::caption("No matches", k).padding(8.).role("status"));
        } else {
            let kit = k.clone();
            let owner = project.to_owned();
            let project = project.to_owned();
            list = list.child(
                col()
                    .w_full()
                    .instant_changes()
                    .growth(rune::GrowthSpec::default())
                    .virtual_rows(
                        len,
                        height,
                        move |s: &Workspace, i| {
                            hit(s, &owner, i).map(id).unwrap_or_default().into()
                        },
                        move |s: &Workspace, i| {
                            let Some(result) = hit(s, &project, i) else {
                                return rune::el();
                            };
                            live(s)
                                .panels
                                .browser
                                .search
                                .row(&project, result, height, &kit)
                        },
                    ),
            );
        }
        if results.truncated || results.skipped > 0 {
            let mut detail = vec![];
            if results.truncated {
                detail.push("Partial results".to_string());
            }
            if results.skipped > 0 {
                detail.push(format!("{} skipped", results.skipped));
            }
            list = list.child(ui::caption(detail.join(" · "), k).px(8.).h(tree::ROW));
        }
        list.scroll_bar(k)
    }

    fn row(&self, project: &str, hit: &Hit, height: f32, k: &Kit) -> El {
        let key = id(hit);
        let selected = self.selected(hit);
        let path = hit.path.clone();
        let line = hit.line;
        let label = line.map_or_else(|| path.clone(), |n| format!("{path}:{n}"));
        let title = row()
            .w_full()
            .center_y()
            .gap(6.)
            .child(
                icon(file_icon(&path), 14.)
                    .color(k.c.icon_muted)
                    .a11y_hidden(),
            )
            .child(code_view::file_label(&path, k).grow(1.))
            .children(line.map(|n| ui::caption(format!("L{n}"), k)));
        let mut result = col()
            .w_full()
            .h(height)
            .px(8.)
            .justify_center()
            .child(title);
        if let Some(preview) = &hit.preview {
            result = result.child(excerpt(preview, self.highlight.as_ref(), k).ml(20.));
        }
        let owner = project.to_owned();
        crate::context::path(
            k.interactive(ui::selected_row(result, selected, k))
                .role("button")
                .label(label)
                .focus_selected(selected)
                .on_press_tx(move |s: &mut Workspace, tx| {
                    let l = live_mut(s);
                    if super::context_project(l).as_ref() != Some(&owner) {
                        return;
                    }
                    let search = &mut l.panels.browser.search;
                    let Some(results) = search.matches(&l.app, &owner) else {
                        return;
                    };
                    if !results
                        .matches
                        .iter()
                        .any(|r| r.path == path && r.line == line)
                    {
                        return;
                    }
                    search.cursor = Some((path.clone(), line));
                    open(l, &owner, &path, line);
                    tx.focus(FIELD, false);
                }),
            project.into(),
            hit.path.clone(),
            false,
            key,
        )
    }
}

fn hit<'a>(s: &'a Workspace, owner: &str, i: usize) -> Option<&'a Hit> {
    let l = live(s);
    let browser = &l.panels.browser;
    if browser.project.as_deref()? != owner {
        return None;
    }
    browser.search.cached(&l.app, owner)?.matches.get(i)
}

fn excerpt(preview: &str, pattern: Option<&Regex>, k: &Kit) -> El {
    let mut value = preview.trim_start().to_owned();
    let mut spans = vec![];
    if let Some(pattern) = pattern
        && let Some(hit) = pattern.find(&value)
    {
        // For long lines, keep the match inside even a narrow inspector.
        let before = &value[..hit.start()];
        if before.chars().count() > 24
            && let Some((start, _)) = before.char_indices().rev().nth(12)
        {
            value = format!("…{}", &value[start..]);
        }
        for hit in pattern.find_iter(&value) {
            spans.push(
                Span::new(hit.start(), hit.end())
                    .color(k.c.text_base)
                    .bold()
                    .bg(k.c.pressed, 1.),
            );
        }
    }
    text(value)
        .font(k.ty.small)
        .color(k.c.text_muted)
        .spans(spans)
        .min_w(0.)
        .truncate()
}

fn changed(s: &mut Workspace, tx: &mut Tx) {
    let l = live_mut(s);
    let search = &mut l.panels.browser.search;
    search.cursor = None;
    search.due = search.active().then_some(l.clock + 0.18);
    tx.scroll_to_instant(LIST, 0., 0.);
}

fn key(s: &mut Workspace, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if ev.mods != Default::default()
        || !matches!(ev.key, Key::Up | Key::Down | Key::Enter | Key::Escape)
    {
        return false;
    }
    let l = live_mut(s);
    let browser = &mut l.panels.browser;
    let Some(project) = &browser.project else {
        return false;
    };
    let search = &mut browser.search;
    if ev.key == Key::Escape && !search.query.text.is_empty() {
        if !tx.key_repeat() {
            search.query.clear();
            changed(s, tx);
        }
    } else if !search.active() {
        tx.focus(tree::LIST, true);
    } else if ev.key == Key::Enter && search.due.is_some() {
        search.run(&mut l.app, project);
    } else if let Some(results) = search.matches(&l.app, project)
        && !results.matches.is_empty()
    {
        let rows = &results.matches;
        let current = rows.iter().position(|hit| search.selected(hit));
        if ev.key == Key::Enter {
            if let Some(i) = current
                && !tx.key_repeat()
            {
                let (project, path, line) = (project.clone(), rows[i].path.clone(), rows[i].line);
                open(l, &project, &path, line);
            }
        } else {
            let next = match (&ev.key, current) {
                (Key::Up, Some(i)) => i.saturating_sub(1),
                (Key::Down, Some(i)) => (i + 1).min(rows.len() - 1),
                _ => 0,
            };
            let hit = &rows[next];
            tx.scroll_into_view_in(LIST, id(hit));
            search.cursor = Some((hit.path.clone(), hit.line));
        }
    }
    true
}
