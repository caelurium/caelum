use super::{live, row::Child};
use crate::{Workspace, quiet_button, ui};
use caelum_core::application::{FeedSession, Workspace as Application, presentation::ActivityKind};
use caelum_protocol::{GitHubPullRequest, SessionOrigin};
use rune::{El, icon, row};
use rune_kit::{ControlSize, Kit, glyphs};

// Consecutive checks share a parent. Stop at an unrelated session or
// heading so we never draw a connector to a different project or time group.
fn below_parent(app: &Application, before: &[super::Item], parent: usize) -> bool {
    for item in before.iter().rev() {
        let Some(FeedSession::Local(i)) = item.thread() else {
            break;
        };
        if *i == parent {
            return true;
        }
        if app.origin_parent_session(*i) != Some(parent) {
            break;
        }
    }
    false
}

pub(super) fn view(
    s: &Workspace,
    k: &Kit,
    index: usize,
    position: usize,
    items: &[super::Item],
    projects: bool,
    switcher: Option<&str>,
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
    let path = &session.scope.project;
    let personal = app
        .native_checkout(path)
        .and_then(|checkout| Some((checkout, checkout.ssh_machine_id()?)));
    let pending = app.needs_input(session);
    let activity = crate::activity::session_activity(s, index);
    let waiting = !session.archiving()
        && !session.deleting()
        && activity
            .as_ref()
            .is_some_and(|a| matches!(a.kind, ActivityKind::Background | ActivityKind::Input));
    let busy = session.working() && !pending && !waiting;
    let running = busy
        && !session.stopping()
        && !session.archiving()
        && !session.deleting()
        && !session.conversation.retrying();
    let status = if pending {
        if app.has_question(session) {
            "Needs input"
        } else {
            "Approval needed"
        }
    } else if session.archiving() {
        "Archiving…"
    } else if session.deleting() {
        "Deleting…"
    } else if session.stopping() {
        "Stopping…"
    } else if waiting || busy {
        activity.as_ref().map_or("Working…", |a| a.label.as_str())
    } else if error.is_some() {
        "Error"
    } else if session.loading() {
        "Loading…"
    } else if session.unread {
        "Unread"
    } else {
        ""
    };
    let ink = if pending || waiting {
        k.c.warning.fg
    } else if error.is_some() {
        k.c.danger.fg
    } else {
        k.c.text_muted
    };
    let mark = if busy {
        Some(super::row::spinner(k))
    } else if status == "Unread" {
        Some(ui::status_dot(k.c.text_accent))
    } else if !status.is_empty() {
        Some(ui::status_dot(ink))
    } else if session.unbound {
        Some(
            icon(ui::provider_glyph(session.scope.provider), 14.)
                .color(if selected {
                    k.c.icon_base
                } else {
                    k.c.icon_muted
                })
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
    let review = app.session_pull_request_with_branch(session);
    let pull_request = review
        .map(|(pr, branch)| {
            let lifecycle = app
                .services
                .reviews
                .get(&(session.scope.project.clone(), pr.url.clone()))
                .and_then(|review| review.details())
                .map(|details| details.state.as_str());
            pull_request_button(pr, branch, lifecycle, &session.scope.project, k)
                .key(format!("session-pull-request-{index}"))
        })
        .or_else(|| {
            app.session_merged_pull_request_number(session)
                .map(|number| merged_badge(number, k).key(format!("session-merged-{index}")))
        });
    let background = !selected && !session.archived();
    let queued = session.queue.len() + session.inbox.items.len();
    let queue = (background && queued > 0).then(|| format!("{queued} queued"));
    let reminder = queue.as_deref().or_else(|| {
        (background && (!session.draft.trim().is_empty() || !session.attachments.is_empty()))
            .then_some("Draft")
    });
    let child_source = session.child_source();
    let narrow = s.sidebar.width() < 248.;
    // Pins, archives and search results can mix projects without headings.
    let mixed = session.pinned || session.archived() || !super::search_query(&l.panels).is_empty();
    let focus = session.focus_progress().filter(|text| {
        !session.archived()
            && error.is_none()
            && (running || status.is_empty() || status == "Unread")
            && !ui::tabs::title_line(text)
                .eq_ignore_ascii_case(ui::tabs::title_line(&session.title))
    });
    let compact = activity.as_ref().and_then(|a| a.compact);
    let badge = if !status.is_empty() && status != "Unread" {
        Some((
            if (running || waiting) && !pending {
                compact.unwrap_or(status)
            } else {
                status
            },
            status,
            ink,
            if pending {
                Some(format!("session-input-{index}"))
            } else {
                waiting.then(|| format!("session-waiting-{index}"))
            },
        ))
    } else if session.archived() && l.commands.sessions.is_some() {
        Some(("Archived", "Archived", k.c.text_muted, None))
    } else {
        None
    };
    let age = super::age(session.last_activity, l.feed.displayed_at()).0;
    let provider = super::row::provider_help(
        session.scope.provider.name(),
        session.options.model.as_deref(),
    );
    let (machine, project, branch, location) = if session.unbound {
        (None, None, None, "Chats".to_owned())
    } else if let Some((checkout, id)) = personal {
        let machine = app.remote.saved.ssh_machines.get(id);
        // A blank name in Settings defaults to the SSH destination.
        let name = machine.map_or(checkout.title(), |m| {
            if m.name == m.destination
                && let Some((_, host)) = m.destination.split_once('@')
            {
                host
            } else {
                &m.name
            }
        });
        let group = app.session_group(path);
        let standalone = group == id;
        let project = if standalone || group == checkout.source.project {
            checkout.personal_folder()
        } else {
            Some(crate::checkouts::project_name(app, group))
        }
        .filter(|p| !p.is_empty() && *p != name);
        let branch = if session.archived() {
            app.session_branch(session)
        } else {
            crate::checkouts::branch_label(app, path).or_else(|| app.session_branch(session))
        };
        let mut location = name.to_owned();
        for label in project.into_iter().chain(branch) {
            location.push_str(" · ");
            location.push_str(label);
        }
        if let Some(machine) = machine {
            location.push_str("\nSSH · ");
            location.push_str(&machine.display_address());
        }
        location.push('\n');
        location.push_str(
            checkout
                .root
                .as_deref()
                .unwrap_or(&checkout.source.repository),
        );
        // Under the machine heading, distinguish the worktrees instead of
        // repeating the same host on every row.
        if standalone && projects {
            (Some(project.unwrap_or(name)), None, branch, location)
        } else {
            (
                Some(name),
                project.filter(|_| mixed || standalone),
                branch,
                location,
            )
        }
    } else {
        let root = app.group_path(path);
        let project = crate::checkouts::project_name(app, root);
        let branch = app.session_branch(session);
        let show_project =
            !projects && (mixed || (child_source.is_none() && switcher != Some(root)));
        (
            None,
            show_project.then_some(project),
            branch,
            branch.map_or_else(|| project.to_owned(), |b| format!("{project}, {b}")),
        )
    };
    let child = child_source.map(|source| {
        let (parent, detail) = match &session.origin {
            Some(SessionOrigin::PullRequestCheck { check_name, .. }) => (
                app.origin_parent_session(index),
                format!("{source} · {check_name}"),
            ),
            _ => (app.subagent_parent(index), source.clone()),
        };
        let title = parent.map(|p| ui::tabs::title_line(app.sessions[p].display_title()));
        let compact = machine.is_some()
            || project.is_some()
            || pull_request.is_some()
            || pending
            || waiting
            || (badge.is_some() && narrow);
        Child {
            key: format!("session-child-{index}"),
            adjacent: !mixed && parent.is_some_and(|p| below_parent(app, &items[..position], p)),
            label: (!compact).then(|| match title {
                Some(title) => format!("Child of {title}"),
                None => format!("Child · {source}"),
            }),
            help: match title {
                Some(title) => format!("Child session of {title}\n{detail}\n{location}"),
                None => format!("Child session · {detail}\n{location}"),
            },
        }
    });
    let mut description = match &child {
        Some(child) => format!("{}, {provider}", child.help),
        None => format!("{location}, {provider}"),
    };
    let mut indicator_help = provider;
    let history = session
        .remote_id
        .as_deref()
        .filter(|_| l.commands.sessions.is_some())
        .map(|id| {
            indicator_help.push_str(&format!(
                "\n{}\n{id}",
                app.checkout_directory(&session.scope.project)
            ));
            description.push_str(&format!(", {id}"));
            let state = if session.archived()
                || session.disconnected
                || session.external() == Some(caelum_core::application::ExternalSession::Detached)
                || session.scope.provider != caelum_core::application::Provider::OpenCode
            {
                "History"
            } else if session.working() {
                "Running"
            } else {
                "Idle"
            };
            format!(
                "{state} · …{}",
                &id[id.char_indices().rev().nth(7).map_or(0, |(i, _)| i)..]
            )
        });
    if machine.is_none() && !session.unbound {
        indicator_help.push('\n');
        indicator_help.push_str(&location);
    }
    for binding in session.projects.iter().flatten() {
        indicator_help.push('\n');
        indicator_help.push_str(&l.app.checkout_directory(&binding.worktree));
        if let Some(branch) = crate::checkouts::branch_label(&l.app, &binding.worktree) {
            indicator_help.push_str(" · ");
            indicator_help.push_str(branch);
        }
    }
    let next = session.focus_next().map(|text| format!("Next: {text}"));
    for detail in [
        status,
        focus.unwrap_or_default(),
        next.as_deref().unwrap_or_default(),
        reminder.unwrap_or_default(),
        error.unwrap_or_default(),
    ] {
        if !detail.is_empty() {
            indicator_help.push('\n');
            indicator_help.push_str(detail);
            description.push_str(", ");
            description.push_str(detail);
        }
    }
    if !age.is_empty() {
        description.push_str(", ");
        description.push_str(&age);
    }
    let item = super::row::Card {
        unread: session.unread,
        indicator_help: &indicator_help,
        child,
        project,
        pull_request,
        summary: focus.map(|text| super::row::Summary {
            index,
            line: ui::caption(ui::tabs::title_line(text), k)
                .key(format!("session-focus-{index}"))
                .role("status")
                .label(text)
                .truncate(),
        }),
        status: badge,
        reminder,
        // A discovered PR can belong to an earlier branch of this checkout.
        branch: review.map(|(_, head)| head).or(branch),
        history: history.as_deref(),
        machine: machine.map(|name| (name, location.as_str())),
        title: &session.title,
        age: &age,
        mark,
        actions: Some((actions, action_visible)),
    }
    .build(k, selected, position, items.len())
    .description(description)
    .key(format!("live-session-{index}"))
    .on_press(move |s: &mut Workspace| {
        super::live_mut(s).feed.navigation.preview = None;
        super::select(s, index);
    });
    crate::context::session(item, index, crate::commands::rename::Place::Row)
}

pub(in crate::live) fn preview(s: &Workspace, k: &Kit) -> Option<El> {
    let l = live(s);
    if l.base_obscured()
        || crate::context::is_open(s)
        || l.feed.project_drag.is_some()
        || !s.sidebar_visible()
    {
        return None;
    }
    let index = l.feed.navigation.preview?;
    let session = l.app.sessions.get(index)?;
    let title = ui::tabs::title_line(&session.title);
    let progress = session.focus_progress()?;
    let next = session.focus_next().map(|text| format!("Next: {text}"));
    let location = crate::checkouts::session_context(l, session);
    let provider = super::row::provider_help(
        session.scope.provider.name(),
        session.options.model.as_deref(),
    );
    let body = rune::col()
        .key("sidebar-session-preview")
        .role("tooltip")
        .label(title)
        .w(292.)
        .px(12.)
        .py(10.)
        .gap(6.)
        .child(
            rune::text(title)
                .font(k.ty.body_medium)
                .color(k.c.text_base)
                .wrap_anywhere()
                .max_lines(3),
        )
        .child(
            rune::text(progress)
                .font(k.ty.small)
                .color(k.c.text_base)
                .wrap_anywhere()
                .max_lines(6),
        )
        .children(next.map(|line| ui::caption(line, k).wrap_anywhere().max_lines(3)))
        .child(ui::divider(k))
        .child(
            rune::col()
                .w_full()
                .gap(2.)
                .child(ui::caption(location, k).wrap_anywhere().max_lines(4))
                .children(session.projects.iter().flatten().map(|p| {
                    let mut name = crate::checkouts::checkout_label(&l.app, &p.worktree);
                    if let Some(branch) = crate::checkouts::branch_label(&l.app, &p.worktree) {
                        name.push_str(" · ");
                        name.push_str(branch);
                    }
                    ui::caption(name, k).truncate()
                }))
                .child(ui::caption(provider, k).wrap_anywhere().max_lines(2)),
        );
    Some(rune_kit::popover::anchored(
        k,
        k.elevate(
            body.radius(k.radius.lg)
                .fill(k.c.surface_float)
                .border(1., k.c.border_base),
            &k.elevation.md,
        ),
        &format!("live-session-{index}"),
        rune_kit::Placement::Right,
        ui::POPUP_OFFSET,
    ))
}

fn pr_number(number: u64, ink: rune::Color, k: &Kit) -> El {
    row()
        .h(16.)
        .px(3.)
        .gap(2.)
        .center_y()
        .radius(4.)
        .child(icon(&ui::PULL_REQUEST, 14.).color(ink).a11y_hidden())
        .child(
            rune::text(format!("#{number}"))
                .font(k.ty.small_medium)
                .color(ink),
        )
}

fn pull_request_button(
    pr: &GitHubPullRequest,
    branch: &str,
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
    let label = format!("{prefix} {kind} #{}: {}", pr.number, pr.title);
    let project = project.to_owned();
    let url = pr.url.clone();
    k.interactive(pr_number(pr.number, ink, k))
        .role("button")
        .label(&label)
        .help(format!("{label}\n{branch}"))
        .focusable(true)
        .focus_ring(1.0, 0.0, k.c.border_focus)
        .on_press(move |s: &mut Workspace| {
            crate::panels::open_review(s, project.clone(), url.clone())
        })
}

fn merged_badge(number: u64, k: &Kit) -> El {
    let ink = crate::theme::merged_pull_request(k);
    let label = format!("Merged pull request #{number}");
    pr_number(number, ink, k)
        .role("status")
        .label(label.clone())
        .help(label)
}
