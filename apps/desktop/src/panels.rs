//! Native workspace views; all reads, mutations and response ownership are in core.
mod appearance;
mod changes;
mod context_breakdown;
mod feedback;
mod files;
pub(crate) mod handoff;
mod history;
mod inspector_view;
pub(crate) use inspector_view::surface as inspector_surface;
pub(crate) use inspector_view::view as inspector;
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
    Placement, back, open_detail, open_page, route_current, route_view, sync_routes, visit,
};
use overlays::Overlay;
pub(crate) use overlays::{Content, Removal};

mod queue;
mod recorded;
mod review;
mod task_rail;
mod terminal;
pub(crate) use terminal::{
    open as open_terminal, pane as terminal_pane, paste as terminal_paste,
    poll_open as poll_terminal_open, scene as terminal_scene, terminal_owner,
    terminal_panel_visible, toggle as toggle_terminal,
};
mod turn_latency;
mod turn_summary;

pub use crate::palette::destinations::open_launcher;
pub(crate) use appearance::State as AppearanceState;
pub(crate) use appearance::{appearance_settings, sync as sync_appearance};
pub use changes::select_change;
pub(crate) use changes::{change_row, layout as diff_layout, status_badge};
pub use context_breakdown::context_meter;
pub use context_breakdown::context_pill;
pub(crate) use context_breakdown::{compact_tokens, resolved_limit};
use files::find_next;
pub(crate) use files::{
    close_file, context_project as inspector_project, file_search_scene, poll as poll_files,
};
pub(crate) use links::open_chat_link;
pub use links::open_link;
pub use overlays::overlays;
pub use queue::composer_context;
pub use queue::poll_auto_resume;
pub use queue::queue_section;
pub(crate) use queue::queued_preview;
pub use review::open_review;
use review::review;
pub(crate) use review::review_navigation;
pub(crate) use review::{
    expand_review, markdown as review_markdown, restore_review, reveal_review_file,
    review_file_shortcut,
};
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
};
use caelum_core::application::{Task, Workspace as Application};
use rune::{El, Key, KeyEvent, ScrollSpec, TextEdit, Tx, col, text};
use rune_kit::{
    ButtonVariant, Kit,
    diff::{self, DiffState},
};
use std::{
    collections::HashSet,
    hash::{Hash, Hasher},
};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Screen {
    Home,
    Overview,
    Automations,
    #[default]
    Conversation,
    Files,
    Changes,
    Recorded,
    Worktrees,
    Subagents,
    Runner,
    Review,
    VmLogin,
    VmSetup,
    RemoveVm,
    VmStats,
    Settings,
    Session,
    Fork,
    Handoff,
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

/// The diff, its inline editor and its navigation state always travel together.
#[derive(Default)]
pub(crate) struct ReviewView {
    pub(crate) tab: usize,
    diff: DiffState,
    diff_hash: u64,
    annotations_hash: u64,
    position: crate::code_view::Position,
    restore: Option<[f32; 2]>,
    file: Option<String>,
    search: TextEdit,
    cursor: Option<String>,
    thread_order: Vec<review::ThreadLocation>,
    active_thread: Option<String>,
    expanded_threads: HashSet<String>,
    editor: Option<review::Editor>,
}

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
    pub settings_search_cursor: Option<crate::settings::SearchCursor>,
    pub(crate) settings_project: Option<String>,
    pub(crate) diagnostics: Option<crate::settings::diagnostics::Check>,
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
    pub(crate) review_view: ReviewView,
    review_nav: Option<bool>,
    pub(crate) merge_method: usize,
    pub(crate) merge_menu: bool,
    pub(crate) expanded_checks: HashSet<Target>,
    // Rune may finish an IME/focus event for a field after its review was invalidated.
    detached_review_input: TextEdit,
    browser: files::Browser,
    find: TextEdit,
    finding: Find,
    pub review: Option<(String, String)>,
    pub(crate) review_return: Screen,
    change_file: Option<(String, String)>,
    synced: Option<Revision>,
    review_cache: std::collections::HashMap<Target, ReviewView>,
    pub pending_line: Option<(String, String, usize)>,
    active_document: Option<(String, String)>,
    pending_scroll: Option<ScrollRestore>,
    active_review: Option<(String, String)>,
    change_diff: DiffState,
    change_hash: u64,
    change_positions: std::collections::HashMap<Target, crate::code_view::Position>,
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
            settings_search_cursor: None,
            settings_project: None,
            diagnostics: None,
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
            review_view: Default::default(),
            review_nav: None,
            merge_method: 0,
            merge_menu: false,
            expanded_checks: Default::default(),
            detached_review_input: TextEdit::new(""),
            browser: Default::default(),
            find: TextEdit::new(""),
            finding: Find::Closed,
            review: None,
            review_return: Screen::Conversation,
            change_file: None,
            synced: None,
            review_cache: Default::default(),
            pending_line: None,
            active_document: None,
            pending_scroll: None,
            active_review: None,
            change_diff: DiffState::new(diff::parse("")),
            change_hash: 0,
            change_positions: Default::default(),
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
        let Some(target) = self
            .active_document
            .clone()
            .filter(|t| self.documents.contains_key(t))
        else {
            return;
        };
        self.set_file_view(&target, FileView::Source);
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
    fn sync(&mut self, app: &Application, project: Option<String>, review_visible: bool) -> bool {
        let mut form_changed = self.worktree_mut().is_some_and(|form| form.sync(app));
        form_changed |= self.terminal.retain_open(app, &mut self.terminals);
        form_changed |= self.terminals.poll();
        if self
            .worktree()
            .is_some_and(crate::worktree::Form::selected_home_checkout)
        {
            self.clear_routes();
            self.set_overlay(None);
            self.worktree_form = None;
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
        let document = project.as_ref().and_then(|p| {
            app.services
                .checkouts
                .get(p)?
                .selected_file
                .as_ref()
                .map(|f| (p.clone(), f.clone()))
        });
        if document != self.active_document {
            self.browser.viewport = Default::default();
            if let Find::Open { cursor } = &mut self.finding {
                *cursor = None;
            }
            self.active_document = document.clone();
            if let Some((p, f)) = &document {
                let saved = app.preferences.files.get(p);
                if Task::file_preview(p, f).visual_preview()
                    || app.services.checkouts[p].binaries.contains_key(f)
                {
                    self.close_find();
                    self.pending_line = None;
                } else if self.pending_line.is_none() {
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
        let review = (review_visible && self.review_view.tab == 1)
            .then(|| self.review.clone())
            .flatten();
        if review != self.active_review {
            self.active_review = review.clone();
            if let Some(key) = review
                && let Some(offset) = self.review_view.position.get()
            {
                self.pending_scroll = Some(ScrollRestore {
                    target: ScrollTarget::Review(key),
                    offset,
                });
            }
        }
        let signature = (
            app.services.revision,
            document,
            self.change_file.clone(),
            review_visible.then(|| self.review.clone()).flatten(),
        );
        if self.synced.as_ref() == Some(&signature) {
            return form_changed;
        }
        self.synced = Some(signature);
        let mut changed = form_changed;
        if let Some((project, checkout)) = project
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
            if matches!(self.finding, Find::Open { .. })
                || (file.truncated && crate::code_view::svg_path(path))
            {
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
        if review_visible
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
            let view = &mut self.review_view;
            if !review.files_loaded() && !view.diff.files().is_empty() && view.restore.is_none() {
                view.restore = view.position.get();
            }
            if review.files_loaded() && view.diff_hash != revision {
                crate::code_view::replace_files(
                    &mut view.diff,
                    crate::code_view::review_files(review.files()),
                );
                view.diff_hash = revision;
                view.annotations_hash = 0;
                if view.file.is_none() {
                    view.file = review.files().first().map(|f| f.path.clone());
                }
                changed = true;
            }
            if review.files_loaded()
                && (review.next_page().is_none()
                    || view
                        .file
                        .as_ref()
                        .is_none_or(|path| review.files().iter().any(|f| &f.path == path)))
                && let Some(offset) = view.restore.take()
            {
                self.pending_scroll = Some(ScrollRestore {
                    target: ScrollTarget::Review(key.clone()),
                    offset,
                });
            }
            let mut hash = std::collections::hash_map::DefaultHasher::new();
            review.files_loaded().hash(&mut hash);
            review.next_page().hash(&mut hash);
            for thread in &review.threads {
                (
                    &thread.id,
                    &thread.path,
                    thread.line,
                    thread.original_line,
                    &thread.diff_side,
                    thread.is_resolved,
                    thread.is_outdated,
                    thread.comments.len(),
                )
                    .hash(&mut hash);
            }
            let revision = hash.finish();
            if view.annotations_hash != revision {
                view.sync_threads(review);
                view.annotations_hash = revision;
                changed = true;
            }
        }
        changed
    }

    pub fn restoring_review(&self) -> Option<&Target> {
        self.review_view.restore.and(self.review.as_ref())
    }

    pub(crate) fn clear_change_selection(&mut self) {
        self.change_file = None;
    }
}

impl crate::live::Live {
    pub(crate) fn sync_panels(&mut self) -> bool {
        let visible = self.review_visible();
        // An unqueued line comment lives only in its editor. Keep it across
        // navigation, but never expose it against another revision.
        let stale =
            self.panels
                .review_view
                .editor
                .as_ref()
                .is_some_and(|editor| {
                    !editor.owner.matches(&self.panels, &self.app)
                        || (!visible
                            && editor.is_empty()
                            && !self.split.deck.iter().any(|pane| {
                                matches!(pane, crate::split::SecondaryPane::Review(..))
                            }))
                });
        if stale {
            self.panels.review_view.set_review_editor(None);
        }
        self.panels
            .sync(&self.app, inspector_project(self), visible)
            || stale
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
    if matches!(screen, Screen::Files | Screen::Changes) {
        s.restore_docks();
    }
    if live(s).managed_thread() && screen == Screen::Changes {
        crate::remote::select_changes(s);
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
        if let Some(index) = live(s).app.selected {
            crate::context::session_button(s, index);
        }
        return;
    }
    if matches!(screen, Screen::Files | Screen::Changes) {
        live_mut(s).panels.clear_routes();
        s.inspector.set_open(true);
    }
    let live = live_mut(s);
    match screen {
        Screen::Files | Screen::Changes => live.panels.inspector = screen,
        Screen::Fork | Screen::Timeline => live.panels.set_overlay(Some(screen)),
        _ => live.panels.screen = screen,
    }
    let Some(project) = inspector_project(live) else {
        return;
    };
    match screen {
        Screen::Files => {
            files::refresh_project(live, &project);
            if let Some(saved) = live.app.preferences.files.get(&project)
                && let Some(path) = saved
                    .selected
                    .as_ref()
                    .filter(|p| !saved.scroll.contains_key(*p))
                && let Some(line) = saved.line.get(path)
            {
                live.panels.pending_line = Some((project, path.clone(), *line));
            }
        }
        Screen::Changes => {
            if let Some(i) = crate::split::composer_target(live)
                && live.app.sessions[i].scope.project == project
                && let Some(bindings) = live.app.sessions[i].projects.clone()
            {
                for binding in bindings {
                    live.app.task(Task::Git {
                        project: binding.worktree,
                    });
                }
            }
            live.app.task(Task::Git { project })
        }
        _ => {}
    }
}

pub(crate) fn find_files(s: &mut Workspace, content: bool) {
    if !s.inspector.is_open()
        || live(s).panels.inspector != Screen::Files
        || live(s).panels.route_id().is_some()
    {
        show(s, Screen::Files);
    }
    files::focus_search(live_mut(s), content);
}

fn checkout_error(s: &Workspace) -> Option<&str> {
    let l = live(s);
    l.app
        .services
        .checkouts
        .get(crate::checkouts::displayed_project(l)?)?
        .error
        .as_deref()
}

pub fn view(s: &Workspace, k: &Kit, layers: &mut Vec<El>) -> El {
    let mut surface = col().w_full().grow(1.0).min_h(0.0).gap(10.0).padding(16.0);
    if let Some(error) = live(s).app.persistence_error() {
        surface = surface.child(label(error, k).color(k.c.danger.fg).role("alert"));
    }
    if let Some(error) = checkout_error(s) {
        surface = surface.child(label(error, k).color(k.c.danger.fg).role("alert"));
    }
    surface.child(review(s, k, layers))
}
