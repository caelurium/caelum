use caelum_core::application::Task;
use caelum_protocol::GitHubPullRequestDetails;
use rune::{El, col, icon, row, text};
use rune_kit::Kit;

use crate::{
    Workspace,
    live::{live, live_mut},
    panels::Screen,
    quiet_button, ui,
};

pub(crate) fn repository_number(url: &str) -> Option<(&str, &str)> {
    let (_, rest) = url.split_once("://")?;
    let (_, path) = rest.split_once('/')?;
    path.split_once("/pull/")
}

pub(crate) fn navigation(s: &Workspace, k: &Kit) -> El {
    let l = live(s);
    let target = l.panels.review.as_ref();
    let details = target
        .and_then(|key| l.app.services.reviews.get(key))
        .and_then(|review| review.details());
    let full = l.panels.screen == Screen::Review;
    let restore_split = l.review_in_split();
    let mut navigation = row().w_full().center_y().gap(6.0).children(full.then(|| {
        quiet_button(
            &ui::BACK,
            if restore_split {
                "Back to split"
            } else if l.review_covers_overview() {
                "Back to Overview"
            } else if l.panels.review_return == Screen::Home {
                "Back to Home"
            } else {
                "Back to session"
            },
        )
        .on_press(|s: &mut Workspace, tx: &mut rune::Tx| {
            let l = live_mut(s);
            if l.panels.review_return == Screen::Conversation
                && l.app.remote.saved.selected.is_none()
                && !l.split.is_open()
                && let Some(index) = l
                    .panels
                    .review
                    .as_ref()
                    .and_then(|(project, url)| l.app.pull_request_session(project, url))
            {
                l.app.select(index);
                l.panels.archived = l.app.sessions[index].archived();
            }
            super::return_to_workspace(s, tx);
        })
        .build(k)
        .key("back-to-session")
    }));
    if let Some((project, url)) = target {
        let (repository, number) = repository_number(url).unwrap_or(("Pull request", ""));
        navigation = navigation
            .child(
                ui::caption(repository, k)
                    .truncate()
                    .min_w(0.0)
                    .shrink()
                    .help(url)
                    .key("review-repository"),
            )
            .children((!number.is_empty()).then(|| {
                ui::metadata(format!("#{number}"), k)
                    .color(k.c.text_base)
                    .key("review-number")
            }))
            .children(details.map(|details| state(details, k)))
            .child(rune::el().grow(1.0))
            .children((full && !restore_split && l.can_split_review()).then(|| {
                quiet_button(
                    crate::split::SplitOrientation::Vertical.icon(),
                    "Split right",
                )
                .on_press(crate::split::open_review)
                .build(k)
                .key("review-split-right")
            }));
        let link = url.clone();
        let project = project.clone();
        let url = url.clone();
        navigation = navigation
            .children(super::composer::trigger(s, k))
            .child(
                quiet_button(&ui::EXTERNAL, "Open pull request on GitHub")
                    .on_press(move |_: &mut Workspace, tx: &mut rune::Tx| {
                        let _ = tx.open_url(&link);
                    })
                    .build(k)
                    .key("review-github"),
            )
            .child(
                quiet_button(&ui::REFRESH, "Refresh review")
                    .on_press(move |s: &mut Workspace| {
                        let l = live_mut(s);
                        l.app.services.refresh_review(&project, &url);
                        l.app.task(Task::Details {
                            project: project.clone(),
                            url: url.clone(),
                        });
                    })
                    .build(k)
                    .key("review-refresh"),
            );
    } else {
        navigation = navigation.child(ui::caption("Pull requests", k));
    }
    navigation
}

