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
