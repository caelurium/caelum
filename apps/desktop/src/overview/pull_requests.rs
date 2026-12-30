//! The PR inbox owns its selection and patch preview independently of full Review.
mod detail;

use super::{PreviewMode, Target, navigation, on_key, view::viewport};
use crate::{
    Workspace, checkouts,
    live::{Live, live, live_mut},
    panels, quiet_button,
    select::Select,
    ui,
};
use caelum_core::application::{
    Review, Task, Workspace as Application,
    presentation::{CheckSummary, Outcome, timestamp},
};
use caelum_protocol::{GitHubPullRequest, GitHubPullRequestDetails, GitHubStatusCheck};
use rune::{Color, El, Key, KeyEvent, Tx, col, el, icon, row, text};
use rune_kit::{Kit, ScrollBar};
use std::{cell::OnceCell, cmp::Reverse};

const PR_SPLIT_WIDTH: f32 = 900.;

#[derive(Default)]
pub(crate) struct State {
    sort: Sort,
    filter: Filter,
    menu: Option<Menu>,
    tab: detail::Tab,
    pub(crate) files: panels::ReviewPreview,
}

impl State {
    pub(super) fn reset_detail(&mut self) {
        self.menu = None;
        self.tab = detail::Tab::Summary;
        self.files = Default::default();
    }
}

#[derive(Default, Clone, Copy, PartialEq)]
enum Sort {
    #[default]
    Updated,
    Newest,
    Changes,
}

#[derive(Default, Clone, Copy, PartialEq)]
enum Filter {
    #[default]
    All,
    Open,
    Draft,
    ChangesRequested,
    ChecksFailing,
}

#[derive(Clone, Copy, PartialEq)]
enum Menu {
    Sort,
    Status,
}

impl Menu {
    fn key(self) -> &'static str {
        match self {
            Self::Sort => "pr-sort",
            Self::Status => "pr-status",
        }
    }

    fn select(self, state: &State) -> Select {
        const SORT: [(&str, Sort); 3] = [
            ("Updated", Sort::Updated),
            ("Newest", Sort::Newest),
            ("Changes", Sort::Changes),
        ];
        const STATUS: [(&str, Filter); 5] = [
            ("All", Filter::All),
            ("Open", Filter::Open),
            ("Draft", Filter::Draft),
            ("Changes requested", Filter::ChangesRequested),
            ("Checks failing", Filter::ChecksFailing),
        ];
        let select = match self {
            Self::Sort => Select::new(self.key(), &SORT.map(|o| o.0))
                .label("Sort pull requests")
                .current(SORT.iter().find(|o| o.1 == state.sort).map(|o| o.0)),
            Self::Status => Select::new(self.key(), &STATUS.map(|o| o.0))
                .label("Pull request status")
                .current(STATUS.iter().find(|o| o.1 == state.filter).map(|o| o.0)),
        };
        select
            .compact_menu()
            .open(state.menu == Some(self))
            .on_toggle(move |s: &mut Workspace| {
                let menu = &mut live_mut(s).overview.prs.menu;
                *menu = (*menu != Some(self)).then_some(self);
            })
            .on_close(|s: &mut Workspace| live_mut(s).overview.prs.menu = None)
            .on_choose(move |s: &mut Workspace, value, tx| {
                let state = &mut live_mut(s).overview.prs;
                match self {
                    Self::Sort => {
                        state.sort = SORT
                            .iter()
                            .find(|o| o.0 == value)
                            .map(|o| o.1)
                            .unwrap_or_default();
                    }
                    Self::Status => {
                        state.filter = STATUS
                            .iter()
                            .find(|o| o.0 == value)
                            .map(|o| o.1)
                            .unwrap_or_default();
                    }
                }
                navigation::search_changed(s, tx);
                tx.focus_when_shown("overview-search", false);
            })
    }
}

pub(super) fn menu_key(s: &mut Workspace, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let state = &mut live_mut(s).overview.prs;
    if ev.key == Key::Escape
        && let Some(menu) = state.menu.take()
    {
        tx.focus_when_shown(format!("{}-trigger", menu.key()), true);
        return true;
    }
    false
}

