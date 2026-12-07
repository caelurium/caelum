use std::rc::Rc;

use caelum_core::{
    application::{
        FeedSession, OverviewActivity, SessionBucket,
        presentation::{TurnPreview, excerpt},
    },
    remote::{Job, Turn},
};
use caelum_protocol::{ApprovalDecision, ApprovalPrompt, GitHubPullRequest};
use rune::{Color, El, Icon, col, el, icon, row, text};
use rune_kit::{Kit, glyphs};

use super::{PULL_REQUEST, SETTLED, WAITING, choose, row_key, running_spinner};
use crate::{
    Workspace, checkouts,
    live::{Live, live, live_mut},
    ui,
};

const HEADER_HEIGHT: f32 = 34.0;
const CONTROL_HEIGHT: f32 = 22.0;
const ROW_PADDING_Y: f32 = 6.0;
const ROW_SPACING: f32 = 2.0;
const EXCERPT_GAP: f32 = 3.0;

#[derive(Clone, PartialEq, Eq, Hash)]
enum ListRow {
    Header {
        bucket: SessionBucket,
        count: usize,
    },
    Session {
        id: FeedSession,
        bucket: SessionBucket,
    },
}

fn waiting_priority(l: &Live, id: &FeedSession) -> u8 {
    let FeedSession::Local(index) = id else {
        return 2;
    };
    l.app
        .sessions
        .get(*index)
        .and_then(|session| l.app.overview_activity(session))
        .map_or(2, |activity| match activity {
            OverviewActivity::Question => 0,
            OverviewActivity::Approval(_) => 1,
            _ => 2,
        })
}

fn sort_waiting(l: &Live, waiting: &mut [FeedSession]) {
    waiting.sort_by_key(|id| waiting_priority(l, id));
}

pub(super) fn ordered_sessions(l: &Live) -> Vec<FeedSession> {
    let filter = l.overview.bucket_filter;
    let all = l
        .app
        .dashboard_sessions(&l.overview.search.text, l.overview.archived);
    let mut waiting = Vec::new();
    let mut running = Vec::new();
    let mut settled = Vec::new();
    for id in all {
        let bucket = l.app.session_bucket(&id);
        if filter.is_some_and(|only| only != bucket) {
            continue;
        }
        match bucket {
            SessionBucket::Waiting => waiting.push(id),
            SessionBucket::Running => running.push(id),
            SessionBucket::Settled => settled.push(id),
        }
    }
    sort_waiting(l, &mut waiting);
    let mut ordered = Vec::with_capacity(waiting.len() + running.len() + settled.len());
    if !l.overview.is_collapsed(SessionBucket::Waiting) {
        ordered.extend(waiting);
    }
    if !l.overview.is_collapsed(SessionBucket::Running) {
        ordered.extend(running);
    }
    if !l.overview.is_collapsed(SessionBucket::Settled) {
        ordered.extend(settled);
    }
    ordered
}

