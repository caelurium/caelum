use super::{Item, Status, changes, checks, viewport};
use crate::{
    Workspace, checkouts, context,
    live::{Live, live, live_mut},
    merge, overview, panels, quiet_button, ui,
};
use caelum_core::application::{FeedSession, Review, presentation::CheckSummary};
use rune::{El, Tx, col, el, icon, row, text};
use rune_kit::{ButtonVariant, Kit, ScrollBar, glyphs};
use std::collections::BTreeSet;

#[derive(Clone, Copy, Default, PartialEq)]
pub(super) enum Tab {
    #[default]
    Summary,
    Files,
    Checks,
}

pub(super) fn view(s: &Workspace, item: &Item, width: f32, height: f32, k: &Kit) -> El {
    let l = live(s);
    let tab = l.overview.prs.tab;
    let inset = if width < 560. { 14. } else { 22. };
    let mut pane = col()
        .key("overview-preview")
        .role("region")
        .label("Pull request detail")
        .min_w(0.)
        .w(0.)
        .grow(1.)
        .h_full()
        .min_h(0.)
        .child(actions(s, item, width, k).px(inset).py(12.))
        .child(ui::divider(k))
        .child(
            col()
                .w_full()
                .px(inset)
                .pt(if height < 680. { 12. } else { 18. })
                .gap(6.)
                .child(
                    text(&item.pr.title)
                        .key("pr-title")
                        .role("heading")
                        .font(rune::TextStyle::new(19., 600.).lh(25.).tracking(-0.3))
                        .color(k.c.text_base)
                        .wrap_anywhere()
                        .max_lines(2)
                        .help_when_truncated(&item.pr.title),
                )
                .child(metadata(l, item, width, k))
                .child(tabs(item, tab, k).mt(4.).mb(4.)),
        )
        .child(ui::divider(k));
    let error = item.review.and_then(|r| r.error.as_deref());
    if let Some(error) = error {
        pane = pane.child(
            ui::caption(error, k)
                .color(k.c.warning.fg)
                .wrap_anywhere()
                .max_lines(2)
                .help_when_truncated(error)
                .px(inset)
                .pt(8.),
        );
    }
    if tab == Tab::Files {
        return pane.child(
            if let Some(review) = item.review.filter(|r| r.files_loaded()) {
                panels::preview_files(s, item.project, &item.pr.url, review, height, k).px(inset)
            } else if error.is_some() {
                ui::empty("Changed files unavailable", "", k)
            } else {
                ui::skeleton("Loading changed files", 4, k).px(inset)
            },
        );
    }
    let mut body = col().w_full().px(inset).pt(16.).pb(24.).gap(18.);
    if tab == Tab::Summary {
        body = body.children(review_metadata(item, k));
        if let Some(d) = item.details {
            if !d.body.trim().is_empty() {
                body = body.child(
                    col()
                        .key("overview-preview-description")
                        .role("document")
                        .label("Pull request description")
                        .w_full()
                        .child(panels::review_markdown(
                            s,
                            k,
                            item.project,
                            &item.pr.url,
                            &d.head_ref_oid,
                            d.body.trim(),
                            None,
                        )),
                );
            }
        } else if error.is_none() {
            body = body.child(ui::skeleton("Loading pull request", 3, k));
        }
    }
    if let Some(jobs) = item.checks().filter(|checks| !checks.is_empty()) {
        let detailed = tab == Tab::Checks;
        let actions = item
            .review
            .filter(|r| detailed && !r.cached())
            .and_then(Review::head)
            .map(|head| (item.project, item.pr.url.as_str(), head));
        let mut list = col().key("pr-checks").role("list").label("Checks").w_full();
        if !detailed {
            list = list.child(ui::divider(k)).child(
                text("Checks")
                    .font(k.ty.ui_medium)
                    .color(k.c.text_base)
                    .pt(14.)
                    .pb(6.),
            );
        }
        body = body.child(list.child(merge::check_list(s, k, jobs, actions).key("pr-jobs")));
    } else if tab == Tab::Checks {
        body = body.child(ui::caption(CheckSummary::new(item.checks()).title, k));
    }
    pane.child(
        viewport("overview-rail")
            .w_full()
            .h(0.)
            .grow(1.)
            .child(body)
            .scroll_bar(k),
    )
}