pub(crate) fn matching<'a>(
    app: &'a Application,
    query: &str,
) -> impl Iterator<Item = (&'a str, &'a GitHubPullRequest)> {
    matching_items(app, query).map(|item| (item.project, item.pr))
}

fn matching_items<'a>(app: &'a Application, query: &str) -> impl Iterator<Item = Item<'a>> {
    let query = query.trim().to_lowercase();
    app.open_pull_requests()
        .into_iter()
        .map(|(project, pr)| Item::new(app, project, pr))
        .filter(move |item| {
            if query.is_empty() {
                return true;
            }
            let (project, pr) = (item.project, item.pr);
            let name = checkouts::project_name(app, app.group_path(project));
            ui::picker::matches_terms(
                &query,
                &[
                    &pr.title,
                    &format!("#{}", pr.number),
                    name,
                    project,
                    &pr.base_ref_name,
                    item.head().unwrap_or_default(),
                    item.author().unwrap_or_default(),
                    &pr.url,
                ],
            )
        })
}

pub(crate) fn open(s: &mut Workspace, project: String, url: String, split: bool, tx: &mut Tx) {
    let l = live_mut(s);
    // Once the list has a review column, use it for subsequent results too.
    let split = split || (l.panels.screen == panels::Screen::Overview && l.review_in_split());
    l.overview.preview_mode = PreviewMode::Automatic;
    l.overview.cursor = Some(Target::PullRequest {
        project: project.clone(),
        url: url.clone(),
    });
    panels::open_review(s, project, url);
    if split {
        crate::split::open_review(s, tx);
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Status {
    Open,
    Draft,
    Merged,
    Closed,
}

impl Status {
    fn label(self) -> &'static str {
        match self {
            Self::Open => "Open",
            Self::Draft => "Draft",
            Self::Merged => "Merged",
            Self::Closed => "Closed",
        }
    }
}

struct Item<'a> {
    project: &'a str,
    pr: &'a GitHubPullRequest,
    review: Option<&'a Review>,
    details: Option<&'a GitHubPullRequestDetails>,
    status: Status,
    updated: OnceCell<Option<u64>>,
}

impl<'a> Item<'a> {
    fn new(app: &'a Application, project: &'a str, pr: &'a GitHubPullRequest) -> Self {
        let reviews = &app.services.reviews;
        let review = if reviews.is_empty() {
            None
        } else {
            reviews.get(&(project.into(), pr.url.clone()))
        };
        let details = review.and_then(Review::details);
        let status = match details.map(|d| d.state.as_str()) {
            Some("MERGED") => Status::Merged,
            Some("CLOSED") => Status::Closed,
            _ if pr.is_draft => Status::Draft,
            _ => Status::Open,
        };
        Self {
            project,
            pr,
            review,
            details,
            status,
            updated: OnceCell::new(),
        }
    }

    fn target(&self) -> Target {
        Target::PullRequest {
            project: self.project.into(),
            url: self.pr.url.clone(),
        }
    }