pub(super) fn view(s: &Workspace, compact: bool, k: &Kit) -> El {
    let l = live(s);
    let filter = l.overview.bucket_filter;
    let all: Vec<_> = l
        .app
        .dashboard_sessions(&l.overview.search.text, l.overview.archived)
        .into_iter()
        .filter(|id| filter.is_none_or(|only| l.app.session_bucket(id) == only))
        .collect();
    if all.is_empty() {
        let (title, detail) = if let Some(bucket) = filter {
            match bucket {
                SessionBucket::Running => (
                    "No running sessions",
                    "Click the Running filter again to show all sessions.",
                ),
                SessionBucket::Settled => (
                    "No settled sessions",
                    "Click the Settled filter again to show all sessions.",
                ),
                SessionBucket::Waiting => (
                    "No waiting sessions",
                    "Click the Waiting filter again to show all sessions.",
                ),
            }
        } else if !l.overview.search.text.trim().is_empty() {
            (
                "No matching sessions",
                "Try a different title, project, provider, or branch.",
            )
        } else if l.overview.archived {
            (
                "No archived sessions",
                "Archived conversations across open projects appear here.",
            )
        } else if l.app.projects.is_empty() {
            (
                "No open projects",
                "Open a project to see sessions, pull requests, and worktrees here.",
            )
        } else {
            (
                "No sessions yet",
                "Start a conversation from Home or press ⌘N.",
            )
        };
        return ui::empty(title, detail, k);
    }
    let (mut waiting, mut running, mut settled) = (Vec::new(), Vec::new(), Vec::new());
    for id in all {
        match l.app.session_bucket(&id) {
            SessionBucket::Waiting => waiting.push(id),
            SessionBucket::Running => running.push(id),
            SessionBucket::Settled => settled.push(id),
        }
    }
    sort_waiting(l, &mut waiting);
    let mut flat = Vec::new();
    let mut estimated_height = 0.0;
    for (bucket, group) in [
        (SessionBucket::Waiting, waiting),
        (SessionBucket::Running, running),
        (SessionBucket::Settled, settled),
    ] {
        if group.is_empty() {
            continue;
        }
        flat.push(ListRow::Header {
            bucket,
            count: group.len(),
        });
        estimated_height += HEADER_HEIGHT + 12.0;
        if !l.overview.is_collapsed(bucket) {
            // Rune accepts one estimate for unvisited rows and measures mounted rows by key.
            let mut height = CONTROL_HEIGHT + 2.0 * ROW_PADDING_Y + ROW_SPACING;
            if bucket != SessionBucket::Settled {
                height += EXCERPT_GAP + k.ty.small.line_height;
            }
            estimated_height += group.len() as f32 * height;
            for id in group {
                flat.push(ListRow::Session { id, bucket });
            }
        }
    }
    let selected = l
        .overview
        .cursor
        .as_ref()
        .filter(|id| {
            flat.iter()
                .any(|r| matches!(r, ListRow::Session { id: row, .. } if row == *id))
        })
        .cloned();
    let flat = Rc::new(flat);
    let keys = flat.clone();
    let rows = flat.clone();
    let kit = k.clone();
    col()
        .w_full()
        .key("overview-rows")
        .role("list")
        .label("Sessions")
        .growth(rune::GrowthSpec::default())
        .virtual_rows(
            flat.len(),
            estimated_height / flat.len() as f32,
            move |_: &Workspace, i| match &keys[i] {
                ListRow::Header { bucket, .. } => format!("overview-group-{bucket:?}").into(),
                ListRow::Session { id, .. } => row_key(id).into(),
            },
            move |s: &Workspace, i| match &rows[i] {
                ListRow::Header { bucket, count } => group_header(s, *bucket, *count, &kit),
                ListRow::Session { id, bucket } => {
                    session_row(s, id, *bucket, selected.as_ref() == Some(id), compact, &kit)
                }
            },
        )
        .virtual_rows_version(flat.as_ref())
}

fn group_meta(bucket: SessionBucket, k: &Kit) -> (&'static str, Color) {
    match bucket {
        SessionBucket::Waiting => ("Waiting for you", k.c.warning.fg),
        SessionBucket::Running => ("Running", k.c.text_accent),
        SessionBucket::Settled => ("Settled", k.c.success.fg),
    }
}

fn bucket_icon(bucket: SessionBucket, size: f32, tone: Color) -> El {
    match bucket {
        SessionBucket::Waiting => icon(&WAITING, size).color(tone).a11y_hidden(),
        SessionBucket::Running => running_spinner(size, tone, true),
        SessionBucket::Settled => icon(&SETTLED, size).color(tone).a11y_hidden(),
    }
}

