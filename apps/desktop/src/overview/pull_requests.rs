use super::Target;
use crate::{
    Workspace, checkouts,
    live::{Live, live, live_mut},
    ui,
};
use caelum_core::application::{
    Workspace as Application,
    presentation::{CheckSummary, Outcome, timestamp},
};
use caelum_protocol::{GitHubPullRequest, GitHubPullRequestDetails, GitHubStatusCheck};
use rune::{Color, El, col, icon, row, text};
use rune_kit::Kit;

pub(crate) fn matching<'a>(
    app: &'a Application,
    query: &str,
) -> impl Iterator<Item = (&'a str, &'a GitHubPullRequest)> {
    let query = query.trim().to_lowercase();
    app.open_pull_requests()
        .into_iter()
        .filter(move |(project, pr)| {
            if query.is_empty() {
                return true;
            }
            let name = checkouts::project_name(app, app.group_path(project));
            ui::picker::matches_terms(
                &query,
                &[
                    &pr.title,
                    &format!("#{}", pr.number),
                    name,
                    project,
                    &pr.base_ref_name,
                    &pr.url,
                ],
            )
        })
}

pub(crate) fn open(
    s: &mut Workspace,
    project: String,
    url: String,
    split: bool,
    tx: &mut rune::Tx,
) {
    let l = live_mut(s);
    // Once the list has a review column, use it for subsequent results too.
    let split =
        split || (l.panels.screen == crate::panels::Screen::Overview && l.review_in_split());
    l.overview.preview_mode = super::PreviewMode::Automatic;
    l.overview.cursor = Some(Target::PullRequest {
        project: project.clone(),
        url: url.clone(),
    });
    crate::panels::open_review(s, project, url);
    if split {
        crate::split::open_review(s, tx);
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Status {
    Open,
    Draft,
    Merged,
    Closed,
}

impl Status {
    pub(super) fn of(pr: &GitHubPullRequest, details: Option<&GitHubPullRequestDetails>) -> Self {
        match details.map(|d| d.state.as_str()) {
            Some("MERGED") => Self::Merged,
            Some("CLOSED") => Self::Closed,
            _ if pr.is_draft => Self::Draft,
            _ => Self::Open,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Open => "Open",
            Self::Draft => "Draft",
            Self::Merged => "Merged",
            Self::Closed => "Closed",
        }
    }

    pub(super) fn display(self, pr: &GitHubPullRequest, k: &Kit) -> (&'static str, Color) {
        let tone = match self {
            Self::Open => match pr.review_decision.as_deref() {
                Some("CHANGES_REQUESTED") => return ("Changes requested", k.c.warning.fg),
                Some("REVIEW_REQUIRED") => return ("Review required", k.c.warning.fg),
                Some("APPROVED") => return ("Approved", k.c.success.fg),
                _ => k.c.success.fg,
            },
            Self::Draft => k.c.text_muted,
            Self::Merged => crate::theme::merged_pull_request(k),
            Self::Closed => k.c.danger.fg,
        };
        (self.label(), tone)
    }
}

struct Item<'a> {
    project: &'a str,
    pr: &'a GitHubPullRequest,
    details: Option<&'a GitHubPullRequestDetails>,
    status: Status,
}

impl Item<'_> {
    fn target(&self) -> Target {
        Target::PullRequest {
            project: self.project.into(),
            url: self.pr.url.clone(),
        }
    }
}

// Keep keyboard traversal in exactly the same group order as the visible list.
fn items(l: &Live) -> Vec<Item<'_>> {
    let mut items: Vec<_> = matching(&l.app, &l.overview.search.text)
        .map(|(project, pr)| {
            let details = l
                .app
                .services
                .reviews
                .get(&(project.into(), pr.url.clone()))
                .and_then(|r| r.details());
            Item {
                project,
                pr,
                details,
                status: Status::of(pr, details),
            }
        })
        .collect();
    items.sort_by_key(|item| item.status);
    items
}

pub(super) fn targets(l: &Live) -> Vec<Target> {
    items(l).iter().map(Item::target).collect()
}

