use std::rc::Rc;

use caelum_core::{
    application::{
        EntryKind, FeedSession, OverviewActivity, Session, SessionBucket,
        presentation::{TurnPreview, excerpt, latest_message},
    },
    remote::{Job, Speaker, Thread, Turn},
};
use caelum_protocol::{ApprovalDecision, ApprovalPrompt, GitHubPullRequest};
use rune::{Color, El, col, el, icon, row, text};
use rune_kit::Kit;

use super::{Section, choose, row_key, running_spinner};
use crate::{
    Workspace, checkouts,
    live::{Live, live, live_mut},
    ui,
};

const CONTROL_HEIGHT: f32 = 24.0;
const ROW_PADDING_Y: f32 = 9.;

#[derive(Hash)]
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

    fn visible<'a>(
        &'a self,
        state: &'a super::State,
    ) -> impl Iterator<Item = (Section, &'a [FeedSession], bool)> {
        let active = self.count(Section::Waiting) > 0
            || self.count(Section::Unread) > 0
            || self.count(Section::Running) > 0;
        Section::ALL
            .into_iter()
            .zip(&self.0)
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
                Some((section, rows.as_slice(), collapsed))
            })
    }

    pub(super) fn preview(&self, l: &Live) -> Option<FeedSession> {
        let state = &l.overview;
        let selected = state.session_cursor();
        let automatic = state.preview_mode != super::PreviewMode::Dismissed && !state.archived;
        self.visible(state)
            .filter(|(_, _, collapsed)| !collapsed)
            .filter(|(section, _, _)| {
                selected.is_some()
                    || (automatic && matches!(section, Section::Waiting | Section::Unread))
            })
            .flat_map(|(_, rows, _)| rows)
            .find(|id| {
                selected.as_ref().is_none_or(|current| current == *id) && id.can_open(&l.app)
            })
            .cloned()
    }
}

pub(super) fn ordered_sessions(l: &Live) -> Vec<FeedSession> {
    Groups::new(l, &l.overview.search.text, l.overview.archived)
        .visible(&l.overview)
        .filter(|(_, _, collapsed)| !collapsed)
        .flat_map(|(_, rows, _)| rows)
        .cloned()
        .collect()
}

pub(super) fn view(s: &Workspace, groups: Groups, width: f32, k: &Kit) -> El {
    let l = live(s);
    // One keyed window keeps the reading position when an earlier group folds
    // or a live session moves between groups.
    let mut rows = Vec::new();
    for (section, items, collapsed) in groups.visible(&l.overview) {
        let count = items.len();
        rows.push(ListRow::Header {
            section,
            count,
            collapsed,
        });
        if !collapsed {
            rows.extend(
                items
                    .iter()
                    .cloned()
                    .map(|id| ListRow::Session { id, section }),
            );
        }
    }
    if rows.is_empty() {
        let title = if !l.overview.search.text.trim().is_empty() {
            "No matching sessions"
        } else if let Some(section) = l.overview.filter {
            match section {
                Section::Running => "No running sessions",
                Section::Settled => "No settled sessions",
                Section::Unread => "No unread sessions",
                Section::Waiting => "No waiting sessions",
            }
        } else if l.overview.archived {
            "No archived sessions"
        } else if l.app.projects.is_empty() {
            "No open projects"
        } else {
            "No sessions yet"
        };
        return ui::empty(title, "", k);
    }
    let rows = Rc::new(rows);
    let keys = rows.clone();
    let items = rows.clone();
    let kit = k.clone();
    col()
        .w_full()
        .key("overview-rows")
        .role("list")
        .label("Sessions")
        .growth(rune::GrowthSpec::default())
        .virtual_rows(
            rows.len(),
            CONTROL_HEIGHT + 2. * ROW_PADDING_Y + k.ty.small.line_height + 1.,
            move |_: &Workspace, i| match &keys[i] {
                ListRow::Header { section, .. } => format!("overview-group-{section:?}").into(),
                ListRow::Session { id, .. } => row_key(id).into(),
            },
            move |s: &Workspace, i| match &items[i] {
                ListRow::Header {
                    section,
                    count,
                    collapsed,
                } => {
                    let gap = if width < 600. { 18. } else { 20. };
                    group_header(*section, *count, *collapsed, &kit)
                        .mt(if i == 0 { 0. } else { gap })
                        .mb(if *collapsed { 0. } else { 2. })
                }
                ListRow::Session { id, section } => {
                    let divider = matches!(items.get(i + 1), Some(ListRow::Session { .. }));
                    session_row(s, id, *section, width, &kit)
                        .children(divider.then(|| col().w_full().px(8.).child(ui::divider(&kit))))
                }
            },
        )
        .virtual_rows_version(rows.as_ref())
}