fn group_header(s: &Workspace, bucket: SessionBucket, count: usize, k: &Kit) -> El {
    let collapsed = live(s).overview.is_collapsed(bucket);
    let (title, tone) = group_meta(bucket, k);
    let chevron = if collapsed {
        &glyphs::CARET_RIGHT
    } else {
        &glyphs::CHEVRON_DOWN
    };
    col()
        .w_full()
        .pt(8.0)
        .pb(4.0)
        .gap(4.0)
        .child(
            k.interactive(
                row()
                    .w_full()
                    .h(HEADER_HEIGHT)
                    .px(8.0)
                    .gap(8.0)
                    .center_y()
                    .radius(6.0)
                    .child(icon(chevron, 11.0).color(k.c.icon_muted).a11y_hidden())
                    .child(bucket_icon(bucket, 13.0, tone))
                    .child(text(title).font(k.ty.ui_medium).color(k.c.text_base))
                    .child(
                        text(count.to_string())
                            .font(k.ty.small)
                            .color(k.c.text_muted),
                    ),
            )
            .role("button")
            .label(format!("{title} {count}"))
            .expanded(!collapsed)
            .focusable(true)
            .focus_ring(1.5, 0.0, k.c.border_focus)
            .on_press(move |s: &mut Workspace| live_mut(s).overview.toggle_bucket(bucket)),
        )
        .child(ui::divider(k))
}

fn local_excerpt(s: &Workspace, index: usize, k: &Kit) -> Option<(String, Color)> {
    let l = live(s);
    let session = &l.app.sessions[index];
    if let Some(activity) = l.app.overview_activity(session) {
        return match activity {
            OverviewActivity::Question => {
                let text = crate::questions::preview(l, index)
                    .unwrap_or_else(|| "Question waiting for your answer".into());
                Some((format!("Needs input · {text}"), k.c.warning.fg))
            }
            OverviewActivity::Approval(summary) => {
                let detail = l
                    .app
                    .pending_approval_for(index)
                    .map(approval_detail)
                    .unwrap_or_else(|| summary.to_owned());
                Some((
                    format!("Approval needed · {}", excerpt(&detail)),
                    k.c.warning.fg,
                ))
            }
            OverviewActivity::Agent => {
                l.overview.watch_turn(index);
                let preview = l.app.turn_preview(session);
                Some((format_turn_preview(l, &preview), k.c.text_accent))
            }
            OverviewActivity::Command => {
                Some(("Running a provider command".into(), k.c.text_accent))
            }
            OverviewActivity::SideQuestion => {
                let text = session
                    .side_exchange()
                    .map(|(q, _)| format!("Side question · {}", excerpt(q)))
                    .unwrap_or_else(|| "Answering a side question".into());
                Some((text, k.c.text_accent))
            }
            OverviewActivity::Queued(prompt) => Some((
                format!(
                    "Queued · {}",
                    excerpt(crate::panels::queued_preview(prompt))
                ),
                k.c.text_muted,
            )),
        };
    }
    if let Some(pr) = l.app.requested_changes(session) {
        return Some((
            format!("PR #{} · Changes requested", pr.number),
            k.c.warning.fg,
        ));
    }
    if session.queue_paused() && !session.queue.is_empty() {
        return Some((
            format!("{} queued (paused)", session.queue.len()),
            k.c.warning.fg,
        ));
    }
    if let Some(err) = session.error.as_deref().or_else(|| {
        session
            .conversation
            .failure
            .notice()
            .map(|n| n.message.as_str())
    }) {
        return Some((excerpt(err), k.c.danger.fg));
    }
    None
}

fn format_turn_preview(l: &Live, preview: &TurnPreview) -> String {
    let age = preview
        .started_at
        .and_then(|at| l.overview.frame.borrow_mut().age(at, l.feed.displayed_at()));
    let head = age.map_or_else(
        || preview.label.to_owned(),
        |age| format!("{} · {age}", preview.label),
    );
    match preview.text.as_deref().filter(|t| !t.is_empty()) {
        Some(snippet) => format!("{head} · {snippet}"),
        None => head,
    }
}

fn approval_detail(prompt: &ApprovalPrompt) -> String {
    let description = prompt.description.trim();
    if let Some(command) = description.lines().find_map(|line| {
        let line = line.trim();
        line.strip_prefix("Command:")
            .or_else(|| line.strip_prefix("command:"))
            .map(str::trim)
            .filter(|command| !command.is_empty())
    }) {
        return command.to_owned();
    }
    let summary = prompt.summary.to_ascii_lowercase();
    let generic = [
        "requests approval",
        "needs your permission",
        "permission required",
    ]
    .iter()
    .any(|phrase| summary.contains(phrase));
    if generic
        && let Some(detail) = description.lines().map(str::trim).find(|line| {
            !line.is_empty()
                && !line.starts_with("Working directory:")
                && !line.starts_with("Requested ")
                && !line.starts_with(['{', '"', '['])
        })
    {
        return detail.to_owned();
    }
    prompt.summary.clone()
}

