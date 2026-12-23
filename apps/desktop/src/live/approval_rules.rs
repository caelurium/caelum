use super::{Live, live, live_mut};
use crate::{
    Workspace,
    panels::Screen,
    ui::{self, Button},
};
use caelum_core::application::{OverviewActivity, SessionKey};
use caelum_protocol::{ApprovalDecision, ApprovalPrompt};
use rune::{El, ScrollSpec, col, row};
use rune_kit::{ButtonVariant, Kit, ScrollBar};

const TRIGGER: &str = "session-approval-rules";

pub(super) fn trigger(l: &Live, index: usize, k: &Kit) -> Option<El> {
    let owner = l.app.sessions[index].key()?;
    let n = l.app.approval_rules(&owner).len();
    (n > 0).then(|| {
        Button::new(format!(
            "{n} auto-allow rule{}",
            if n == 1 { "" } else { "s" }
        ))
        .variant(ButtonVariant::GhostMuted)
        .on_press(move |s: &mut Workspace| {
            open(live_mut(s), owner.clone());
        })
        .build(k)
        .h(24.0)
        .px(7.0)
        // Toolbar chrome must not glide under the pointer when its label or the
        // heading reflows: an immediate click has to reach the badge.
        .instant_changes()
        .key(if l.app.selected == Some(index) {
            TRIGGER.to_owned()
        } else {
            format!("{TRIGGER}-{index}")
        })
    })
}

pub(crate) fn open(l: &mut Live, owner: SessionKey) {
    l.rules_owner = Some(owner);
    crate::panels::open_detail(l, Screen::ApprovalRules);
}

