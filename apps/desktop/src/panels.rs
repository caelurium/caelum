//! Native workspace views; all reads, mutations and response ownership are in core.
mod appearance;
mod changes;
mod context_breakdown;
mod feedback;
mod files;
mod history;
mod keys;
pub(crate) use history::{
    back as history_back, forward as history_forward, is_open as history_is_open,
};
pub(crate) use keys::{on_key, route_key};
pub(crate) use review::close_editor as close_review_editor;
mod links;
mod navigation;
mod overlays;
pub(crate) use navigation::{
    Placement, back, open_detail, open_page, route_current, route_toolbar, route_view, sync_routes,
    visit,
};
use overlays::Overlay;
pub(crate) use overlays::Removal;

mod queue;
mod review;
mod task_rail;
mod terminal;
pub(crate) use terminal::paste as terminal_paste;
pub(crate) use terminal::scene as terminal_scene;
mod turn_latency;
mod turn_summary;

pub use crate::palette::destinations::open_launcher;
pub(crate) use appearance::State as AppearanceState;
pub(crate) use appearance::{appearance_settings, sync as sync_appearance};
use changes::changes;
pub use changes::select_change;
pub use context_breakdown::context_meter;
pub use context_breakdown::context_pill;
use files::files;
use files::find_next;
pub use links::open_link;
pub use overlays::overlays;
pub use queue::composer_context;
pub use queue::poll_auto_resume;
pub use queue::queue_details;
pub use queue::queue_summary;
pub(crate) use queue::queued_preview;
pub use review::open_review;
use review::review;
pub use task_rail::State as TaskRailState;
pub use task_rail::poll as poll_task_rail;
pub use task_rail::task_rail;
pub use turn_latency::disclosure as turn_latency;
pub(crate) use turn_summary::{SummaryCache, footer as assistant_footer};

use crate::code_view::FileView;
use crate::ui::Button;
use crate::{
    Workspace,
    live::{live, live_mut},
    quiet_button, ui,
};
use caelum_core::application::{Task, Workspace as Application};
use rune::{El, Key, KeyEvent, ScrollSpec, TextEdit, Tx, col, row, text};
use rune_kit::{
    ButtonVariant, Kit,
    diff::{self, DiffState},
    glyphs,
};
use std::{
    collections::HashSet,
    hash::{Hash, Hasher},
};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Screen {
    Home,
    Overview,
    #[default]
    Conversation,
    Files,
    Changes,
    Terminal,
    Worktrees,
    Shells,
    Subagents,
    Runner,
    Review,
    Remote,
    VmSetup,
    RemoveVm,
    VmStats,
    Settings,
    Session,
    Fork,
    Timeline,
    Checkpoints,
    Context,
    ApprovalRules,
    RestoreCheckpoint,
    Usage,
    Stats,
    Image,
    Diagram,
    Attachment,
    ExpandedMedia,
    Palette,
}

type Target = (String, String);
type Revision = (u64, Option<Target>, Option<Target>, Option<Target>);
type CachedReview = (DiffState, u64, u64, Option<String>);

enum ScrollTarget {
    Document(Target),
    Rendered(Target),
    Review(Target),
    Change(Target),
}

struct ScrollRestore {
    target: ScrollTarget,
    offset: [f32; 2],
}

#[derive(Default)]
enum Find {
    #[default]
    Closed,
    Open {
        cursor: Option<usize>,
    },
}