    fn decision(&self) -> Option<&'static str> {
        match self.pr.review_decision.as_deref() {
            Some("CHANGES_REQUESTED") => Some("Changes requested"),
            Some("REVIEW_REQUIRED") => Some("Review required"),
            Some("APPROVED") => Some("Approved"),
            _ => None,
        }
    }

    fn display(&self, k: &Kit) -> (&'static str, Color) {
        match self.status {
            Status::Open => match self.decision() {
                Some("Approved") => ("Approved", k.c.success.fg),
                Some(required) => (required, k.c.warning.fg),
                None => ("Open", k.c.success.fg),
            },
            Status::Draft => ("Draft", k.c.text_muted),
            Status::Merged => ("Merged", crate::theme::merged_pull_request(k)),
            Status::Closed => ("Closed", k.c.danger.fg),
        }
    }

    fn author(&self) -> Option<&str> {
        self.details
            .and_then(|d| d.author.as_ref())
            .or_else(|| self.pr.summary.as_ref()?.author.as_ref())
            .map(|a| a.login.as_str())
            .filter(|s| !s.is_empty())
    }

    fn head(&self) -> Option<&str> {
        self.details
            .map(|d| d.head_ref_name.as_str())
            .or_else(|| self.pr.summary.as_ref().map(|m| m.head_ref_name.as_str()))
            .filter(|s| !s.is_empty())
    }

    fn updated(&self) -> Option<u64> {
        // The default sort, row and preview share one RFC 3339 parse per item.
        *self
            .updated
            .get_or_init(|| timestamp(&self.pr.summary.as_ref()?.updated_at))
    }

    fn age(&self, l: &Live, compact: bool) -> Option<String> {
        let at = self.updated()?;
        let age = l.overview.frame.borrow_mut().age(at, l.feed.displayed_at());
        Some(match age {
            Some(age) if compact => age,
            Some(age) => format!("{age} ago"),
            None => "now".into(),
        })
    }

    fn counts(&self) -> Option<(u64, u64)> {
        self.details
            .map(|d| (d.additions, d.deletions))
            .or_else(|| self.pr.summary.as_ref().map(|m| (m.additions, m.deletions)))
    }

    fn checks(&self) -> Option<&[GitHubStatusCheck]> {
        // Cached patches are useful while refreshing; their check results may be stale.
        self.details
            .filter(|_| !self.review.is_some_and(Review::cached))
            .and_then(|d| d.status_check_rollup.as_deref())
            .or_else(|| self.pr.summary.as_ref()?.status_check_rollup.as_deref())
    }

    fn matches(&self, filter: Filter) -> bool {
        match filter {
            Filter::All => true,
            Filter::Open => self.status == Status::Open,
            Filter::Draft => self.status == Status::Draft,
            Filter::ChangesRequested => self.decision() == Some("Changes requested"),
            Filter::ChecksFailing => self.checks().is_some_and(|checks| {
                !checks.is_empty() && CheckSummary::new(Some(checks)).failed > 0
            }),
        }
    }

    fn sort_key(&self, sort: Sort) -> (Status, Reverse<Option<u64>>) {
        let rank = match sort {
            Sort::Updated => self.updated(),
            Sort::Newest => self
                .pr
                .summary
                .as_ref()
                .and_then(|s| timestamp(&s.created_at)),
            Sort::Changes => self.counts().map(|(a, d)| a.saturating_add(d)),
        };
        (self.status, Reverse(rank))
    }
}

fn filtered(l: &Live) -> impl Iterator<Item = Item<'_>> {
    matching_items(&l.app, &l.overview.search.text)
        .filter(|item| item.matches(l.overview.prs.filter))
}

pub(super) fn first_target(l: &Live) -> Option<Target> {
    filtered(l)
        .min_by_key(|item| item.sort_key(l.overview.prs.sort))
        .map(|item| item.target())
}

// Keep keyboard traversal in exactly the same group order as the visible list.
fn items(l: &Live) -> Vec<Item<'_>> {
    let mut items: Vec<_> = filtered(l).collect();
    items.sort_by_cached_key(|item| item.sort_key(l.overview.prs.sort));
    items
}

pub(super) fn targets(l: &Live) -> Vec<Target> {
    items(l).iter().map(Item::target).collect()
}

pub(super) fn sync_files(l: &mut Live) -> bool {
    let o = &mut l.overview;
    if o.prs.tab != detail::Tab::Files {
        return false;
    }
    let Some(Target::PullRequest { project, url }) = &o.frame.get_mut().preview else {
        return false;
    };
    o.prs.files.sync(&l.app, project, url)
}

pub(crate) fn changes(added: u64, removed: u64, k: &Kit) -> El {
    row()
        .center_y()
        .gap(6.)
        .child(ui::metadata(format!("+{added}"), k).color(k.c.success.fg))
        .child(ui::metadata(format!("−{removed}"), k).color(k.c.danger.fg))
}