pub(super) fn changes(added: u64, removed: u64, k: &Kit) -> El {
    row()
        .center_y()
        .gap(6.)
        .child(ui::metadata(format!("+{added}"), k).color(k.c.success.fg))
        .child(ui::metadata(format!("−{removed}"), k).color(k.c.danger.fg))
}

fn checks(checks: &[GitHubStatusCheck], k: &Kit) -> El {
    let summary = CheckSummary::new(Some(checks));
    let tone = match summary.outcome {
        Outcome::Success => k.c.success.fg,
        Outcome::Failure => k.c.danger.fg,
        Outcome::Running | Outcome::Interrupted => k.c.warning.fg,
        _ => k.c.text_muted,
    };
    ui::caption(&summary.detail, k)
        .color(tone)
        .truncate()
        .shrink()
        .min_w(0.)
        .help(match summary.first_failure {
            Some(name) => format!("{}\n{name}", summary.detail),
            None => summary.detail,
        })
}

pub(super) fn view(s: &Workspace, width: f32, k: &Kit) -> El {
    let l = live(s);
    let items = items(l);
    if items.is_empty() {
        let label = if l.overview.search.text.trim().is_empty() {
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
        .gap(18.)
        .focus_group();
    for group in items.chunk_by(|a, b| a.status == b.status) {
        let label = group[0].status.label();
        let rows = group.iter().map(|item| pr_row(l, item, width, k));
        list = list.child(
            col()
                .w_full()
                .gap(6.)
                .child(ui::group_heading(label, k))
                .child(ui::group_rows(rows, k).px(6.).py(2.)),
        );
    }
    list
}

fn pr_row(l: &Live, item: &Item, width: f32, k: &Kit) -> El {
    let pr = item.pr;
    let project = item.project;
    let target = item.target();
    let selected = l.overview.cursor.as_ref() == Some(&target);
    let name = checkouts::project_name(&l.app, l.app.group_path(project));
    let (status, tone) = item.status.display(pr, k);
    let summary = pr.summary.as_ref();
    let counts = summary
        .map(|m| (m.additions, m.deletions))
        .or_else(|| item.details.map(|d| (d.additions, d.deletions)));
    let jobs = item
        .details
        .and_then(|d| d.status_check_rollup.as_deref())
        .or_else(|| summary?.status_check_rollup.as_deref())
        .filter(|c| !c.is_empty());
    let meta = format!("{name} · #{} · into {}", pr.number, pr.base_ref_name);
    let detail = row()
        .w_full()
        .center_y()
        .gap(6.)
        .child(
            ui::caption(&meta, k)
                .truncate()
                .shrink()
                .min_w(0.)
                .help_when_truncated(&meta),
        )
        .children(jobs.map(|jobs| {
            // Let a long base branch yield before cutting off check outcomes.
            row()
                .min_w(0.)
                .max_w(width * 0.64)
                .shrink_by(0.)
                .gap(6.)
                .center_y()
                .child(ui::caption("·", k).a11y_hidden())
                .child(checks(jobs, k))
        }));
    let age = summary.and_then(|m| {
        let at = timestamp(&m.updated_at)?;
        Some(
            ui::metadata(l.overview.age(Some(at), l.feed.displayed_at()), k)
                .help(format!("Updated {}", m.updated_at)),
        )
    });
    let primary = row()
        .w_full()
        .gap(10.)
        .center_y()
        .child(
            text(&pr.title)
                .font(crate::theme::row_title(k))
                .color(k.c.text_base)
                .truncate()
                .grow(1.)
                .min_w(0.)
                .help_when_truncated(&pr.title),
        )
        .children(
            counts
                .filter(|_| width >= 360.)
                .map(|(added, removed)| changes(added, removed, k)),
        )
        .children(age.map(|age| row().min_w(34.).justify_end().child(age)));
    let content = row()
        .w_full()
        .px(8.)
        .py(10.)
        .gap(10.)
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
                .child(detail),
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
        .on_press(move |s: &mut Workspace, tx: &mut rune::Tx| target.clone().press(s, tx));
    crate::context::pull_request(item, project.into(), pr.url.clone())
}