fn approval_blocker(l: &Live, index: usize, prompt: &ApprovalPrompt) -> Option<&'static str> {
    if l.app.pending_approval_for(index) != Some(prompt) {
        return Some("This request is no longer pending.");
    }
    let session = l.app.sessions.get(index)?;
    if !session.can_answer_request() {
        return Some("Reconnect the session before answering this request.");
    }
    if l.app.scoped_approval_pending(prompt) {
        return Some("Waiting for the current decision.");
    }
    if !crate::remote::native::project_ready(l, &prompt.project_path) {
        return Some("The remote checkout is not ready to answer this request.");
    }
    None
}

fn format_age(at: Option<u64>, now: u64) -> String {
    let Some(at) = at else {
        return String::new();
    };
    let elapsed = now.saturating_sub(at);
    if elapsed < 60_000 {
        "now".into()
    } else if elapsed < 3_600_000 {
        format!("{}m", elapsed / 60_000)
    } else if elapsed < 86_400_000 {
        format!("{}h", elapsed / 3_600_000)
    } else {
        format!("{}d", elapsed / 86_400_000)
    }
}

fn inline_control(label: &str, glyph: Option<&'static Icon>, tone: Color, k: &Kit) -> El {
    k.interactive(
        row()
            .center_y()
            .gap(4.0)
            .h(CONTROL_HEIGHT)
            .px(7.0)
            .radius(6.0)
            .fill(k.alpha(tone, 0.14))
            .children(glyph.map(|g| icon(g, 11.0).color(tone).a11y_hidden()))
            .child(text(label).font(k.ty.small_medium).color(tone)),
    )
    .role("button")
    .label(label)
    .focusable(true)
    .focus_ring(1.5, 0.0, k.c.border_focus)
}

fn pr_pill(project: String, pr: &GitHubPullRequest, k: &Kit) -> El {
    let tone = if pr.is_draft {
        k.c.text_muted
    } else if pr.review_decision.as_deref() == Some("CHANGES_REQUESTED") {
        k.c.warning.fg
    } else if pr.review_decision.as_deref() == Some("APPROVED") {
        k.c.success.fg
    } else {
        k.c.text_accent
    };
    let url = pr.url.clone();
    inline_control(&format!("#{}", pr.number), Some(&PULL_REQUEST), tone, k)
        .label(format!("Open pull request #{}: {}", pr.number, pr.title))
        .help(format!("#{} · {}", pr.number, pr.title))
        .on_press(move |s: &mut Workspace| {
            crate::panels::open_review(s, project.clone(), url.clone());
        })
}

fn action_pill(
    label: &str,
    help: impl Into<String>,
    tone: Color,
    key: String,
    disabled: bool,
    on_press: impl Fn(&mut Workspace) + 'static,
    k: &Kit,
) -> El {
    inline_control(label, None, tone, k)
        .key(key)
        .help(help.into())
        .disabled(disabled)
        .focusable(!disabled)
        .opacity(if disabled { 0.5 } else { 1.0 })
        .on_press(on_press)
}