pub struct Panels {
    pub settings_page: crate::settings::Page,
    pub settings_provider: caelum_core::application::Provider,
    pub settings_menu: Option<String>,
    pub settings_search: TextEdit,
    pub settings_search_cursor: usize,
    pub(crate) settings_project: Option<String>,
    pub(crate) appearance: AppearanceState,
    pub screen: Screen,
    pub inspector: Screen,
    overlay: Option<Overlay>,
    navigation: navigation::Navigation,
    auto_resume_tick: Option<u64>,
    context_owner: Option<(usize, caelum_core::application::Scope, Option<String>)>,
    expanded_queues: HashSet<usize>,
    expanded_timings: HashSet<(usize, String)>,
    pub searching_sessions: bool,
    pub sessions: TextEdit,
    pub archived: bool,
    pub launch_provider: caelum_core::application::Provider,
    palette_generation: u64,
    documents: std::collections::BTreeMap<(String, String), crate::code_view::Document>,
    source_selections: std::collections::HashMap<Target, Selection>,
    pub review_tab: usize,
    review_nav: Option<bool>,
    review_search: TextEdit,
    pub(crate) merge_method: usize,
    pub(crate) merge_menu: bool,
    pub(crate) expanded_checks: HashSet<Target>,
    expanded_threads: HashSet<String>,
    review_editor: Option<review::Editor>,
    // Rune may finish an IME/focus event for a field after its review was invalidated.
    detached_review_input: TextEdit,
    search: TextEdit,
    find: TextEdit,
    finding: Find,
    content_search: bool,
    pub review: Option<(String, String)>,
    review_file: Option<String>,
    change_file: Option<(String, String)>,
    diff: DiffState,
    diff_hash: u64,
    annotations_hash: u64,
    synced: Option<Revision>,
    review_cache: std::collections::HashMap<Target, CachedReview>,
    pub pending_line: Option<(String, String, usize)>,
    active_document: Option<(String, String)>,
    pending_scroll: Option<ScrollRestore>,
    review_positions: std::collections::HashMap<(String, String), crate::code_view::Position>,
    active_review: Option<(String, String)>,
    review_restore: Option<(Target, [f32; 2])>,
    change_diff: DiffState,
    change_hash: u64,
    change_positions: std::collections::HashMap<Target, crate::code_view::Position>,
    turn_summary_diffs:
        std::collections::HashMap<(usize, String, String), crate::code_view::Document>,
    selection: Option<Selection>,
    preview_page: usize,
    pub rename_worktree: Option<crate::worktree::RenameForm>,
    pub(crate) worktree_form: Option<Box<crate::worktree::Form>>,
    pub(crate) directory: TextEdit,
    directory_loaded: bool,
    pub(crate) terminal: terminal::State,
    pub(crate) history: history::SessionHistory,
    pub(crate) terminals: crate::terminal::Terminals,
}

struct Selection {
    project: String,
    path: String,
    text: String,
    lines: Option<(usize, usize)>,
}

impl Default for Panels {
    fn default() -> Self {
        Self {
            settings_page: Default::default(),
            settings_provider: Default::default(),
            settings_menu: None,
            settings_search: TextEdit::new(""),
            settings_search_cursor: 0,
            settings_project: None,
            appearance: Default::default(),
            screen: Screen::Conversation,
            inspector: Screen::Files,
            overlay: None,
            navigation: Default::default(),
            auto_resume_tick: None,
            context_owner: None,
            expanded_queues: Default::default(),
            expanded_timings: Default::default(),
            searching_sessions: false,
            sessions: TextEdit::new(""),
            archived: false,
            launch_provider: Default::default(),
            palette_generation: 0,
            documents: Default::default(),
            source_selections: Default::default(),
            review_tab: 0,
            review_nav: None,
            review_search: TextEdit::new(""),
            merge_method: 0,
            merge_menu: false,
            expanded_checks: Default::default(),
            expanded_threads: Default::default(),
            review_editor: None,
            detached_review_input: TextEdit::new(""),
            search: TextEdit::new(""),
            find: TextEdit::new(""),
            finding: Find::Closed,
            content_search: false,
            review: None,
            review_file: None,
            change_file: None,
            diff: DiffState::new(diff::parse("")),
            diff_hash: 0,
            annotations_hash: 0,
            synced: None,
            review_cache: Default::default(),
            pending_line: None,
            active_document: None,
            pending_scroll: None,
            review_positions: Default::default(),
            active_review: None,
            review_restore: None,
            change_diff: DiffState::new(diff::parse("")),
            change_hash: 0,
            change_positions: Default::default(),
            turn_summary_diffs: Default::default(),
            selection: None,
            preview_page: 0,
            rename_worktree: None,
            worktree_form: None,
            directory: TextEdit::new(""),
            directory_loaded: false,
            terminal: Default::default(),
            terminals: Default::default(),
            history: Default::default(),
        }
    }
}