pub(crate) fn view(s: &Workspace, k: &Kit) -> El {
    let l = live(s);
    let Some(owner) = l.rules_owner.as_ref() else {
        return col();
    };
    let mut list = col()
        .key("approval-rules")
        .w_full()
        .gap(6.0)
        .child(ui::caption(format!("{} · {}", owner.scope.provider.name(), owner.id), k).wrap())
        .child(ui::divider(k));
    if l.app.approval_rules(owner).is_empty() {
        return list.child(ui::caption("No remembered rules", k));
    }
    for (i, rule) in l.app.approval_rules(owner).iter().enumerate() {
        let key = owner.clone();
        let remove = rule.clone();
        list = list.child(
            row()
                .w_full()
                .center_y()
                .gap(6.0)
                .child(
                    ui::caption(rule.to_string().replace('`', ""), k)
                        .wrap()
                        .grow(1.0)
                        .min_w(0.0),
                )
                .child(
                    Button::new("Remove")
                        .variant(ButtonVariant::GhostMuted)
                        .on_press(move |s: &mut Workspace| {
                            live_mut(s).app.revoke_approval_rules(&key, Some(&remove))
                        })
                        .build(k)
                        .key(format!("revoke-rule-{i}")),
                ),
        );
    }
    let key = owner.clone();
    list.child(ui::divider(k))
        .child(
            Button::new("Clear rules")
                .variant(ButtonVariant::Neutral)
                .on_press(move |s: &mut Workspace| {
                    let l = live_mut(s);
                    l.app.revoke_approval_rules(&key, None);
                    // Clearing removes the heading badge that owned focus. Keep
                    // keyboard ownership on the open route so Escape still
                    // returns to the workspace.
                    if l.app.approval_rules(&key).is_empty() {
                        l.panels.focus_route("workspace-back");
                    }
                })
                .build(k)
                .key("clear-approval-rules"),
        )
        .h_full()
        .min_h(0.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .scroll_bar(k)
}

pub(crate) fn approval_detail(prompt: &ApprovalPrompt) -> String {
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

pub(crate) fn actions(l: &Live, prompt: &ApprovalPrompt, k: &Kit) -> El {
    let busy = l.app.scoped_approval_pending(prompt)
        || !crate::remote::native::project_ready(l, &prompt.project_path);
    let allow = prompt.clone();
    let grant = prompt.clone();
    let deny = prompt.clone();
    let detail = prompt
        .repeatable
        .as_ref()
        .map(|r| r.to_string().replace('`', ""));
    let can_similar = l.app.can_allow_similar(prompt);
    let vm_codex_ask = (prompt.provider == "codex"
        && caelum_core::remote::native::checkout_id(&prompt.project_path).is_some())
    .then(|| owner_index(l, prompt))
    .flatten()
    .filter(|&index| {
        l.app.sessions[index]
            .options
            .permissions
            .unwrap_or_default()
            == caelum_core::application::CodexPermissions::Ask
    });
    col()
        .w_full()
        .gap(6.0)
        .children(
            detail
                .as_ref()
                .map(|d| ui::caption(format!("Session rule: {d}"), k).wrap()),
        )
        .child(
            row()
                .w_full()
                .flex_wrap()
                .gap(8.0)
                .center_y()
                .child(
                    Button::new("Allow once")
                        .variant(ButtonVariant::Contrast)
                        .disabled(busy)
                        .on_press(move |s: &mut Workspace| {
                            live_mut(s)
                                .app
                                .approve(allow.clone(), ApprovalDecision::AllowOnce)
                        })
                        .build(k)
                        .key(format!("allow-once-{}", prompt.request_id)),
                )
                .children((can_similar || vm_codex_ask.is_none()).then(|| {
                    Button::new("Allow similar in session")
                        .variant(ButtonVariant::Neutral)
                        .disabled(busy || !can_similar)
                        .on_press(move |s: &mut Workspace| {
                            live_mut(s).app.allow_similar(grant.clone())
                        })
                        .build(k)
                        .help(detail.unwrap_or_else(|| {
                            "This request cannot be matched by a session rule.".into()
                        }))
                        .key(format!("allow-similar-{}", prompt.request_id))
                }))
                .children(vm_codex_ask.map(|owner| {
                    Button::new("Auto-approve in VM")
                        .variant(ButtonVariant::Neutral)
                        .disabled(busy)
                        .on_press(move |s: &mut Workspace| {
                            live_mut(s).app.set_permissions(
                                owner,
                                caelum_core::application::CodexPermissions::AutoWorkspace,
                            )
                        })
                        .build(k)
                        .help(
                            "Switch this VM to Auto-approve workspace so Codex runs commands without asking.",
                        )
                        .key(format!("auto-approve-vm-{}", prompt.request_id))
                }))
                .child(
                    Button::new("Deny")
                        .variant(ButtonVariant::GhostMuted)
                        .disabled(busy)
                        .on_press(move |s: &mut Workspace| {
                            live_mut(s)
                                .app
                                .approve(deny.clone(), ApprovalDecision::Deny)
                        })
                        .build(k)
                        .key(format!("deny-{}", prompt.request_id)),
                ),
        )
}

fn page_obscured(l: &Live) -> bool {
    l.panels.placement(l.window_width.get()) == Some(crate::panels::Placement::Page)
}

fn visible_inline(l: &Live, index: usize, page: bool) -> bool {
    if page {
        return false;
    }
    if l.panels.screen == Screen::Conversation && l.app.selected == Some(index) {
        return true;
    }
    l.secondary_session() == Some(index)
}

fn overview_rows(l: &Live) -> Option<std::collections::HashSet<usize>> {
    (crate::overview::visible(l) && l.overview.tab == crate::overview::Tab::Sessions)
        .then(|| crate::overview::visible_session_indices(l))
}

fn session_matches(l: &Live, index: usize, prompt: &ApprovalPrompt) -> bool {
    let session = &l.app.sessions[index];
    !session.archived()
        && session.interactive()
        && !session.forgotten()
        && prompt.project_path == session.scope.project
        && prompt.provider == session.scope.provider.as_str()
        && match &prompt.session_id {
            Some(id) => Some(id) == session.remote_id.as_ref(),
            None => session.working() || session.stopping() || !session.shells.is_empty(),
        }
}

fn owner_index(l: &Live, prompt: &ApprovalPrompt) -> Option<usize> {
    let mut fallback = None;
    for index in 0..l.app.sessions.len() {
        if !session_matches(l, index, prompt) {
            continue;
        }
        if prompt.session_id.is_some() || l.app.sessions[index].can_answer_request() {
            return Some(index);
        }
        fallback.get_or_insert(index);
    }
    fallback
}

fn prompt_matches_session(l: &Live, index: usize, prompt: &ApprovalPrompt) -> bool {
    let session = &l.app.sessions[index];
    !session.archived()
        && session.interactive()
        && !session.forgotten()
        && prompt.project_path == session.scope.project
        && prompt.provider == session.scope.provider.as_str()
        && match &prompt.session_id {
            Some(id) => Some(id) == session.remote_id.as_ref(),
            None => true,
        }
}

fn shown_inline(
    l: &Live,
    prompt: &ApprovalPrompt,
    overview_rows: Option<&std::collections::HashSet<usize>>,
    page: bool,
) -> bool {
    if (0..l.app.sessions.len())
        .any(|index| visible_inline(l, index, page) && prompt_matches_session(l, index, prompt))
    {
        return true;
    }
    let Some(rows) = overview_rows else {
        return false;
    };
    rows.iter().any(|&index| {
        prompt_matches_session(l, index, prompt)
            && matches!(
                l.app.overview_activity(&l.app.sessions[index]),
                Some(OverviewActivity::Approval(_))
            )
            && l.app.pending_approval_for(index) == Some(prompt)
    })
}

struct Candidate<'a> {
    prompt: &'a ApprovalPrompt,
    owner: usize,
    blocked: Option<&'static str>,
}

fn candidates(l: &Live) -> Vec<Candidate<'_>> {
    // Avoid walking a large Overview dashboard without a pending approval.
    if l.app.approvals.is_empty() {
        return Vec::new();
    }
    let page = page_obscured(l);
    let overview_rows = (!page).then(|| overview_rows(l)).flatten();
    let mut seen = std::collections::HashSet::new();
    let mut candidates = Vec::new();
    for prompt in &l.app.approvals {
        let identity = (
            prompt.project_path.as_str(),
            prompt.provider.as_str(),
            prompt.session_id.as_deref(),
            prompt.request_id.as_str(),
        );
        if !seen.insert(identity) || shown_inline(l, prompt, overview_rows.as_ref(), page) {
            continue;
        }
        let Some(owner) = owner_index(l, prompt) else {
            continue;
        };
        candidates.push(Candidate {
            prompt,
            owner,
            blocked: blocker(l, owner, prompt),
        });
    }
    candidates
}

