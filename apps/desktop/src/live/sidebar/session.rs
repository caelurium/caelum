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
        "Needs input"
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
    let ink = if pending
        || activity
            .as_ref()
            .is_some_and(|a| a.kind == ActivityKind::Input)
    {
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
    let mark = if busy {
        Some(ui::busy_icon(&ui::MATRIX, 12.0, k))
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
    // The spinner already signals a running turn. In a background row its
    // queue can use the same slot, with the full activity on the indicator.
    let background = !selected && !session.archived();
    let queued = session.queue.len() + session.inbox.items.len();
    let queue = (background && queued > 0).then(|| format!("{queued} queued"));
    let reminder = queue.as_deref().or_else(|| {
        (background && (!session.draft.trim().is_empty() || !session.attachments.is_empty()))
            .then_some("Draft")
    });
    let child_source = session.child_source();
    let narrow = s.sidebar.width() < super::row::BRANCH_WIDTH;
    // Pins, archives and search results can mix projects without headings.
    let mixed = session.pinned || session.archived() || !super::search_query(&l.panels).is_empty();
    let crowded_pr = narrow
        && pull_request.is_some()
        && (!projects || personal.is_some() || child_source.is_some());
    let focus = session.focus_progress().filter(|text| {
        !session.archived()
            && error.is_none()
            && (running || status.is_empty() || status == "Unread")
            && !ui::tabs::title_line(text)
                .eq_ignore_ascii_case(ui::tabs::title_line(&session.title))
    });
    let visible_reminder = reminder.filter(|_| {
        !(crowded_pr || (personal.is_some() && mixed))
            && (status.is_empty() || (running && queue.is_some()))
    });
    let summary = focus.filter(|_| visible_reminder.is_none());
    let compact = activity.as_ref().and_then(|a| a.compact);
    let badge = if pending || waiting {
        Some((
            match compact {
                Some(_) if personal.is_some() => "Waiting",
                Some(short) => short,
                None => status,
            },
            status,
            ink,
            Some(if pending {
                format!("session-input-{index}")
            } else {
                format!("session-waiting-{index}")
            }),
        ))
    } else if let Some(label) = visible_reminder {
        Some((label, label, k.c.text_muted, None))
    } else if running {
        // The spinner already says "Working". Keep specific actions alongside the plan.
        let specific = activity
            .as_ref()
            .is_some_and(|a| a.kind != ActivityKind::Working || a.compact.is_some());
        let short = compact.unwrap_or(status);
        (!crowded_pr && (summary.is_none() || specific)).then_some((short, status, ink, None))
    } else if !status.is_empty() && status != "Unread" {
        Some((status, status, ink, None))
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
    let (owner, detail, location) = if session.unbound {
        (None, "", "Chats".to_owned())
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
        let project = if app.native_checkout(group).is_some() {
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
        let detail = if badge.is_some() {
            ""
        } else if mixed {
            project.unwrap_or_default()
        } else {
            branch.filter(|_| !narrow).unwrap_or_default()
        };
        (Some(name), detail, location)
    } else {
        let root = app.group_path(path);
        let project = crate::checkouts::project_name(app, root);
        let branch = app.session_branch(session).unwrap_or_default();
        let detail = if (narrow && !projects && badge.is_some())
            || (pull_request.is_some() && (narrow || review.is_none_or(|(_, head)| head != branch)))
        {
            ""
        } else {
            branch
        };
        // In a time group the switcher already names the project. Give the
        // branch that space, keeping the project when the branch has to yield.
        let show_project = if projects || (child_source.is_some() && !mixed) {
            false
        } else {
            mixed || (narrow && detail.is_empty()) || switcher != Some(root)
        };
        (
            show_project.then_some(project),
            detail,
            if branch.is_empty() {
                project.to_owned()
            } else {
                format!("{project}, {branch}")
            },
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
        let compact = owner.is_some()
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
    if (detail.is_empty() || focus.is_some()) && personal.is_none() && !session.unbound {
        indicator_help.push('\n');
        indicator_help.push_str(&location);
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
        grouped: projects,
        unread: session.unread,
        indicator_help: &indicator_help,
        child,
        owner,
        pull_request,
        summary: summary.map(|text| {
            ui::caption(ui::tabs::title_line(text), k)
                .key(format!("session-focus-{index}"))
                .role("status")
                .label(text)
                .truncate()
                .help_when_truncated(text)
                .help_side(rune::Side::Right)
        }),
        status: badge,
        detail,
        machine: personal.map(|_| location.as_str()),
        title: &session.title,
        age: &age,
        mark,
        actions: Some((actions, action_visible)),
    }
    .build(k, selected, position, items.len())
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

fn pr_number(number: u64, ink: rune::Color, k: &Kit) -> El {
    row()
        .h(16.)
        .px(3.)
        .gap(2.)
        .center_y()
        .radius(4.)
        .child(icon(&ui::PULL_REQUEST, 12.).color(ink).a11y_hidden())
        .child(ui::metadata(format!("#{number}"), k).color(ink))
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