fn checks(checks: &[GitHubStatusCheck], full: bool, k: &Kit) -> El {
    let summary = CheckSummary::new(Some(checks));
    let (caption, tone) = match summary.outcome {
        Outcome::Success => (
            if full {
                "All checks passed"
            } else {
                "Checks passing"
            }
            .into(),
            k.c.success.fg,
        ),
        Outcome::Failure => {
            let n = summary.failed;
            let label = match (full, n) {
                (false, _) => format!("{n} failed"),
                (true, 1) => "1 check failed".into(),
                _ => format!("{n} checks failed"),
            };
            (label, k.c.danger.fg)
        }
        Outcome::Running => ("Checks running".into(), k.c.warning.fg),
        Outcome::Interrupted => ("Cancelled".into(), k.c.warning.fg),
        _ => (summary.detail.clone(), k.c.text_muted),
    };
    row()
        .center_y()
        .gap(3.)
        .shrink()
        .min_w(0.)
        .child(ui::outcome(summary.outcome, k))
        .child(
            ui::caption(caption, k)
                .truncate()
                .shrink()
                .min_w(0.)
                .color(tone),
        )
        .help(match summary.first_failure {
            Some(name) => format!("{}\n{name}", summary.detail),
            None => summary.detail,
        })
}

fn refresh(s: &mut Workspace) {
    let l = live_mut(s);
    l.app.refresh_feed_pull_requests(None);
    if let Some(Target::PullRequest { project, url }) = l.overview.frame.get_mut().preview.clone() {
        l.app.services.refresh_review(&project, &url);
        l.app.task(Task::Details { project, url });
    }
}

fn toolbar(l: &Live, k: &Kit, layers: &mut Vec<El>) -> El {
    let state = &l.overview.prs;
    let search = ui::picker::sidebar(
        ui::picker::input(
            &l.overview.search,
            "Search pull requests",
            "Search pull requests…",
            k,
        )
        .on_input_key(on_key),
        "overview-search",
        &l.overview.search,
        |s| Some(&mut live_mut(s).overview.search),
        navigation::search_changed,
        k,
    );
    col()
        .w_full()
        .px(14.)
        .pt(14.)
        .pb(6.)
        .gap(6.)
        .child(search)
        .child(
            row()
                .w_full()
                .center_y()
                .gap(4.)
                .child(Menu::Sort.select(state).build(k, layers))
                .child(
                    Menu::Status
                        .select(state)
                        .build(k, layers)
                        .min_w(0.)
                        .shrink(),
                )
                .child(el().min_w(0.).grow(1.))
                .child(
                    quiet_button(&ui::REFRESH, "Refresh pull requests")
                        .on_press(refresh)
                        .build(k)
                        .key("overview-refresh"),
                ),
        )
}

pub(super) fn view(s: &Workspace, width: f32, height: f32, k: &Kit, layers: &mut Vec<El>) -> El {
    let l = live(s);
    let state = &l.overview;
    let items = items(l);
    let reviewing = l.review_in_split();
    let wide = l.window_width.get() >= PR_SPLIT_WIDTH && width >= 760. && !reviewing;
    // An explicit selection is owned by the URL; a live refresh must not redirect Enter.
    let selected = match &state.cursor {
        Some(Target::PullRequest { project, url }) => items
            .iter()
            .find(|item| item.project == project && item.pr.url == *url),
        None if wide && state.preview_mode != PreviewMode::Dismissed => items.first(),
        _ => None,
    };
    let preview =
        selected.filter(|_| wide || (state.preview_mode == PreviewMode::Requested && !reviewing));
    {
        let mut frame = state.frame.borrow_mut();
        frame.side_by_side = wide;
        frame.preview = preview.map(Item::target);
    }
    let mut workspace = row()
        .key("pr-workspace")
        .w_full()
        .grow(1.)
        .min_h(0.)
        .role("region")
        .label("Pull requests")
        .fill(k.c.surface_base);
    let split = wide && preview.is_some();
    let list_width = if split { (width * 0.37).round() } else { width };
    if wide || preview.is_none() {
        let list = col()
            .key("pr-master")
            .h_full()
            .min_h(0.)
            .min_w(0.)
            .child(toolbar(l, k, layers))
            .child(ui::divider(k))
            .child(
                viewport("overview-scroll")
                    .w_full()
                    .h(0.)
                    .grow(1.)
                    .child(list(l, &items, selected, k))
                    .scroll_bar(k),
            );
        workspace = workspace.child(if split {
            list.w(list_width)
        } else {
            list.w_full()
        });
    }
    if split {
        workspace = workspace.child(el().w(1.).h_full().fill(k.c.border_weak));
    }
    if let Some(item) = preview {
        let room = if split {
            width - list_width - 1.
        } else {
            width
        };
        workspace = workspace.child(detail::view(s, item, room, height, k));
    }
    workspace
}