fn blocker(l: &Live, index: usize, prompt: &ApprovalPrompt) -> Option<&'static str> {
    if !l.app.approvals.contains(prompt) {
        return Some("This request is no longer pending.");
    }
    let Some(session) = l.app.sessions.get(index) else {
        return Some("This request is no longer pending.");
    };
    if !session.can_answer_request() {
        return Some("Reconnect the session before answering this request.");
    }
    if l.app.scoped_approval_pending(prompt) {
        return Some("Waiting for the current decision.");
    }
    if !crate::remote::native::project_ready(l, &prompt.project_path) {
        return Some("The checkout is not ready to answer this request.");
    }
    None
}

fn respond(
    s: &mut Workspace,
    tx: &mut rune::Tx,
    owner: &Option<SessionKey>,
    fallback: usize,
    prompt: ApprovalPrompt,
    decision: ApprovalDecision,
) {
    // The next request can occupy this same button before the gesture ends.
    if tx.press_clicks() > 1 {
        return;
    }
    let l = live_mut(s);
    let index = match owner {
        Some(owner) => {
            let Some(index) = l.app.sessions.iter().position(|session| {
                !session.archived() && !session.forgotten() && session.key().as_ref() == Some(owner)
            }) else {
                return;
            };
            index
        }
        None => fallback,
    };
    let Some(session) = l.app.sessions.get(index) else {
        return;
    };
    if !session.can_answer_request()
        || !crate::remote::native::project_ready(l, &prompt.project_path)
    {
        return;
    }
    if l.app.respond_to_approval(index, prompt, decision) {
        tx.scroll_to_y("approval-details", 0.);
    }
}