impl Panels {
    fn open_find(&mut self) {
        if let Some(target) = self.active_document.clone() {
            self.set_file_view(&target, FileView::Source);
        }
        if matches!(self.finding, Find::Closed) {
            self.finding = Find::Open { cursor: None };
        }
        self.find.focused = true;
    }

    fn close_find(&mut self) {
        self.finding = Find::Closed;
        self.find.focused = false;
    }

    pub fn remember(&self, app: &mut Application) {
        for ((project, path), document) in &self.documents {
            if let Some(offset) = document.position.get() {
                let line = (offset[1] / 22.0) as usize + 1;
                if let Some(saved) = app.preferences.files.get_mut(project) {
                    if saved.scroll.get(path) == Some(&offset)
                        && saved.line.get(path) == Some(&line)
                    {
                        continue;
                    }
                    saved.scroll.insert(path.clone(), offset);
                    saved.line.insert(path.clone(), line);
                } else {
                    let saved = app.preferences.files.entry(project.clone()).or_default();
                    saved.scroll.insert(path.clone(), offset);
                    saved.line.insert(path.clone(), line);
                }
            }
        }
    }
    pub fn reveal_line(&mut self, tx: &mut Tx) {
        if let Some(restore) = self.pending_scroll.take() {
            let key = match restore.target {
                ScrollTarget::Rendered(target)
                    if self.active_document.as_ref() == Some(&target) =>
                {
                    Some(format!(
                        "{}/rendered/scroll",
                        crate::code_view::source_key(&target.0, &target.1)
                    ))
                }
                ScrollTarget::Document(target)
                    if self.active_document.as_ref() == Some(&target) =>
                {
                    Some(format!(
                        "{}/scroll",
                        crate::code_view::source_key(&target.0, &target.1)
                    ))
                }
                ScrollTarget::Review(target) if self.active_review.as_ref() == Some(&target) => {
                    Some("diff/scroll".into())
                }
                ScrollTarget::Change(target) if self.change_file.as_ref() == Some(&target) => {
                    Some("changes-diff/scroll".into())
                }
                _ => None,
            };
            if let Some(key) = key {
                tx.scroll_to_instant(key, restore.offset[0], restore.offset[1]);
            }
        }
        if let Some((project, path, line)) = self.pending_line.clone()
            && self.active_document.as_ref() == Some(&(project.clone(), path.clone()))
            && self.reveal_source_line(&(project, path), line, tx)
        {
            self.pending_line = None;
        }
    }
    pub fn sync(&mut self, app: &Application) -> bool {
        let mut form_changed = self.worktree_mut().is_some_and(|form| form.sync(app));
        form_changed |= self.terminals.retain_open(app);
        form_changed |= self.terminals.poll();
        self.terminal.retain(app);
        if self
            .worktree()
            .is_some_and(crate::worktree::Form::selected_home_checkout)
        {
            self.clear_routes();
            self.set_overlay(None);
            self.worktree_form = None;
            form_changed = true;
        }
        if self
            .review_editor
            .as_ref()
            .is_some_and(|form| !form.owner.matches(self, app))
        {
            self.set_review_editor(None);
            form_changed = true;
        }
        if self.change_file.as_ref().is_some_and(|(p, f)| {
            app.services
                .checkouts
                .get(p)
                .and_then(|c| c.git.as_ref())
                .is_some_and(|g| !g.changes.iter().any(|c| &c.path == f))
        }) {
            self.change_file = None;
            self.change_diff = DiffState::default();
            self.change_hash = 0;
        }
        let document = app.active_project.as_ref().and_then(|p| {
            app.services
                .checkouts
                .get(p)?
                .selected_file
                .as_ref()
                .map(|f| (p.clone(), f.clone()))
        });
        if document != self.active_document {
            if let Find::Open { cursor } = &mut self.finding {
                *cursor = None;
            }
            self.active_document = document.clone();
            if let Some((p, f)) = &document {
                let saved = app.preferences.files.get(p);
                if self.pending_line.is_none() {
                    if let Some(offset) = saved
                        .and_then(|s| s.scroll.get(f))
                        .copied()
                        .filter(|offset| offset.iter().all(|n| n.is_finite() && *n >= 0.0))
                    {
                        self.pending_scroll = Some(ScrollRestore {
                            target: ScrollTarget::Document((p.clone(), f.clone())),
                            offset,
                        });
                    } else if let Some(line) = saved.and_then(|s| s.line.get(f)) {
                        self.pending_line = Some((p.clone(), f.clone(), *line));
                    }
                }
            }
        }
        let review = (self.screen == Screen::Review && self.review_tab == 1)
            .then(|| self.review.clone())
            .flatten();
        if review != self.active_review {
            self.active_review = review.clone();
            if let Some(key) = review {
                let pos = self.review_positions.entry(key.clone()).or_default();
                if let Some(offset) = pos.get() {
                    self.pending_scroll = Some(ScrollRestore {
                        target: ScrollTarget::Review(key),
                        offset,
                    });
                }
            }
        }
        let signature = (
            app.services.revision,
            document,
            self.change_file.clone(),
            (self.screen == Screen::Review)
                .then(|| self.review.clone())
                .flatten(),
        );
        if self.synced.as_ref() == Some(&signature) {
            return form_changed;
        }
        self.synced = Some(signature);
        let mut changed = form_changed;
        if let Some((project, checkout)) = app
            .active_project
            .as_ref()
            .and_then(|p| app.services.checkouts.get(p).map(|c| (p, c)))
            && let Some(path) = &checkout.selected_file
            && let Some(file) = checkout.files.get(path)
        {
            let target = (project.clone(), path.clone());
            let document_changed = self
                .documents
                .entry(target.clone())
                .or_default()
                .sync(path, &file.content);
            if document_changed {
                self.source_selections.remove(&target);
                if self.selection.as_ref().is_some_and(|selection| {
                    selection.project == target.0 && selection.path == target.1
                }) {
                    self.selection = None;
                }
            }
            if matches!(self.finding, Find::Open { .. }) {
                self.set_file_view(&target, FileView::Source);
            }
            let seeded = match &self.pending_scroll {
                Some(ScrollRestore {
                    target: ScrollTarget::Document(pending),
                    offset,
                }) if pending == &target => Some(*offset),
                _ => None,
            };
            if self.documents[&target].view() == FileView::Rendered
                && let Some(offset) = seeded
            {
                self.documents[&target].position.set(offset);
                self.pending_scroll = None;
            }
            changed |= document_changed;
        }
        if let Some(patch) = self
            .change_file
            .as_ref()
            .and_then(|(p, f)| app.services.checkouts.get(p)?.diffs.get(f))
            .map(|d| format!("{}{}{}", d.staged, d.unstaged, d.untracked))
        {
            changed |= update_diff(&mut self.change_diff, &mut self.change_hash, &patch);
        }
        if self.screen == Screen::Review
            && let Some((key, review)) = self
                .review
                .as_ref()
                .and_then(|key| app.services.reviews.get(key).map(|r| (key, r)))
        {
            let mut hash = std::collections::hash_map::DefaultHasher::new();
            key.hash(&mut hash);
            review.head().hash(&mut hash);
            for file in review.files() {
                (&file.path, &file.patch, &file.previous_path, &file.status).hash(&mut hash);
            }
            let revision = hash.finish();
            if !review.files_loaded()
                && !self.diff.files().is_empty()
                && self.review_restore.is_none()
            {
                self.review_restore = self
                    .review_positions
                    .get(key)
                    .and_then(|p| p.get())
                    .map(|position| (key.clone(), position));
            }
            if review.files_loaded() && self.diff_hash != revision {
                crate::code_view::replace_files(
                    &mut self.diff,
                    crate::code_view::review_files(review.files()),
                );
                self.diff_hash = revision;
                self.annotations_hash = 0;
                if self.review_file.is_none() {
                    self.review_file = review.files().first().map(|f| f.path.clone());
                }
                changed = true;
            }
            if review.files_loaded()
                && self
                    .review_restore
                    .as_ref()
                    .is_some_and(|(owner, _)| owner == key)
                && (review.next_page().is_none()
                    || self
                        .review_file
                        .as_ref()
                        .is_none_or(|path| review.files().iter().any(|f| &f.path == path)))
            {
                let (target, offset) = self.review_restore.take().unwrap();
                self.pending_scroll = Some(ScrollRestore {
                    target: ScrollTarget::Review(target),
                    offset,
                });
            }
            let mut hash = std::collections::hash_map::DefaultHasher::new();
            for thread in &review.threads {
                (
                    &thread.id,
                    thread.line,
                    &thread.diff_side,
                    thread.is_resolved,
                    thread.is_outdated,
                    thread.comments.len(),
                )
                    .hash(&mut hash);
            }
            let revision = hash.finish();
            if self.annotations_hash != revision {
                let notes = review
                    .threads
                    .iter()
                    .filter(|t| !t.is_outdated)
                    .filter_map(|t| {
                        Some(diff::Annotation::new(
                            self.diff.file_index(&t.path)?,
                            diff::LineRef::new(
                                if t.diff_side == "LEFT" {
                                    diff::Side::Old
                                } else {
                                    diff::Side::New
                                },
                                t.line?.try_into().ok()?,
                            ),
                            &t.id,
                        ))
                    })
                    .collect();
                self.set_review_annotations(notes);
                self.annotations_hash = revision;
                changed = true;
            }
        }
        changed
    }