fn approval_actions(l: &Live, index: usize, prompt: ApprovalPrompt, k: &Kit) -> El {
    let detail = excerpt(&approval_detail(&prompt));
    let blocker = approval_blocker(l, index, &prompt);
    let help = blocker.map_or_else(
        || format!("Allow once: {detail}"),
        |reason| format!("Cannot allow once: {reason}"),
    );
    let deny_help = blocker.map_or_else(
        || format!("Deny: {detail}"),
        |reason| format!("Cannot deny: {reason}"),
    );
    let allow = prompt.clone();
    let deny = prompt;
    row()
        .center_y()
        .gap(5.0)
        .child(action_pill(
            "Allow once",
            help,
            k.c.success.fg,
            format!("overview-approve-{index}"),
            blocker.is_some(),
            move |s: &mut Workspace| {
                live_mut(s).app.respond_to_approval(
                    index,
                    allow.clone(),
                    ApprovalDecision::AllowOnce,
                );
            },
            k,
        ))
        .child(action_pill(
            "Deny",
            deny_help,
            k.c.danger.fg,
            format!("overview-deny-{index}"),
            blocker.is_some(),
            move |s: &mut Workspace| {
                live_mut(s)
                    .app
                    .respond_to_approval(index, deny.clone(), ApprovalDecision::Deny);
            },
            k,
        ))
}

