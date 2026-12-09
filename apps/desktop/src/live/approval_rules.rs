use super::{Live, live, live_mut};
use crate::{
    Workspace,
    panels::Screen,
    ui::{self, Button},
};
use caelum_core::application::SessionKey;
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
                .child(
                    Button::new("Allow similar in session")
                        .variant(ButtonVariant::Neutral)
                        .disabled(busy || !l.app.can_allow_similar(prompt))
                        .on_press(move |s: &mut Workspace| {
                            live_mut(s).app.allow_similar(grant.clone())
                        })
                        .build(k)
                        .help(detail.unwrap_or_else(|| {
                            "This request cannot be matched by a session rule.".into()
                        }))
                        .key(format!("allow-similar-{}", prompt.request_id)),
                )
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

fn visible_inline(l: &Live, index: usize) -> bool {
    if l.panels.screen == Screen::Conversation && l.app.selected == Some(index) {
        return true;
    }
    l.split.is_visible(l.window_width.get())
        && matches!(
            l.split.visible_secondary(),
            Some(crate::split::SecondaryPane::Session(shown)) if *shown == index
        )
}

fn overview_visible(l: &Live) -> bool {
    l.panels.screen == Screen::Overview
        || (l.split.is_visible(l.window_width.get())
            && matches!(
                l.split.visible_secondary(),
                Some(crate::split::SecondaryPane::Overview)
            ))
}

fn pending(l: &Live) -> Vec<(usize, ApprovalPrompt)> {
    if overview_visible(l) {
        return Vec::new();
    }
    let mut seen = std::collections::HashSet::new();
    let mut pending = Vec::new();
    for (index, session) in l.app.sessions.iter().enumerate() {
        if session.archived() || session.forgotten() || visible_inline(l, index) {
            continue;
        }
        let Some(prompt) = l.app.pending_approval_for(index) else {
            continue;
        };
        let identity = (
            prompt.project_path.clone(),
            prompt.provider.clone(),
            prompt.session_id.clone(),
            prompt.request_id.clone(),
            prompt.attempt.clone(),
        );
        if seen.insert(identity) {
            pending.push((index, prompt.clone()));
        }
    }
    pending
}

fn blocker(l: &Live, index: usize, prompt: &ApprovalPrompt) -> Option<&'static str> {
    if l.app.pending_approval_for(index) != Some(prompt) {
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
    owner: &Option<SessionKey>,
    fallback: usize,
    prompt: ApprovalPrompt,
    decision: ApprovalDecision,
) {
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
    l.app.respond_to_approval(index, prompt, decision);
}

pub(crate) fn floating_overlay(s: &Workspace, k: &Kit, layers: &mut Vec<El>) {
    let l = live(s);
    if l.base_obscured() {
        return;
    }
    let pending = pending(l);
    let total = pending.len();
    let Some((index, prompt)) = pending.into_iter().next() else {
        return;
    };
    let session = &l.app.sessions[index];
    let project = crate::checkouts::project_name(&l.app, l.app.group_path(&session.scope.project));
    let provider = ui::provider_name(session.scope.provider);
    let thread = session
        .title
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("Session");
    let owner = session.key();
    let summary = prompt.summary.trim();
    let command = (!prompt.description.trim().is_empty()).then(|| prompt.description.trim());
    let blocked = blocker(l, index, &prompt);
    let allow = prompt.clone();
    let deny = prompt.clone();
    let allow_owner = owner.clone();
    let deny_owner = owner.clone();
    let card = col()
        .key("floating-approval-overlay")
        .role("alertdialog")
        .label("Approval needed")
        .pin(None, Some(52.0), Some(16.0), None)
        .w(324.0)
        .padding(14.0)
        .gap(10.0)
        .radius(12.0)
        .fill(k.alpha(k.c.layer_02, 0.96))
        .border(1.0, k.c.border_strong)
        .shadow(
            8.0,
            28.0,
            k.alpha(rune::Color::BLACK, if k.dark { 0.45 } else { 0.14 }),
        )
        .child(
            row()
                .w_full()
                .center_y()
                .justify_between()
                .gap(8.0)
                .child(
                    rune::text("APPROVAL NEEDED")
                        .font(rune::TextStyle::new(10.5, 650.0))
                        .color(k.c.warning.fg),
                )
                .child(
                    ui::caption(project, k)
                        .key("floating-approval-project")
                        .truncate()
                        .max_w(132.0),
                ),
        )
        .child(
            rune::text(format!("{provider} · {thread}"))
                .key("floating-approval-owner")
                .font(k.ty.ui_medium)
                .color(k.c.text_base)
                .truncate()
                .w_full(),
        )
        .children((!summary.is_empty()).then(|| {
            rune::text(summary)
                .font(k.ty.ui)
                .color(k.c.text_muted)
                .wrap()
        }))
        .children(command.map(|command| {
            rune::text(command)
                .key("floating-approval-command")
                .font(rune::TextStyle {
                    size: 11.5,
                    line_height: 17.0,
                    ..k.ty.mono
                })
                .color(k.c.text_muted)
                .max_lines(3)
                .help(command)
                .w_full()
                .px(8.0)
                .py(6.0)
                .radius(6.0)
                .fill(k.c.bg_base)
                .border(1.0, k.c.border_weak)
        }))
        .children(blocked.map(|reason| {
            ui::caption(reason, k)
                .key("floating-approval-blocked")
                .color(k.c.text_muted)
                .wrap()
        }))
        .child(
            row()
                .w_full()
                .center_y()
                .justify_between()
                .gap(8.0)
                .children((total > 1).then(|| {
                    ui::caption(format!("1 of {total}"), k).key("floating-approval-count")
                }))
                .child(
                    row()
                        .gap(6.0)
                        .child(
                            Button::new("Deny")
                                .variant(ButtonVariant::GhostMuted)
                                .disabled(blocked.is_some())
                                .on_press(move |s: &mut Workspace| {
                                    respond(
                                        s,
                                        &deny_owner,
                                        index,
                                        deny.clone(),
                                        ApprovalDecision::Deny,
                                    );
                                })
                                .build(k)
                                .h(28.0)
                                .px(12.0)
                                .key("floating-approval-deny"),
                        )
                        .child(
                            Button::new("Approve")
                                .variant(ButtonVariant::Contrast)
                                .disabled(blocked.is_some())
                                .on_press(move |s: &mut Workspace| {
                                    respond(
                                        s,
                                        &allow_owner,
                                        index,
                                        allow.clone(),
                                        ApprovalDecision::AllowOnce,
                                    );
                                })
                                .build(k)
                                .h(28.0)
                                .px(12.0)
                                .key("floating-approval-approve"),
                        ),
                ),
        )
        .on_press(|_: &mut Workspace| {});
    layers.push(card);
}