    pub fn restoring_review(&self) -> Option<&Target> {
        let (key, _) = self.review_restore.as_ref()?;
        (self.screen == Screen::Review && self.review.as_ref() == Some(key)).then_some(key)
    }

    pub(crate) fn clear_change_selection(&mut self) {
        self.change_file = None;
    }
}

impl Drop for Panels {
    fn drop(&mut self) {
        self.terminals.shutdown();
    }
}

fn update_diff(diff: &mut DiffState, revision: &mut u64, patch: &str) -> bool {
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    patch.hash(&mut hash);
    let hash = hash.finish();
    if *revision != hash {
        crate::code_view::replace_files(diff, diff::parse(patch));
        *revision = hash;
        return true;
    }
    false
}

fn label(value: impl Into<String>, k: &Kit) -> El {
    text(value.into()).font(k.ty.ui).color(k.c.text_base).wrap()
}
fn action(label: &str, task: Task, s: &Workspace, k: &Kit) -> El {
    Button::new(label)
        .variant(ButtonVariant::Neutral)
        .disabled(live(s).app.services.busy(&task))
        .on_press(move |s: &mut Workspace| live_mut(s).app.task(task.clone()))
        .build(k)
}
pub(crate) fn scroll(content: El) -> El {
    col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(content)
}