fn list(l: &Live, items: &[Item], selected: Option<&Item>, k: &Kit) -> El {
    if items.is_empty() {
        let label =
            if l.overview.search.text.trim().is_empty() && l.overview.prs.filter == Filter::All {
                "No open pull requests"
            } else {
                "No matching pull requests"
            };
        return ui::empty(label, "", k);
    }
    let mut list = col()
        .key("overview-prs")
        .role("list")
        .label("Pull requests")
        .w_full()
        .px(8.)
        .pb(20.)
        .focus_group();
    for group in items.chunk_by(|a, b| a.status == b.status) {
        let label = group[0].status.label();
        list = list.child(
            ui::group_heading(&format!("{label} · {}", group.len()), k)
                .px(8.)
                .pt(14.)
                .pb(6.),
        );
        for (i, item) in group.iter().enumerate() {
            if i > 0 {
                list = list.child(ui::divider(k));
            }
            let active = selected.is_some_and(|s| s.pr.url == item.pr.url);
            list = list.child(pr_row(l, item, active, k));
        }
    }
    list
}

fn pr_row(l: &Live, item: &Item, selected: bool, k: &Kit) -> El {
    let pr = item.pr;
    let project = item.project;
    let target = item.target();
    let name = checkouts::project_name(&l.app, l.app.group_path(project));
    let (status, tone) = item.display(k);
    let meta = item
        .author()
        .map_or_else(|| name.to_owned(), |author| format!("{name} · {author}"));
    let primary = row()
        .w_full()
        .center_y()
        .gap(8.)
        .child(
            text(&pr.title)
                .font(crate::theme::row_title(k))
                .color(k.c.text_base)
                .truncate()
                .grow(1.)
                .min_w(0.)
                .help_when_truncated(&pr.title),
        )
        .child(ui::metadata(format!("#{}", pr.number), k))
        .children(item.counts().map(|(a, d)| changes(a, d, k)));
    let secondary = row()
        .w_full()
        .center_y()
        .gap(8.)
        .child(
            ui::caption(&meta, k)
                .truncate()
                .grow(1.)
                .min_w(0.)
                .help_when_truncated(&meta),
        )
        .children(
            item.checks()
                .filter(|c| !c.is_empty())
                .map(|c| checks(c, false, k)),
        )
        .children(item.age(l, false).map(|age| ui::caption(age, k)));
    let content = row()
        .w_full()
        .px(8.)
        .py(9.)
        .gap(8.)
        .child(
            icon(&ui::PULL_REQUEST, 14.)
                .mt(3.)
                .color(tone)
                .label(status)
                .help(status),
        )
        .child(
            col()
                .w(0.)
                .min_w(0.)
                .grow(1.)
                .gap(3.)
                .child(primary)
                .child(secondary),
        );
    let item = k
        .interactive(ui::selected_row(content, selected, k))
        .key(crate::code_view::source_key(&pr.url, "pull-request"))
        .role("button")
        .label(format!("#{} {}", pr.number, pr.title))
        .description(status)
        .help(format!(
            "{name} · #{} · {}\n{status} · into {}",
            pr.number, pr.title, pr.base_ref_name
        ))
        .focusable(true)
        .focus_selected(selected)
        .focus_ring(1.5, 0., k.c.border_focus)
        .on_press(move |s: &mut Workspace, tx: &mut Tx| target.clone().press(s, tx));
    crate::context::pull_request(item, project.into(), pr.url.clone())
}
