use super::live;
use crate::{Workspace, quiet_button, ui};
use caelum_core::application::presentation::ActivityKind;
use caelum_protocol::GitHubPullRequest;
use rune::{El, icon, row};
use rune_kit::{ControlSize, Kit, glyphs};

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
    let selected = l.sidebar_focus() == Some(index);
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
    let mut ssh = None;
    let (project, branch) = if session.unbound {
        ("General", String::new())
    } else if let Some(checkout) = personal {
        let group = app.session_group(&session.scope.project);
        let project = crate::checkouts::project_name(app, group);
        let address = checkout
            .ssh_machine_id()
            .and_then(|machine| app.remote.saved.ssh_machines.get(machine))
            .map(|machine| machine.display_address())
            .unwrap_or_else(|| checkout.title().to_owned());
        let root = checkout
            .root
            .as_deref()
            .unwrap_or(&checkout.source.repository);
        // A standalone SSH checkout is already grouped by its host. Paired
        // checkouts share the local project's heading, so show the host there.
        let folder = checkout
            .personal_folder()
            .filter(|folder| !folder.is_empty() && *folder != project);
        let branch = if session.archived() {
            app.session_branch(session)
        } else {
            crate::checkouts::branch_label(app, &session.scope.project)
                .or_else(|| app.session_branch(session))
        };
        let location = if app.native_checkout(group).is_some() {
            folder.or(branch).unwrap_or("SSH")
        } else {
            checkout.title()
        };
        let detail = match branch.or(folder) {
            Some(branch) if branch != location => format!("{location} · {branch}"),
            _ => location.to_owned(),
        };
        ssh = Some(format!("{project} · {detail}\nSSH · {address}\n{root}"));
        (project, detail)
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
                .help(error.unwrap_or_default())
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
    let mut actions = row().center_y().child(
        quiet_button(&ui::MORE, "Session actions")
            .control_size(ControlSize::Small)
            .on_press(move |s: &mut Workspace| crate::context::session_button(s, index))
            .build(k)
            .key(action_key),
    );
    if !super::super::archive_disabled(l, index) {
        let (glyph, label) = if session.archived() {
            (&ui::TRASH, "Delete session permanently")
        } else {
            (&glyphs::CLOSE, "Archive session")
        };
        actions = actions.child(
            quiet_button(glyph, label)
                .control_size(ControlSize::Small)
                .help(label)
                .on_press(move |s: &mut Workspace| {
                    let l = super::live_mut(s);
                    if l.app.sessions[index].archived() {
                        l.request_delete_session(index);
                    } else {
                        l.archive(index, true);
                    }
                })
                .build(k)
                .help_side(rune::Side::Right)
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
            } else if personal.is_some() {
                "Waiting"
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
    let provider = session.scope.provider.name();
    let mut description = match &ssh {
        Some(location) => format!("{location}, {provider}"),
        None if branch.is_empty() => format!("{project}, {provider}"),
        None => format!("{project}, {branch}, {provider}"),
    };
    for detail in [status, age.as_str(), error.unwrap_or_default()] {
        if !detail.is_empty() {
            description.push_str(", ");
            description.push_str(detail);
        }
    }
    // Status and PR labels can crowd the remote host out of the second line.
    // Keep the owner in the project slot, with full context on the server glyph.
    let (project, detail) = match personal {
        Some(checkout) if badge.is_some() || pull_request.is_some() => {
            let host = checkout.title();
            ((!projects || host != project).then_some(host), "")
        }
        _ if session.unbound && super::Feed::for_view(l) == super::Feed::General => (None, ""),
        _ => ((!projects).then_some(project), branch.as_str()),
    };
    let item = super::row::Card {
        glyph,
        project,
        pull_request,
        status: badge,
        detail,
        ssh: ssh.as_deref(),
        title: &session.title,
        age: &age,
        mark,
        actions: Some((actions, action_visible)),
    }
    .build(k, selected, position, count)
    .description(description)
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