pub fn show(s: &mut Workspace, screen: Screen) {
    if screen == Screen::Stats {
        crate::commands::open_stats(s);
        return;
    }
    if screen == Screen::Usage {
        if let Some(i) = crate::split::composer_target(live(s)).or(live(s).app.selected) {
            crate::commands::open_session_usage(s, i);
        }
        return;
    }
    if screen == Screen::Settings {
        let l = live_mut(s);
        if !l.panels.directory_loaded {
            l.panels.directory = TextEdit::new(&l.app.preferences.worktree_directory);
            l.panels.directory_loaded = true;
        }
        crate::settings::open(l);
        return;
    }
    if live(s).panels.screen == Screen::Remote
        && matches!(screen, Screen::Changes | Screen::Files | Screen::Terminal)
    {
        live_mut(s).panels.clear_routes();
        s.inspector.set_open(true);
        if screen == Screen::Changes {
            crate::remote::select_changes(s);
        } else {
            live_mut(s).panels.inspector = screen;
            if screen == Screen::Files {
                files::prepare_boat(s);
            }
        }
        return;
    }
    if screen == Screen::Worktrees {
        if let Some(project) = crate::checkouts::navigation_path(live(s)).map(str::to_owned) {
            crate::checkouts::manage(s, project);
        } else {
            let l = live_mut(s);
            l.checkouts.project = None;
            open_page(l, screen);
        }
        return;
    }
    if screen == Screen::Session {
        live_mut(s).session_menu = live(s).app.selected;
        return;
    }
    if matches!(screen, Screen::Files | Screen::Changes | Screen::Terminal) {
        live_mut(s).panels.clear_routes();
        s.inspector.set_open(true);
    }
    let live = live_mut(s);
    match screen {
        Screen::Files | Screen::Changes | Screen::Terminal => live.panels.inspector = screen,
        Screen::Fork | Screen::Timeline => live.panels.set_overlay(Some(screen)),
        _ => live.panels.screen = screen,
    }
    let Some(project) = live.app.active_project.clone() else {
        return;
    };
    match screen {
        Screen::Files => {
            live.app.refresh_files();
            if let Some(saved) = live.app.preferences.files.get(&project).cloned() {
                for path in saved.expanded {
                    live.app.task(Task::Directory {
                        project: project.clone(),
                        path,
                        offset: 0,
                    });
                }
                if let Some(path) = saved
                    .selected
                    .filter(|path| !saved.scroll.contains_key(path))
                    && let Some(line) = saved.line.get(&path)
                {
                    live.panels.pending_line = Some((project, path, *line));
                }
            }
        }
        Screen::Changes => live.app.task(Task::Git { project }),
        _ => {}
    }
}