pub(super) fn view(s: &Workspace, k: &Kit) -> El {
    let l = live(s);
    let target = l.panels.review.as_ref();
    let details = target
        .and_then(|key| l.app.services.reviews.get(key))
        .and_then(|review| review.details());
    let mut header = col()
        .key("review-header")
        .w_full()
        .gap(6.0)
        .children((!l.dedicated_workspace()).then(|| navigation(s, k)));
    let Some(details) = details else {
        return header;
    };
    let author = details
        .author
        .as_ref()
        .map_or("Unknown author", |author| author.login.as_str());
    let compact = super::compact();
    header = header
        .child(
            text(&details.pull_request.title)
                .key("review-title")
                .font(if compact {
                    rune::TextStyle::new(18.0, 600.0).lh(24.0)
                } else {
                    crate::theme::page_title()
                })
                .color(k.c.text_base)
                .wrap()
                .max_lines(2)
                .help_when_truncated(&details.pull_request.title),
        )
        .child(
            row()
                .w_full()
                .center_y()
                .gap(8.0)
                .child(
                    ui::caption(author, k)
                        .max_w(120.0)
                        .shrink()
                        .min_w(0.0)
                        .truncate()
                        .help(format!("Opened by {author}")),
                )
                .child(ui::caption("·", k).a11y_hidden())
                .child(
                    row()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(6.0)
                        .center_y()
                        .child(branch(&details.head_ref_name, true, k))
                        .child(icon(&rune_kit::glyphs::ARROW_RIGHT, 12.0).color(k.c.icon_muted))
                        .child(branch(&details.pull_request.base_ref_name, false, k)),
                ),
        );
    let mut tabs = ui::segmented_track().label("Pull request");
    for (tab, name) in ["Overview", "Files changed"].into_iter().enumerate() {
        let mut segment = ui::segment(name, l.panels.review_view.tab == tab, k);
        if tab == 1 {
            segment = segment
                .label(format!("{name} ({})", details.changed_files))
                .gap(6.0)
                .child(ui::metadata(details.changed_files.to_string(), k).a11y_hidden());
        }
        tabs = tabs.child(
            segment
                .on_press(move |s: &mut Workspace| live_mut(s).panels.review_view.tab = tab)
                .key(format!("review-tab-{tab}")),
        );
    }
    header
        .child(
            row()
                .w_full()
                .flex_wrap()
                .center_y()
                .justify_between()
                .gap(6.0)
                .child(tabs)
                .child(
                    row()
                        .gap(6.0)
                        .child(
                            ui::metadata(format!("+{}", details.additions), k)
                                .color(k.c.success.fg),
                        )
                        .child(
                            ui::metadata(format!("−{}", details.deletions), k).color(k.c.danger.fg),
                        ),
                )
                .children(target.and_then(|key| {
                    l.app
                        .services
                        .reviews
                        .get(key)
                        .filter(|review| review.cached())
                        .map(|_| {
                            let loading = l.app.services.busy(&Task::Details {
                                project: key.0.clone(),
                                url: key.1.clone(),
                            });
                            ui::caption(
                                if loading {
                                    "Cached · refreshing"
                                } else {
                                    "Cached"
                                },
                                k,
                            )
                            .key("review-cached")
                        })
                })),
        )
        .child(ui::divider(k))
}

fn branch(name: &str, head: bool, k: &Kit) -> El {
    ui::metadata(name, k)
        .key(if head { "review-head" } else { "review-base" })
        .color(if head { k.c.text_base } else { k.c.text_muted })
        .truncate()
        .shrink()
        .min_w(0.0)
        .max_w(280.0)
        .help(format!(
            "{} branch: {name}",
            if head { "Head" } else { "Base" }
        ))
}

fn state(details: &GitHubPullRequestDetails, k: &Kit) -> El {
    let (name, color) = match details.state.as_str() {
        "MERGED" => ("Merged", crate::theme::merged_pull_request(k)),
        "CLOSED" => ("Closed", k.c.danger.fg),
        _ if details.pull_request.is_draft => ("Draft", k.c.text_muted),
        "OPEN" => ("Open", k.c.success.fg),
        other => (other, k.c.text_muted),
    };
    row()
        .center_y()
        .gap(5.0)
        .pl(3.0)
        .child(
            rune::el()
                .size(6.0, 6.0)
                .radius(3.0)
                .fill(color)
                .a11y_hidden(),
        )
        .child(ui::caption(name, k).key("review-state"))
}