/// Pending work in another thread belongs with the session list. When the
/// list is tucked away, span the whole window below the panes.
pub(crate) fn background(s: &Workspace, k: &Kit, docked: bool) -> Option<El> {
    let l = live(s);
    if l.panels.modal().is_some() {
        return None;
    }
    let candidates = candidates(l);
    let total = candidates.len();
    let position = candidates
        .iter()
        .position(|candidate| candidate.blocked.is_none())
        .unwrap_or(0);
    let candidate = candidates.get(position)?;
    let index = candidate.owner;
    let prompt = candidate.prompt;
    let session = &l.app.sessions[index];
    let project = crate::checkouts::project_name(&l.app, l.app.group_path(&session.scope.project));
    let provider = ui::provider_name(session.scope.provider);
    let thread = if prompt.session_id.is_some() {
        session
            .title
            .lines()
            .map(str::trim)
            .find(|line| !line.is_empty())
            .unwrap_or("Session")
    } else {
        "Project-wide"
    };
    let owner = session.key();
    let summary = prompt.summary.trim();
    let detail = approval_detail(prompt);
    let command = (!detail.trim().is_empty()).then_some(detail);
    let show_summary = !summary.is_empty() && command.as_deref() != Some(summary);
    let blocked = candidate.blocked;
    let allow = prompt.clone();
    let deny = prompt.clone();
    let allow_owner = owner.clone();
    let deny_owner = owner.clone();
    let identity = col()
        .gap(3.0)
        .min_w(0.)
        .child(
            row()
                .w_full()
                .center_y()
                .justify_between()
                .gap(8.0)
                .child(
                    rune::text(project)
                        .key("floating-approval-project")
                        .font(k.ty.ui_medium)
                        .color(k.c.text_base)
                        .grow(1.0)
                        .min_w(0.)
                        .truncate()
                        .help_when_truncated(project),
                )
                .child(
                    rune::text("Approval needed")
                        .font(k.ty.small_medium)
                        .color(k.c.warning.fg),
                ),
        )
        .child(
            rune::text(format!("{provider} · {thread}"))
                .key("floating-approval-owner")
                .font(k.ty.small)
                .color(k.c.text_muted)
                .help_when_truncated(format!("{provider} · {thread}"))
                .truncate()
                .w_full(),
        );
    let details = col()
        .max_h(if docked { 120. } else { 88. })
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .key("approval-details")
        .gap(4.)
        .children(blocked.map(|reason| ui::caption(reason, k).key("floating-approval-blocked")))
        .children(show_summary.then(|| {
            rune::text(summary)
                .font(crate::theme::row_title(k))
                .color(k.c.text_base)
                .wrap()
        }))
        .children(command.map(|command| {
            let help = command.clone();
            ui::metadata(command, k)
                .key("floating-approval-command")
                .color(k.c.text_base)
                .wrap()
                .help(help)
                .w_full()
                .padding(6.0)
                .radius(k.radius.md)
                .fill(k.c.bg_base)
        }))
        .scroll_bar(k);
    let actions = row()
        .center_y()
        .justify_between()
        .gap(4.0)
        .child(if total > 1 {
            ui::caption(format!("{} of {total}", position + 1), k)
                .key("floating-approval-count")
                .min_w(0.)
                .shrink()
        } else {
            rune::el()
        })
        .child(
            row()
                .gap(4.0)
                .child(
                    Button::new("Deny")
                        .variant(ButtonVariant::GhostMuted)
                        .disabled(blocked.is_some())
                        .on_press_tx(move |s: &mut Workspace, tx| {
                            respond(
                                s,
                                tx,
                                &deny_owner,
                                index,
                                deny.clone(),
                                ApprovalDecision::Deny,
                            );
                        })
                        .build(k)
                        .h(32.0)
                        .px(8.0)
                        .key("floating-approval-deny"),
                )
                .child(
                    Button::new("Allow once")
                        .variant(ButtonVariant::Neutral)
                        .disabled(blocked.is_some())
                        .on_press_tx(move |s: &mut Workspace, tx| {
                            respond(
                                s,
                                tx,
                                &allow_owner,
                                index,
                                allow.clone(),
                                ApprovalDecision::AllowOnce,
                            );
                        })
                        .build(k)
                        .h(32.0)
                        .px(8.0)
                        .key("floating-approval-approve"),
                ),
        );
    let card = col()
        .key("floating-approval-overlay")
        .role("alertdialog")
        .label("Approval needed")
        .w_full()
        .child(ui::divider(k));
    if docked {
        return Some(
            card.gap(4.)
                .px(4.)
                .pb(4.)
                .child(identity.w_full())
                .child(details.w_full())
                .child(actions.w_full()),
        );
    }
    Some(
        card.fill(k.c.layer_01).child(
            row()
                .w_full()
                .px(16.)
                .py(8.)
                .center_y()
                .gap(16.)
                .child(identity.w(232.))
                .child(details.w(0.).grow(1.).min_w(0.))
                .child(actions),
        ),
    )
}
