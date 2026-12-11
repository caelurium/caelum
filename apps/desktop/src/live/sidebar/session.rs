use super::live;
use crate::{Workspace, quiet_button, ui};
use caelum_core::application::presentation::ActivityKind;
use caelum_protocol::GitHubPullRequest;
use rune::{El, icon, row};
use rune_kit::{Kit, glyphs};

pub(super) fn view(
    s: &Workspace,
    k: &Kit,
    index: usize,
    position: usize,
    count: usize,
    projects: bool,
) -> El {
    let l = live(s);
    if let Some(editor) =
        crate::commands::rename::view(s, index, crate::commands::rename::Place::Row, k)
    {
        return editor;
    }
    let app = &l.app;
    let session = &app.sessions[index];
    let selected = l.sidebar_focus().or(app.selected) == Some(index)
        && !matches!(
            l.panels.screen,
            crate::panels::Screen::Home | crate::panels::Screen::Overview
        );
    let error = session.error.as_deref().or_else(|| {
        session
            .conversation
            .failure
            .notice()
            .map(|n| n.message.as_str())
    });
    let personal = app
        .native_checkout(&session.scope.project)
        .filter(|checkout| checkout.ssh_machine_id().is_some());
    let (project, branch) = if session.unbound {
        ("General", "No project".to_owned())
    } else if let Some(checkout) = personal {
        let endpoint = checkout
            .ssh_machine_id()
            .and_then(|machine| app.remote.saved.ssh_machines.get(machine))
            .map(|machine| format!("SSH · {}", machine.display_address()))
            .unwrap_or_else(|| "SSH".to_owned());
        (
            checkout
                .machine()
                .map_or("SSH machine", |machine| machine.name.as_str()),
            endpoint,
        )
    } else {
        let project = crate::checkouts::project_name(app, app.group_path(&session.scope.project));
        let branch = app
            .session_branch(session)
            .unwrap_or("No branch")
            .to_owned();
        (project, branch)
    };
    let pending = app.needs_input(session);
    let activity = crate::activity::session_activity(s, index);
    let waiting = !session.archiving()
        && !session.deleting()
        && activity
            .as_ref()
            .is_some_and(|activity| activity.kind == ActivityKind::Background);
    let subagents = waiting && l.caches.rows.borrow_mut().running_subagents(index, session) > 0;
    let status = if pending {
        "Needs input"
    } else if session.archiving() {
        "Archiving…"
    } else if session.deleting() {
        "Deleting…"
    } else if session.stopping() {
        "Stopping…"
    } else if waiting {
        activity.as_ref().unwrap().label.as_str()
    } else if session.working() {
        "Working…"
    } else if error.is_some() {
        "Error"
    } else if session.loading() {
        "Loading…"
    } else if session.unread {
        "Unread"
    } else {
        ""
    };
    let ink = if pending {
        k.c.warning.icon
    } else if waiting {
        k.c.text_accent
    } else if error.is_some() {
        k.c.danger.fg
    } else if session.working() || session.unread {
        k.c.text_accent
    } else {
        k.c.text_muted
    };
    let mark = if session.working() && !pending && !waiting {
        Some(ui::busy_icon(&ui::MATRIX, 12.0, k))
    } else if !status.is_empty() {
        Some(
            rune::el()
                .size(6.0, 6.0)
                .radius(3.0)
                .fill(ink)
                .a11y_hidden(),
        )
    } else {
        None
    };
    let action_key = format!("session-actions-{index}");
    let action_visible = l
        .focus_key
        .as_ref()
        .is_some_and(|key| key.ends_with(&action_key))
        || crate::context::is_open_for(s, &action_key);
    let mut actions = row()
        .gap(2.0)
        .pl(4.0)
        .center_y()
        .radius(k.radius.md)
        .fill(
            k.c.bg_deep
                .mix(k.c.text_base, if selected { 0.10 } else { 0.05 }),
        )
        .group_motion(k.motion.control, k.motion.control)
        .group_opacity(if action_visible { 1.0 } else { 0.0 }, 1.0)
        .child(
            quiet_button(&ui::MORE, "Session actions")
                .on_press(move |s: &mut Workspace| crate::context::session_button(s, index))
                .build(k)
                .size(20.0, 20.0)
                .key(action_key),
        );
    if !super::super::archive_disabled(l, index) {
        actions = actions.child(
            quiet_button(&glyphs::CLOSE, "Close")
                .on_press(move |s: &mut Workspace| {
                    let l = super::live_mut(s);
                    if l.app.sessions[index].archived() {
                        l.request_delete_session(index);
                    } else {
                        l.archive(index, true);
                    }
                })
                .build(k)
                .size(20.0, 20.0)
                .key("close")
                .focusable(false),
        );
    }
    let pull_request = app
        .session_pull_request(session)
        .map(|pr| {
            let lifecycle = app
                .services
                .reviews
                .get(&(session.scope.project.clone(), pr.url.clone()))
                .and_then(|review| review.details())
                .map(|details| details.state.as_str());
            pull_request_button(pr, lifecycle, &session.scope.project, k)
                .key(format!("session-pull-request-{index}"))
        })
        .or_else(|| {
            app.session_merged_pull_request_number(session)
                .map(|number| merged_badge(number, k).key(format!("session-merged-{index}")))
        });
    let badge = if pending || waiting {
        Some((
            if pending || subagents {
                status
            } else {
                "Waiting on commands"
            },
            status,
            ink,
            Some(if pending {
                format!("session-input-{index}")
            } else {
                format!("session-waiting-{index}")
            }),
        ))
    } else if !status.is_empty() {
        Some((status, status, ink, None))
    } else if session.archived() && l.commands.sessions.is_some() {
        Some(("Archived", "Archived", k.c.text_muted, None))
    } else {
        None
    };
    let glyph = mark.is_none().then(|| {
        icon(ui::provider_glyph(session.scope.provider), 14.0)
            .color(k.c.icon_muted)
            .a11y_hidden()
    });
    let age = super::age(session.last_activity, l.feed.displayed_at()).0;
    let item = super::row::Card {
        glyph,
        project: (!projects).then_some(project),
        pull_request,
        status: badge,
        detail: &branch,
        title: &session.title,
        age: &age,
        mark,
        actions: Some(actions),
    }
    .build(k, selected, position, count)
    .description(format!(
        "{project}, {branch}, {}, {status}, {age}",
        session.scope.provider.name()
    ))
    .help(format!(
        "{}\n{branch}\n{} · {status}\n{}",
        app.checkout_directory(&session.scope.project),
        session.scope.provider.name(),
        error.unwrap_or("")
    ))
    .key(format!("live-session-{index}"))
    .on_press(move |s: &mut Workspace| {
        super::select(s, index);
    });
    crate::context::session(
        ui::selected_row(item, selected, k).mb(4.0),
        index,
        crate::commands::rename::Place::Row,
    )
}