fn group_header(section: Section, count: usize, collapsed: bool, k: &Kit) -> El {
    let title = match section {
        Section::Waiting => "Waiting for you",
        Section::Unread => "Unread",
        Section::Running => "Running",
        Section::Settled => "Settled",
    };
    ui::inline_action(
        row()
            .h(22.)
            .px(8.)
            .gap(6.)
            .center_y()
            .radius(k.radius.md)
            .child(ui::group_heading(&format!("{title} · {count}"), k).group_color(k.c.text_base))
            .child(ui::disclosure(!collapsed, k)),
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
                Some((text, k.c.warning.fg))
            }
            OverviewActivity::Approval(summary) => {
                let detail = l
                    .app
                    .pending_approval_for(index)
                    .map(crate::live::approval_detail)
                    .unwrap_or_else(|| summary.to_owned());
                Some((excerpt(&detail), k.c.warning.fg))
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

fn inline_control(label: &str, tone: Color, k: &Kit) -> El {
    k.interactive(
        row()
            .center_y()
            .h(CONTROL_HEIGHT)
            .px(8.0)
            .radius(k.radius.md)
            .child(text(label).font(k.ty.small_medium).color(tone)),
    )
    .role("button")
    .label(label)
    .focusable(true)
    .focus_ring(1.5, 0.0, k.c.border_focus)
}

pub(super) fn pr_link(project: String, pr: &GitHubPullRequest, k: &Kit) -> El {
    let url = pr.url.clone();
    ui::inline_action(
        ui::metadata(format!("#{}", pr.number), k).group_color(k.c.text_accent),
        k,
    )
    .key("pull-request")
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
    inline_control(label, tone, k)
        .key(key)
        .help(help.into())
        .disabled(disabled)
        .focusable(!disabled)
        .opacity(if disabled { 0.5 } else { 1.0 })
        .on_press(on_press)
}

pub(super) fn approval_actions(
    l: &Live,
    index: usize,
    prompt: &ApprovalPrompt,
    expanded: bool,
    k: &Kit,
) -> El {
    let detail = excerpt(&crate::live::approval_detail(prompt));
    let blocker = approval_blocker(l, index, prompt);
    let answer = |label: &str, decision, tone, key: &str| {
        let prompt = prompt.clone();
        action_pill(
            label,
            blocker.map_or_else(
                || format!("{label}: {detail}"),
                |reason| format!("Cannot {}: {reason}", label.to_lowercase()),
            ),
            tone,
            format!("overview-{key}-{index}"),
            blocker.is_some(),
            move |s: &mut Workspace| {
                let l = live_mut(s);
                if approval_blocker(l, index, &prompt).is_none()
                    && l.app.respond_to_approval(index, prompt.clone(), decision)
                {
                    l.overview.hold_approval_position.set(true);
                }
            },
            k,
        )
    };
    let actions = row()
        .key("overview-approval-actions")
        .center_y()
        .radius(k.radius.md);
    let allow = answer(
        "Allow once",
        ApprovalDecision::AllowOnce,
        k.c.success.fg,
        "approve",
    );
    let always = prompt.supports_allow_always.then(|| {
        answer(
            "Always allow",
            ApprovalDecision::AllowAlways,
            k.c.text_base,
            "allow-always",
        )
    });
    let deny = answer("Deny", ApprovalDecision::Deny, k.c.danger.fg, "deny");
    if !expanded {
        let divider = || el().w(1.).h(12.).fill(k.c.border_base);
        return actions
            .child(allow)
            .children(always.into_iter().flat_map(|button| [divider(), button]))
            .child(divider())
            .child(deny);
    }
    let grant = prompt.clone();
    let rule = prompt
        .repeatable
        .as_ref()
        .map(|rule| rule.to_string().replace('`', ""));
    let help = blocker
        .map(str::to_owned)
        .or(rule)
        .unwrap_or_else(|| "This request cannot be matched by a session rule.".into());
    let similar = (!prompt.supports_allow_always || prompt.repeatable.is_some()).then(|| {
        action_pill(
            "Allow similar in session",
            help,
            k.c.text_base,
            format!("overview-allow-similar-{index}"),
            blocker.is_some() || !l.app.can_allow_similar(prompt),
            move |s: &mut Workspace| {
                let l = live_mut(s);
                if approval_blocker(l, index, &grant).is_none() && l.app.can_allow_similar(&grant) {
                    l.app.allow_similar(grant.clone());
                    l.overview.hold_approval_position.set(true);
                }
            },
            k,
        )
    });
    actions.w_full().flex_wrap().gap(6.).children(
        [Some(allow), always, similar, Some(deny)]
            .into_iter()
            .flatten()
            .map(|button| button.fill(ui::tonal_fill(k))),
    )
}

fn session_row(s: &Workspace, id: &FeedSession, section: Section, width: f32, k: &Kit) -> El {
    let l = live(s);
    let app = &l.app;
    let highlighted = l.overview.session_cursor().as_ref() == Some(id);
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
                return col().w_full().child(editor.px(8.).py(ROW_PADDING_Y));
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
            let quick = if l.overview.previews_session(*index) && section == Section::Waiting {
                None
            } else if app.has_question(session) {
                let target = id.clone();
                Some(
                    inline_control("Answer", k.c.warning.fg, k)
                        .key(format!("overview-answer-{index}"))
                        .label("Answer question")
                        .help("Open session to answer the pending question")
                        .on_press(move |s: &mut Workspace, tx: &mut rune::Tx| {
                            choose(s, &target, tx)
                        }),
                )
            } else if let Some(prompt) = app.pending_approval_for(*index) {
                Some(approval_actions(l, *index, prompt, false, k))
            } else if session.interactive() && session.working() && !session.stopping() {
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
                session.scope.provider.name(),
                l.overview.age(session.last_activity, l.feed.displayed_at()),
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
                l.overview.age(thread.last_activity, l.feed.displayed_at()),
                detail,
                None,
                app.can_open_vm_thread(link),
                !thread.draft.trim().is_empty(),
                false,
                quick,
            )
        }
    };

    let primary = row()
        .w_full()
        .min_h(CONTROL_HEIGHT)
        .center_y()
        .gap(6.)
        .children(pinned.then(|| icon(&ui::PIN, 11.0).color(k.c.text_accent).a11y_hidden()))
        .child(
            text(ui::tabs::title_line(&title))
                .font(crate::theme::row_title(k))
                .color(k.c.text_base)
                .help_when_truncated(&title)
                .truncate()
                .grow(1.)
                .min_w(0.),
        )
        .children(inline_action.map(|action| action.fill(ui::tonal_fill(k))))
        .child(row().min_w(34.).justify_end().child(ui::metadata(&age, k)));
    let separator = || ui::caption("·", k).a11y_hidden();
    let mut detail = row().key("overview-context").w_full().center_y().gap(5.);
    let mut description = format!("{meta}, {provider}, {age}");
    if draft {
        description.push_str(", Draft");
        detail = detail.child(ui::caption("Draft", k)).child(separator());
    }
    let mut metadata = ui::caption(&meta, k)
        .truncate()
        .min_w(0.)
        .help_when_truncated(&meta);
    if let Some((snippet, tone)) = excerpt_line {
        description.push_str(", ");
        description.push_str(&snippet);
        // Let the excerpt give way before truncating short project / branch names.
        metadata = metadata.max_w(width * 0.42).shrink_by(0.);
        detail = detail
            .children((section == Section::Running).then(|| running_spinner(12., k.c.text_muted)))
            .child(
                text(&snippet)
                    .font(k.ty.small)
                    .color(tone)
                    .truncate()
                    .shrink()
                    .min_w(0.)
                    .help_when_truncated(snippet),
            )
            .child(separator());
    }
    detail = detail.child(metadata);
    if let Some((project, pr)) = pr_badge {
        detail = detail.child(separator()).child(pr_link(project, pr, k));
    }
    let lines = col().w(0.).grow(1.).min_w(0.).child(primary).child(detail);
    let content = row()
        .w_full()
        .px(8.)
        .py(ROW_PADDING_Y)
        .gap(10.)
        .child(
            l.feed
                .project_badge(app, id.project_group(app), k)
                .mt(2.)
                .help(provider),
        )
        .child(lines);

    let owner = id.clone();
    let item = k
        .interactive(ui::selected_row(
            col().w_full().child(content),
            highlighted,
            k,
        ))
        .role("button")
        .label(&title)
        .description(description)
        .focus_selected(highlighted)
        .disabled(!available)
        .focusable(available)
        .focus_ring(1.5, -1.5, k.c.border_focus)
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