pub(crate) fn find_files(s: &mut Workspace, content: bool) {
    show(s, Screen::Files);
    let panels = &mut live_mut(s).panels;
    panels.content_search = content;
    panels.search.focused = true;
}

pub fn view(s: &Workspace, k: &Kit, layers: &mut Vec<El>) -> El {
    let mut surface = col().w_full().grow(1.0).min_h(0.0).gap(10.0).padding(16.0);
    if let Some(error) = live(s).app.persistence_error() {
        surface = surface.child(label(error, k));
    }
    if let Some(project) = &live(s).app.active_project
        && let Some(error) = live(s)
            .app
            .services
            .checkouts
            .get(project)
            .and_then(|c| c.error.as_ref())
    {
        surface = surface.child(label(error, k));
    }
    surface.child(review(s, k, layers))
}

/// The surface behind a docked Files/Changes inspector. Docked routes use the
/// same fill so a Vercel detail pane sits on the shell instead of a raised card.
pub(crate) fn inspector_surface(k: &Kit) -> rune::Color {
    k.c.bg_base.mix(k.c.bg_deep, 0.55)
}

pub fn inspector(s: &Workspace, k: &Kit) -> El {
    let remote = live(s).panels.screen == Screen::Remote;
    let mut tabs = row().w_full().h(44.0).px(8.0).center_y().gap(4.0);
    for (name, screen) in [
        ("Files", Screen::Files),
        ("Changes", Screen::Changes),
        ("Terminal", Screen::Terminal),
    ] {
        let selected = live(s).panels.inspector == screen;
        let tab = ui::tab(name, selected, k)
            .on_press(move |s: &mut Workspace| show(s, screen))
            .h(30.0)
            .key(format!("nav-{}", name.to_lowercase()));
        tabs = tabs.child(tab);
    }
    let mut content = col()
        .key("inspector-panel")
        .w_full()
        .h_full()
        .min_h(0.0)
        .fill(inspector_surface(k))
        .border(1.0, k.c.border_base)
        .child(
            tabs.child(rune::el().grow(1.0)).child(
                quiet_button(&glyphs::CLOSE, "Hide inspector")
                    .on_press(|s: &mut Workspace| s.inspector.set_open(false))
                    .build(k)
                    .key("close-inspector"),
            ),
        )
        .child(rune::el().w_full().h(1.0).fill(k.c.border_base));
    if !remote
        && let Some(project) = &live(s).app.active_project
        && let Some(error) = live(s)
            .app
            .services
            .checkouts
            .get(project)
            .and_then(|c| c.error.as_ref())
    {
        content = content.child(ui::caption(error, k).color(k.c.danger.fg).padding(12.0));
    }
    content.child(match (remote, live(s).panels.inspector) {
        (true, Screen::Changes) => crate::remote::inspector(s, k),
        (true, Screen::Files) => files::boat(s, k),
        (_, Screen::Changes) => changes(s, k),
        (_, Screen::Terminal) => terminal::view(s, k),
        _ => files(s, k).padding(12.0),
    })
}