fn session_row(
    s: &Workspace,
    id: &FeedSession,
    bucket: SessionBucket,
    highlighted: bool,
    compact: bool,
    k: &Kit,
) -> El {
    let l = live(s);
    let app = &l.app;
    let (_, tone) = group_meta(bucket, k);
    let (
        title,
        meta,
        provider,
        age,
        excerpt_line,
        pr_badge,
        available,
        local_index,
        pinned,
        inline_action,
    ) = match id {
        FeedSession::Local(index) => {
            let session = &app.sessions[*index];
            if let Some(editor) = crate::commands::rename::view(
                s,
                *index,
                crate::commands::rename::Place::Overview,
                k,
            ) {
                return editor.pb(ROW_SPACING);
            }
            let project = checkouts::project_name(app, app.group_path(&session.scope.project));
            let branch = app.session_branch(session);
            let worktree = app.session_worktree(session);
            let meta = match (worktree, branch) {
                (Some(tree), Some(b)) => format!("{project} · {tree} · {b}"),
                (Some(tree), None) => format!("{project} · {tree}"),
                (None, Some(b)) => format!("{project} · {b}"),
                (None, None) => project.to_owned(),
            };
            let pr = app
                .session_pull_request(session)
                .map(|pr| (session.scope.project.clone(), pr));
            let detail = if bucket != SessionBucket::Settled {
                local_excerpt(s, *index, k)
            } else {
                None
            };
            let quick = if let Some(prompt) = app.pending_approval_for(*index) {
                Some(approval_actions(l, *index, prompt.clone(), k))
            } else if app.has_question(session) {
                let target = id.clone();
                Some(
                    inline_control("Answer", None, k.c.warning.fg, k)
                        .key(format!("overview-answer-{index}"))
                        .label("Answer question")
                        .help("Open session to answer the pending question")
                        .on_press_tx(move |s: &mut Workspace, tx| choose(s, &target, tx)),
                )
            } else if session.working() && !session.stopping() {
                let idx = *index;
                Some(action_pill(
                    "Stop",
                    "Interrupt active turn",
                    k.c.text_muted,
                    format!("overview-stop-{idx}"),
                    false,
                    move |s: &mut Workspace| live_mut(s).app.cancel(idx),
                    k,
                ))
            } else {
                None
            };
            (
                session.title.clone(),
                meta,
                ui::provider_name(session.scope.provider),
                format_age(session.last_activity, l.feed.displayed_at()),
                detail,
                pr,
                !session.archiving() && !session.deleting(),
                Some(*index),
                session.pinned,
                quick,
            )
        }
        FeedSession::Vm(link) => {
            let Some((checkout, thread)) = link.resolve(&app.remote.saved) else {
                return el();
            };
            let project = checkouts::project_name(app, app.group_path(&checkout.source.project));
            let meta = match checkout.branch() {
                Some(b) => format!("{project} · VM {} · {b}", checkout.title()),
                None => format!("{project} · VM {}", checkout.title()),
            };
            let detail = if thread.turn() != &Turn::Idle {
                TurnPreview::managed(thread).map(|p| {
                    let tone = if matches!(thread.turn(), Turn::Queued(_)) {
                        k.c.text_muted
                    } else {
                        k.c.text_accent
                    };
                    (format_turn_preview(l, &p), tone)
                })
            } else {
                None
            };
            let stopped = checkout
                .machine()
                .is_some_and(|m| matches!(m.state.as_str(), "archived" | "stopped"));
            let checkout_id = link.checkout.clone();
            let quick = if stopped {
                let busy = matches!(
                    app.remote.jobs.get(&checkout_id),
                    Some(Job::Busy(_) | Job::Wait(_) | Job::Deleting(_))
                );
                let owner = checkout_id.clone();
                Some(action_pill(
                    "Resume",
                    format!("Resume VM {}", checkout.title()),
                    k.c.text_accent,
                    format!("overview-resume-{checkout_id}"),
                    busy,
                    move |s: &mut Workspace| live_mut(s).app.power_remote(&owner, true),
                    k,
                ))
            } else if thread.turn().run().is_some() {
                let stopping = app.remote.interrupts.contains_key(&checkout_id)
                    || matches!(thread.turn(), Turn::Stopping(_));
                let owner = checkout_id.clone();
                Some(action_pill(
                    if stopping { "Stopping…" } else { "Stop" },
                    format!("Interrupt turn on VM {}", checkout.title()),
                    k.c.text_muted,
                    format!("overview-stop-vm-{checkout_id}"),
                    stopping,
                    move |s: &mut Workspace| live_mut(s).app.interrupt_remote(&owner),
                    k,
                ))
            } else {
                None
            };
            (
                thread.title().to_owned(),
                meta,
                thread.provider.name(),
                format_age(thread.last_activity, l.feed.displayed_at()),
                detail,
                None,
                app.can_open_vm_thread(link),
                None,
                false,
                quick,
            )
        }
    };

    let primary = row()
        .w_full()
        .min_h(CONTROL_HEIGHT)
        .center_y()
        .gap(8.0)
        .child(bucket_icon(bucket, 13.0, tone))
        .children(pinned.then(|| icon(&ui::PIN, 11.0).color(k.c.text_accent).a11y_hidden()))
        .child(
            row()
                .grow(1.0)
                .min_w(0.0)
                .center_y()
                .gap(8.0)
                .child(
                    text(&title)
                        .font(k.ty.ui_medium)
                        .color(k.c.text_base)
                        .truncate()
                        .shrink()
                        .min_w(0.0),
                )
                .child(
                    text(&meta)
                        .font(k.ty.small)
                        .color(k.c.text_muted)
                        .truncate()
                        .shrink()
                        .min_w(0.0),
                ),
        )
        .children(inline_action)
        .children(pr_badge.map(|(project, pr)| pr_pill(project, pr, k)))
        .children((!compact).then(|| text(provider).font(k.ty.small).color(k.c.text_muted)))
        .children((!age.is_empty()).then(|| {
            text(&age)
                .font(k.ty.small)
                .color(k.c.text_faint)
                .min_w(26.0)
        }));

    let mut content = col()
        .w_full()
        .px(12.0)
        .py(ROW_PADDING_Y)
        .gap(EXCERPT_GAP)
        .radius(8.0)
        .fill(if highlighted {
            k.c.hover
        } else {
            Color::TRANSPARENT
        })
        .border(
            1.0,
            if highlighted {
                k.c.border_focus
            } else {
                Color::TRANSPARENT
            },
        )
        .child(primary);
    if let Some((snippet, snippet_tone)) = excerpt_line {
        content = content.child(
            text(snippet)
                .font(k.ty.small)
                .color(snippet_tone)
                .pl(21.0)
                .wrap()
                .w_full(),
        );
    }

    let owner = id.clone();
    let item = k
        .interactive(content)
        .key(row_key(id))
        .role("button")
        .label(&title)
        .description(format!("{title}, {meta}, {provider}, {age}"))
        .disabled(!available)
        .focusable(available)
        .focus_ring(1.5, 0.0, k.c.border_focus)
        .on_press_tx(move |s: &mut Workspace, tx| choose(s, &owner, tx));
    let item = col().w_full().pb(ROW_SPACING).child(item);
    match local_index {
        Some(index) => {
            crate::context::session(item, index, crate::commands::rename::Place::Overview)
        }
        None => item,
    }
}
