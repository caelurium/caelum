use super::{PULL_REQUEST, Target};
use crate::{
    Workspace, checkouts,
    live::{live, live_mut},
    ui,
};
use caelum_core::application::Workspace as Application;
use caelum_protocol::GitHubPullRequest;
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
    l.overview.cursor = Some(Target::PullRequest {
        project: project.clone(),
        url: url.clone(),
    });
    crate::panels::open_review(s, project, url);
    if split {
        crate::split::open_review(s, tx);
    }
}

pub(super) fn view(s: &Workspace, k: &Kit) -> El {
    let l = live(s);
    let app = &l.app;
    let prs: Vec<_> = matching(app, &l.overview.search.text).collect();
    if prs.is_empty() {
        return if l.overview.search.text.trim().is_empty() {
            ui::empty(
                "No open pull requests",
                "Open pull requests for active branches across your projects appear here.",
                k,
            )
        } else {
            ui::empty("No matching pull requests", "", k)
        };
    }
    let mut list = col()
        .key("overview-prs")
        .role("list")
        .label("Pull requests")
        .w_full()
        .gap(4.0)
        .focus_group();
    for (project, pr) in prs {
        let name = checkouts::project_name(app, app.group_path(project));
        let selected = matches!(&l.overview.cursor, Some(Target::PullRequest { project: owner, url }) if owner == project && *url == pr.url);
        // The checkout's PR row only carries review metadata; lifecycle state
        // (merged/closed) lives in the review cache for the same URL. Prefer it
        // so a closed or merged pull request is not painted as approved/open.
        let lifecycle = app
            .services
            .reviews
            .get(&(project.to_owned(), pr.url.clone()))
            .and_then(|review| review.details())
            .map(|details| details.state.as_str());
        let (status_label, status_tone) = match lifecycle {
            Some("MERGED") => ("Merged", crate::theme::merged_pull_request(k)),
            Some("CLOSED") => ("Closed", k.c.danger.fg),
            _ if pr.is_draft => ("Draft", k.c.text_muted),
            _ => match pr.review_decision.as_deref() {
                Some("CHANGES_REQUESTED") => ("Changes requested", k.c.warning.fg),
                Some("APPROVED") => ("Approved", k.c.success.fg),
                Some("REVIEW_REQUIRED") => ("Review required", k.c.warning.fg),
                _ => ("Open", k.c.success.fg),
            },
        };
        let project_owned = project.to_owned();
        let context_project = project_owned.clone();
        let url = pr.url.clone();
        let context_url = url.clone();
        let item = k
            .interactive(
                row()
                    .w_full()
                    .px(12.0)
                    .py(8.0)
                    .gap(10.0)
                    .center_y()
                    .radius(k.radius.md)
                    .fill(if selected {
                        k.c.hover
                    } else {
                        Color::TRANSPARENT
                    })
                    .child(
                        icon(&PULL_REQUEST, 14.0)
                            .color(k.c.icon_muted)
                            .a11y_hidden(),
                    )
                    .child(
                        col()
                            .grow(1.0)
                            .min_w(0.0)
                            .gap(2.0)
                            .child(
                                text(&pr.title)
                                    .font(crate::theme::row_title(k))
                                    .color(k.c.text_base)
                                    .truncate()
                                    .shrink()
                                    .min_w(0.0),
                            )
                            .child(
                                ui::metadata(
                                    format!("{name} · #{} · into {}", pr.number, pr.base_ref_name),
                                    k,
                                )
                                .truncate()
                                .shrink()
                                .min_w(0.0),
                            ),
                    )
                    .child(
                        text(status_label)
                            .font(k.ty.small_medium)
                            .color(status_tone),
                    ),
            )
            .key(crate::code_view::source_key(&pr.url, "pull-request"))
            .role("button")
            .label(format!("#{} {}", pr.number, pr.title))
            .help(format!(
                "{name} · #{} · {}\ninto {}",
                pr.number, pr.title, pr.base_ref_name
            ))
            .focusable(true)
            .focus_selected(selected)
            .focus_ring(1.5, 0.0, k.c.border_focus)
            .on_press_tx(move |s: &mut Workspace, tx| {
                open(s, project_owned.clone(), url.clone(), false, tx);
            });
        list = list.child(crate::context::pull_request(
            item,
            context_project,
            context_url,
        ));
    }
    list
}