fn pull_request_button(
    pr: &GitHubPullRequest,
    lifecycle: Option<&str>,
    project: &str,
    k: &Kit,
) -> El {
    let (prefix, kind, ink) = match lifecycle {
        Some("MERGED") => (
            "Merged",
            "pull request",
            crate::theme::merged_pull_request(k),
        ),
        Some("CLOSED") => ("Closed", "pull request", k.c.danger.fg),
        _ if pr.is_draft => ("Open", "draft pull request", k.c.text_muted),
        _ if pr.review_decision.as_deref() == Some("CHANGES_REQUESTED") => {
            ("Open", "pull request", k.c.warning.fg)
        }
        _ => ("Open", "pull request", k.c.success.fg),
    };
    let number = format!("#{}", pr.number);
    let label = format!("{prefix} {kind} {number}: {}", pr.title);
    let project = project.to_owned();
    let url = pr.url.clone();
    k.interactive(
        row()
            .h(16.0)
            .px(3.0)
            .gap(2.0)
            .center_y()
            .radius(4.0)
            .child(icon(&ui::PULL_REQUEST, 11.0).color(ink).a11y_hidden())
            .child(ui::metadata(number, k).color(ink)),
    )
    .role("button")
    .label(&label)
    .help(label)
    .focusable(true)
    .focus_ring(1.0, 0.0, k.c.border_focus)
    .on_press(move |s: &mut Workspace| crate::panels::open_review(s, project.clone(), url.clone()))
}

fn merged_badge(number: u64, k: &Kit) -> El {
    let ink = crate::theme::merged_pull_request(k);
    let label = format!("Merged pull request #{number}");
    row()
        .h(16.0)
        .px(3.0)
        .gap(2.0)
        .center_y()
        .radius(4.0)
        .child(icon(&ui::PULL_REQUEST, 11.0).color(ink).a11y_hidden())
        .child(ui::metadata(format!("#{number}"), k).color(ink))
        .role("status")
        .label(label.clone())
        .help(label)
}