fn actions(s: &Workspace, item: &Item, width: f32, k: &Kit) -> El {
    let l = live(s);
    let pr = item.pr;
    let (status, tone) = item.display(k);
    let name = panels::repository_number(&pr.url)
        .map(|(repo, _)| repo)
        .unwrap_or_else(|| checkouts::project_name(&l.app, l.app.group_path(item.project)));
    let link = pr.url.clone();
    let target = item.target();
    let files = l.overview.prs.tab == Tab::Files;
    let compact = width < 660.;
    let review = ui::Button::new(if compact {
        "Review"
    } else if files {
        "Open full review"
    } else {
        "Open review"
    })
    .variant(ButtonVariant::Contrast)
    .on_press_tx(move |s: &mut Workspace, tx| {
        let path = live(s)
            .overview
            .prs
            .files
            .path()
            .filter(|_| files)
            .map(str::to_owned);
        target.clone().open(s, false, tx);
        if let Some(path) = path {
            panels::reveal_review_file(s, &path, tx);
        }
    })
    .build(k)
    .px(10.)
    .h(28.)
    .key("overview-preview-open");
    let session = l.app.pull_request_session(item.project, &pr.url);
    let destination = if let Some(index) = session {
        ui::Button::new(if compact { "Session" } else { "Open session" })
            .variant(ButtonVariant::GhostMuted)
            .on_press_tx(move |s, tx| overview::choose(s, &FeedSession::Local(index), tx))
            .build(k)
            .key("overview-preview-session")
    } else {
        let project = item.project.to_owned();
        ui::Button::new(if compact { "Worktree" } else { "Open worktree" })
            .variant(ButtonVariant::GhostMuted)
            .disabled(!l.app.checkout_available(&project))
            .on_press(move |s: &mut Workspace| checkouts::select(s, &project))
            .build(k)
            .key("pr-worktree")
            .help(item.project)
    };
    row()
        .key("pr-actions")
        .w_full()
        .min_w(0.)
        .center_y()
        .gap(4.)
        .child(
            icon(&ui::PULL_REQUEST, 14.)
                .color(tone)
                .label(status)
                .help(status)
                .mr(2.),
        )
        .child(
            ui::caption(name, k)
                .min_w(0.)
                .shrink()
                .truncate_middle()
                .help(&pr.url),
        )
        .child(ui::metadata(format!("#{}", pr.number), k).color(k.c.text_base))
        .child(
            quiet_button(&ui::EXTERNAL, "Open pull request on GitHub")
                .on_press(move |_: &mut Workspace, tx: &mut Tx| {
                    let _ = tx.open_url(&link);
                })
                .build(k)
                .key("overview-preview-github"),
        )
        .child(el().grow(1.).min_w(0.))
        .child(review)
        .child(destination.px(6.).h(28.))
        .child(context::pull_request_button(
            s,
            k,
            item.project.to_owned(),
            pr.url.clone(),
        ))
        .child(
            quiet_button(&glyphs::CLOSE, "Close pull request")
                .on_press(overview::inspector::dismiss)
                .build(k)
                .key("overview-preview-close"),
        )
}

fn metadata(l: &Live, item: &Item, width: f32, k: &Kit) -> El {
    let base = item
        .details
        .map_or(&item.pr.base_ref_name, |d| &d.pull_request.base_ref_name);
    let branch = match (base.is_empty(), item.head()) {
        (false, Some(head)) => format!("{base} ← {head}"),
        (_, Some(head)) => head.to_owned(),
        _ => base.clone(),
    };
    let author = item.author().map(|a| {
        ui::caption(a, k)
            .max_w(width * 0.2)
            .truncate()
            .help_when_truncated(a)
    });
    let age = item.age(l, width < 520.).map(|age| ui::caption(age, k));
    let byline = author.is_some() || age.is_some();
    row()
        .key("pr-metadata")
        .w_full()
        .center_y()
        .gap(6.)
        .children(author)
        .children(age)
        .children((byline && !branch.is_empty()).then(|| ui::caption("·", k).a11y_hidden()))
        .child(
            ui::metadata(&branch, k)
                .key("pr-branch")
                .truncate_middle()
                .min_w(0.)
                .grow(1.)
                .help_when_truncated(&branch),
        )
        .children(item.details.map(|d| {
            let n = d.changed_files;
            ui::caption(
                if n == 1 {
                    "1 file".into()
                } else {
                    format!("{n} files")
                },
                k,
            )
        }))
        .children(item.counts().map(|(a, d)| changes(a, d, k)))
}

fn tabs(item: &Item, current: Tab, k: &Kit) -> El {
    let mut tabs = ui::segmented_track().key("pr-tabs").label("Pull request");
    for (tab, key, label) in [
        (Tab::Summary, "pr-tab-summary", "Summary"),
        (Tab::Files, "pr-tab-files", "Files"),
        (Tab::Checks, "pr-tab-checks", "Checks"),
    ] {
        let target = item.target();
        tabs = tabs.child(ui::segment(label, tab == current, k).key(key).on_press(
            move |s: &mut Workspace, tx: &mut Tx| {
                let l = live_mut(s);
                l.overview.cursor = Some(target.clone());
                if l.overview.prs.tab != tab {
                    l.overview.prs.tab = tab;
                    super::sync_files(l);
                    tx.scroll_to_instant("overview-rail", 0., 0.);
                }
            },
        ));
    }
    row()
        .w_full()
        .center_y()
        .gap(8.)
        .child(tabs.ml(-ui::CHOICE_INSET))
        .child(el().grow(1.).min_w(0.))
        .children(
            item.checks()
                .filter(|c| !c.is_empty())
                .map(|jobs| checks(jobs, true, k)),
        )
}

fn review_metadata(item: &Item, k: &Kit) -> Option<El> {
    let reviewers = item
        .review
        .into_iter()
        .flat_map(|r| &r.reviews)
        .filter_map(|c| c.author.as_ref().map(|a| a.login.as_str()))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect::<Vec<_>>();
    let labels = item
        .details
        .into_iter()
        .flat_map(|d| &d.labels)
        .map(|label| label.name.as_str())
        .collect::<Vec<_>>();
    let status = if item.status == Status::Open {
        item.decision()
    } else {
        Some(item.status.label())
    };
    let fields = [
        ("Reviewers", reviewers.join(", ")),
        ("Review status", status.unwrap_or_default().to_owned()),
        ("Labels", labels.join(", ")),
    ];
    let mut rows = col().key("pr-review-metadata").w_full().gap(6.);
    let mut visible = false;
    for (label, value) in fields {
        if value.is_empty() {
            continue;
        }
        visible = true;
        rows = rows.child(
            row()
                .w_full()
                .gap(12.)
                .child(ui::caption(label, k).w(96.))
                .child(
                    text(value)
                        .font(k.ty.small_medium)
                        .color(k.c.text_base)
                        .wrap_anywhere()
                        .min_w(0.)
                        .grow(1.),
                ),
        );
    }
    visible.then_some(rows)
}
