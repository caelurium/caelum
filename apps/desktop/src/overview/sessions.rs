use std::rc::Rc;

use caelum_core::{
    application::{
        EntryKind, FeedSession, OverviewActivity, Session, SessionBucket,
        presentation::{TurnPreview, excerpt, latest_message},
    },
    remote::{Job, Speaker, Thread, Turn},
};
use caelum_protocol::{ApprovalDecision, ApprovalPrompt, GitHubPullRequest};
use rune::{Color, El, Icon, col, el, icon, row, text};
use rune_kit::Kit;

use super::{PULL_REQUEST, SETTLED, Section, WAITING, choose, row_key, running_spinner};
use crate::{
    Workspace, checkouts,
    live::{Live, live, live_mut},
    ui,
};

const HEADER_HEIGHT: f32 = 36.0;
const CONTROL_HEIGHT: f32 = 22.0;
const ROW_PADDING_Y: f32 = 6.0;
const ROW_SPACING: f32 = 2.0;
const EXCERPT_GAP: f32 = 3.0;

#[derive(Clone, PartialEq, Eq, Hash)]
enum ListRow {
    Header {
        section: Section,
        count: usize,
        collapsed: bool,
    },
    Session {
        id: FeedSession,
        section: Section,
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

pub(super) struct Groups([Vec<FeedSession>; Section::ALL.len()]);

impl Groups {
    pub(super) fn new(l: &Live, query: &str, archived: bool) -> Self {
        let mut rows = Section::ALL.map(|_| Vec::new());
        for id in l.app.dashboard_sessions(query, archived) {
            let section = match (l.app.session_bucket(&id), &id) {
                (SessionBucket::Waiting, _) => Section::Waiting,
                (SessionBucket::Running, _) => Section::Running,
                (SessionBucket::Settled, FeedSession::Local(i))
                    if !archived && l.app.sessions[*i].unread =>
                {
                    Section::Unread
                }
                (SessionBucket::Settled, _) => Section::Settled,
            };
            rows[section as usize].push(id);
        }
        rows[Section::Waiting as usize].sort_by_key(|id| waiting_priority(l, id));
        Self(rows)
    }

    pub(super) fn waiting(&self) -> &[FeedSession] {
        &self.0[Section::Waiting as usize]
    }

    pub(super) fn count(&self, section: Section) -> usize {
        self.0[section as usize].len()
    }

    pub(super) fn total(&self) -> usize {
        self.0.iter().map(Vec::len).sum()
    }

    fn visible(
        self,
        state: &super::State,
    ) -> impl Iterator<Item = (Section, Vec<FeedSession>, bool)> {
        let active = self.count(Section::Waiting) > 0 || self.count(Section::Running) > 0;
        Section::ALL
            .into_iter()
            .zip(self.0)
            .filter_map(move |(section, rows)| {
                if rows.is_empty() || state.filter.is_some_and(|only| only != section) {
                    return None;
                }
                let collapsed = if state.filtering() {
                    state.filtered_collapsed[section as usize]
                } else {
                    state.collapsed[section as usize]
                        .unwrap_or(section == Section::Settled && active && rows.len() >= 3)
                };
                Some((section, rows, collapsed))
            })
    }
}

pub(super) fn ordered_sessions(l: &Live) -> Vec<FeedSession> {
    Groups::new(l, &l.overview.search.text, l.overview.archived)
        .visible(&l.overview)
        .filter(|(_, _, collapsed)| !collapsed)
        .flat_map(|(_, rows, _)| rows)
        .collect()
}

pub(super) fn view(s: &Workspace, groups: Groups, width: f32, k: &Kit) -> El {
    let l = live(s);
    let mut flat = Vec::new();
    let mut estimated_height = 0.0;
    for (section, rows, collapsed) in groups.visible(&l.overview) {
        flat.push(ListRow::Header {
            section,
            count: rows.len(),
            collapsed,
        });
        estimated_height += HEADER_HEIGHT;
        if !collapsed {
            // Rune accepts one estimate for unvisited rows and measures mounted rows by key.
            let mut height = CONTROL_HEIGHT + 2.0 * ROW_PADDING_Y + ROW_SPACING;
            if width < 560. {
                height += EXCERPT_GAP + k.ty.small.line_height;
            }
            if section != Section::Settled {
                height += EXCERPT_GAP + k.ty.small.line_height;
            }
            estimated_height += rows.len() as f32 * height;
            for id in rows {
                flat.push(ListRow::Session { id, section });
            }
        }
    }
    if flat.is_empty() {
        let (title, detail) = if !l.overview.search.text.trim().is_empty() {
            ("No matching sessions", "")
        } else if let Some(section) = l.overview.filter {
            match section {
                Section::Running => ("No running sessions", ""),
                Section::Settled => ("No settled sessions", ""),
                Section::Unread => ("No unread sessions", ""),
                Section::Waiting => ("No waiting sessions", ""),
            }
        } else if l.overview.archived {
            ("No archived sessions", "")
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
    let selected = l.overview.session_cursor().cloned();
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
                ListRow::Header { section, .. } => format!("overview-group-{section:?}").into(),
                ListRow::Session { id, .. } => row_key(id).into(),
            },
            move |s: &Workspace, i| match &rows[i] {
                ListRow::Header {
                    section,
                    count,
                    collapsed,
                } => group_header(*section, *count, *collapsed, &kit),
                ListRow::Session { id, section } => {
                    session_row(s, id, *section, selected.as_ref() == Some(id), width, &kit)
                }
            },
        )
        .virtual_rows_version(flat.as_ref())
}

fn group_header(section: Section, count: usize, collapsed: bool, k: &Kit) -> El {
    let (title, mark) = match section {
        Section::Waiting => ("Waiting for you", icon(&WAITING, 14.).color(k.c.warning.fg)),
        Section::Unread => ("Unread", ui::status_dot(k.c.text_accent)),
        Section::Running => ("Running", running_spinner(14., k.c.text_accent)),
        Section::Settled => ("Settled", icon(&SETTLED, 14.).color(k.c.success.fg)),
    };
    ui::inline_action(
        row()
            .w_full()
            .h(HEADER_HEIGHT)
            .px(8.)
            .gap(8.)
            .center_y()
            .radius(k.radius.md)
            .child(row().size(18., 18.).center().a11y_hidden().child(mark))
            .child(text(title).font(k.ty.body_medium).color(k.c.text_base))
            .child(ui::metadata(count.to_string(), k).group_color(k.c.text_base))
            .child(ui::disclosure(!collapsed, k))
            .child(ui::divider(k).w(0.).grow(1.)),
        k,
    )
    .label(format!("{title} {count}"))
    .expanded(!collapsed)
    .on_press(move |s: &mut Workspace| live_mut(s).overview.set_collapsed(section, !collapsed))
}

pub(super) fn local_excerpt(s: &Workspace, index: usize, k: &Kit) -> Option<(String, Color)> {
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
                    .map(crate::live::approval_detail)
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

pub(super) fn snippet(value: String, title: &str) -> Option<String> {
    let plain = if ui::markdown::has_markup(&value) {
        ui::markdown::plain_text(&value, None)
    } else {
        value
    };
    (!plain.is_empty() && plain != title).then_some(plain)
}

fn outcome(session: &Session) -> Option<String> {
    // Prefer the actual reply for unread work, and a saved next step for history.
    let progress = session.focus_progress();
    if (session.unread || progress.is_none())
        && let Some((EntryKind::Assistant, text)) = latest_message(&session.conversation.entries)
        && let Some(reply) = snippet(text, session.display_title())
    {
        return Some(reply);
    }
    let progress = progress?;
    Some(match session.focus_next() {
        Some(next) => format!("{progress} · Next: {next}"),
        None => progress.into(),
    })
}

pub(super) fn vm_reply(thread: &Thread) -> Option<String> {
    let line = thread
        .lines
        .iter()
        .rev()
        .take_while(|line| line.speaker != Speaker::You)
        .find(|line| line.speaker.is_assistant())?;
    snippet(excerpt(&line.text), thread.title())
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
    let detail = excerpt(&crate::live::approval_detail(&prompt));
    let blocker = approval_blocker(l, index, &prompt);
    let help = blocker.map_or_else(
        || format!("Allow once: {detail}"),
        |reason| format!("Cannot allow once: {reason}"),
    );
    let deny_help = blocker.map_or_else(
        || format!("Deny: {detail}"),
        |reason| format!("Cannot deny: {reason}"),
    );
    let answer = move |prompt: ApprovalPrompt, decision| {
        move |s: &mut Workspace| {
            let l = live_mut(s);
            let Some(session) = l.app.sessions.get(index) else {
                return;
            };
            if !session.can_answer_request()
                || !crate::remote::native::project_ready(l, &prompt.project_path)
            {
                return;
            }
            if l.app.respond_to_approval(index, prompt.clone(), decision) {
                l.overview.hold_approval_position.set(true);
            }
        }
    };
    row()
        .key("overview-approval-actions")
        .center_y()
        .gap(5.0)
        .child(action_pill(
            "Allow once",
            help,
            k.c.success.fg,
            format!("overview-approve-{index}"),
            blocker.is_some(),
            answer(prompt.clone(), ApprovalDecision::AllowOnce),
            k,
        ))
        .child(action_pill(
            "Deny",
            deny_help,
            k.c.danger.fg,
            format!("overview-deny-{index}"),
            blocker.is_some(),
            answer(prompt, ApprovalDecision::Deny),
            k,
        ))
}

fn session_row(
    s: &Workspace,
    id: &FeedSession,
    section: Section,
    highlighted: bool,
    width: f32,
    k: &Kit,
) -> El {
    let l = live(s);
    let app = &l.app;
    let (
        title,
        meta,
        provider,
        age,
        excerpt_line,
        pr_badge,
        available,
        draft,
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
            let meta = checkouts::session_context(l, session);
            let pr = app
                .session_pull_request(session)
                .map(|pr| (session.scope.project.clone(), pr));
            let detail = match section {
                Section::Waiting | Section::Running => local_excerpt(s, *index, k),
                Section::Unread | Section::Settled => {
                    outcome(session).map(|text| (text, k.c.text_muted))
                }
            };
            let quick = if app.has_question(session) {
                let target = id.clone();
                Some(
                    inline_control("Answer", None, k.c.warning.fg, k)
                        .key(format!("overview-answer-{index}"))
                        .label("Answer question")
                        .help("Open session to answer the pending question")
                        .on_press(move |s: &mut Workspace, tx: &mut rune::Tx| {
                            choose(s, &target, tx)
                        }),
                )
            } else if let Some(prompt) = app.pending_approval_for(*index) {
                Some(approval_actions(l, *index, prompt.clone(), k))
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
                session.display_title().to_owned(),
                meta,
                ui::provider_name(session.scope.provider),
                format_age(session.last_activity, l.feed.displayed_at()),
                detail,
                pr,
                !session.archiving() && !session.deleting(),
                !session.archived()
                    && (!session.draft.trim().is_empty() || !session.attachments.is_empty()),
                session.pinned,
                quick,
            )
        }
        FeedSession::Vm(link) => {
            let Some((checkout, thread)) = link.resolve(&app.remote.saved) else {
                return el();
            };
            let meta = checkouts::vm_context(app, checkout);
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
                vm_reply(thread).map(|text| (text, k.c.text_muted))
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
                !thread.draft.trim().is_empty(),
                false,
                quick,
            )
        }
    };

    let narrow = width < 560.;
    let metadata = ui::metadata(&meta, k)
        .truncate()
        .grow(1.)
        .min_w(0.)
        .help_when_truncated(&meta);
    let mut primary = row()
        .w_full()
        .min_h(CONTROL_HEIGHT)
        .center_y()
        .gap(8.0)
        .children(pinned.then(|| icon(&ui::PIN, 11.0).color(k.c.text_accent).a11y_hidden()))
        .child(
            text(ui::tabs::title_line(&title))
                .font(crate::theme::row_title(k))
                .color(k.c.text_base)
                .help_when_truncated(&title)
                .truncate()
                .shrink()
                .min_w(0.),
        )
        .children(draft.then(|| ui::caption("Draft", k)));
    let mut detail = None;
    if narrow {
        primary = primary.child(el().grow(1.).min_w(0.));
        detail = Some(
            row()
                .key("overview-context")
                .w_full()
                .center_y()
                .gap(8.)
                .child(metadata)
                .children(inline_action),
        );
    } else {
        primary = primary.child(metadata).children(inline_action);
    }
    primary = primary
        .children(
            (section == Section::Running)
                .then(|| running_spinner(12., k.c.text_muted).key("running")),
        )
        .children(pr_badge.map(|(project, pr)| pr_pill(project, pr, k).key("pull-request")))
        .children((width >= 700.).then(|| {
            icon(ui::provider_glyph_named(provider), 14.)
                .key("provider")
                .color(k.c.icon_muted)
                .help(provider)
                .a11y_hidden()
        }))
        .child(row().min_w(30.).justify_end().child(ui::metadata(&age, k)));

    let mut lines = col()
        .w(0.)
        .grow(1.)
        .min_w(0.)
        .gap(EXCERPT_GAP)
        .child(primary)
        .children(detail);
    let mut description = format!("{meta}, {provider}, {age}");
    if draft {
        description.push_str(", Draft");
    }
    if let Some((snippet, tone)) = excerpt_line {
        description.push_str(", ");
        description.push_str(&snippet);
        let line = text(&snippet).font(k.ty.small).color(tone).w_full();
        lines = lines.child(match section {
            Section::Waiting => line.wrap_anywhere(),
            Section::Running | Section::Unread => line
                .wrap_anywhere()
                .max_lines(2)
                .help_when_truncated(snippet),
            Section::Settled => line.truncate().help_when_truncated(snippet),
        });
    }
    let content = row()
        .w_full()
        .px(8.)
        .py(ROW_PADDING_Y)
        .gap(8.)
        .radius(k.radius.md)
        .fill(if highlighted {
            k.c.hover
        } else {
            Color::TRANSPARENT
        })
        .child(l.feed.project_badge(app, id.project_group(app), k).mt(2.))
        .child(lines);

    let owner = id.clone();
    let item = k
        .interactive(content)
        .mb(ROW_SPACING)
        .role("button")
        .label(&title)
        .description(description)
        .focus_selected(highlighted)
        .disabled(!available)
        .focusable(available)
        .focus_ring(1.5, 0.0, k.c.border_focus)
        .on_press(move |s: &mut Workspace, tx: &mut rune::Tx| {
            super::Target::Session(owner.clone()).press(s, tx)
        });
    match id {
        FeedSession::Local(index) => {
            crate::context::session(item, *index, crate::commands::rename::Place::Overview)
        }
        FeedSession::Vm(_) => item,
    }
}
