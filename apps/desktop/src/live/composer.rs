use rune::{El, TextStyle, col, row, text_input};
use rune_kit::{ButtonVariant, Kit, Placement};

use crate::context::EditMenu;
use crate::select::{Choice, Select, choice_label};
use crate::ui::Button;
use crate::{SEND, STOP, Workspace, on_key, ui};

use super::{live, live_mut};

pub fn composer(s: &Workspace, k: &Kit, padding: f32, wide: bool, layers: &mut Vec<El>) -> El {
    let Some(index) = crate::split::composer_target(live(s)) else {
        return col();
    };
    if let Some(prompt) = crate::questions::active(live(s), index) {
        return crate::questions::view(s, k, index, prompt, padding);
    }
    if live(s).commands.side_owner == Some(index) {
        return crate::commands::side_view(s, k, padding);
    }
    crate::completion::overlay(s, k, layers);
    let live = live(s);
    if index >= live.app.sessions.len() || index >= live.drafts.len() {
        return col();
    }
    let session = &live.app.sessions[index];
    let draft = &live.drafts[index];
    let queued = live.app.will_queue(index);
    let input = text_input(draft, TextStyle::new(14.0, 400.0).lh(23.0))
        .label("Message")
        .placeholder(
            "Use / for commands, @ for files, # for PRs.",
            k.c.text_muted,
        )
        .help(if queued {
            "Enter to queue · Shift+Enter for a new line"
        } else {
            "Enter to send · Shift+Enter for a new line"
        })
        .color(k.c.text_base)
        .selection_color(k.selection())
        .w_full()
        .edit_menu_changed(
            format!("live-draft-{index}"),
            move |s| live_mut(s).drafts.get_mut(index),
            crate::completion::changed,
        )
        .on_input_key(on_key)
        .on_submit(Workspace::send)
        .on_input_paste(move |s: &mut Workspace, content, _| {
            if let Some(image) = content.image() {
                live_mut(s).app.attach_image(
                    index,
                    "Pasted image.png".into(),
                    image.png().to_vec(),
                );
                return true;
            }
            let l = live_mut(s);
            let draft = &l.drafts[index];
            let (start, end) = draft.range();
            l.app.sessions[index].sync_draft_text(&draft.text);
            if l.app
                .paste_text(index, start..end, content.text())
                .is_some()
            {
                l.schedule();
            }
            false
        })
        .on_drop_files(move |s: &mut Workspace, paths, _| {
            let project = live_mut(s).app.sessions[index].scope.project.clone();
            for path in paths {
                match path.strip_prefix(&project) {
                    Ok(path) => live_mut(s)
                        .app
                        .attach_file(index, path.to_string_lossy().into_owned()),
                    Err(_) => live_mut(s).app.sessions[index].attachment_error(
                        path.to_string_lossy().into_owned(),
                        "Drop files from this session’s project".into(),
                    ),
                }
            }
        });
    let submit = Button::new(if queued { "Queue" } else { "Send" })
        .icon(if queued { &ui::QUEUE } else { &SEND })
        .variant(ButtonVariant::Contrast)
        .disabled(
            !crate::remote::native::ready(live)
                || !session.can_submit()
                || (!queued && !session.can_send())
                || (draft.text.trim().is_empty() && session.attachments.is_empty()),
        )
        .on_press_tx(Workspace::send)
        .build(k)
        .key("send")
        .label(if queued {
            "Queue message"
        } else {
            "Send message"
        })
        .help(if queued {
            "Queue message · Enter\nRuns after earlier work · Shift+Enter for a new line"
        } else {
            "Send message · Enter\nShift+Enter for a new line"
        });
    let actions = row()
        .key("composer-actions")
        .center_y()
        .justify_end()
        .gap(6.0)
        .children((session.working() || session.stopping()).then(|| {
            Button::new(if session.stopping() {
                "Stopping…"
            } else {
                "Stop"
            })
            .icon(&STOP)
            .variant(ButtonVariant::GhostMuted)
            .disabled(session.stopping())
            .on_press(move |s: &mut Workspace| {
                let live = live_mut(s);
                live.schedule();
                live.app.cancel(index);
            })
            .build(k)
            .px(8.0)
            .key("stop")
            .label("Stop generation")
            .help("Stop generation and pause the queue · Escape")
        }))
        .child(submit);
    let pickers = pickers(s, k, index, wide, layers).min_w(0.0);
    let usage_label = wide || rune::memo::window_layout("main-pane").is_some_and(|r| r[2] > 440.0);
    let usage = row()
        .center_y()
        .gap(4.0)
        .child(crate::remote::handoff_button(s, k, Some(index)))
        .child(crate::panels::context_meter(s, k, index, usage_label, true));
    let controls = if wide {
        row().center_y().gap(8.0).child(pickers.grow(1.0)).child(
            row()
                .center_y()
                .self_end()
                .gap(8.0)
                .child(usage)
                .child(actions),
        )
    } else {
        col().gap(6.0).child(pickers.w_full()).child(
            row()
                .w_full()
                .center_y()
                .gap(8.0)
                .child(usage.grow(1.0).min_w(0.0).flex_wrap())
                .child(actions.self_end()),
        )
    }
    .key("composer-controls")
    .w_full();
    let activity = crate::activity::session_activity(s, index);
    let has_queue = !session.queue.is_empty() || !session.inbox.items.is_empty();
    let status =
        row()
            .w_full()
            .flex_wrap()
            .center_y()
            .gap(6.0)
            .children(activity.as_ref().map(|a| {
                crate::activity::indicator(a, session.options.agent.as_deref(), k).grow(1.0)
            }))
            .children((activity.is_none() && has_queue).then(|| rune::el().grow(1.0)))
            .children(has_queue.then(|| crate::panels::queue_summary(s, k, index)));
    let context = col()
        .key(format!("composer-context-{index}"))
        .w_full()
        .max_h(180.0)
        .gap(6.0)
        .children(crate::split::composer_target_bar(s, k))
        .children(crate::worktree::setup_banner(s, k, &session.scope.project))
        .children((activity.is_some() || has_queue).then_some(status))
        .children((!session.shells.is_empty()).then(|| crate::activity::shells(s, k, index)))
        .child(crate::panels::composer_context(s, k, index));
    crate::panels::queue_popover(s, k, index, layers);
    crate::panels::context_popover(s, k, index, layers);
    ui::composer(
        crate::composer::editor(s, index, input),
        controls,
        context,
        padding,
        k,
    )
}

fn pickers(s: &Workspace, k: &Kit, index: usize, wide: bool, layers: &mut Vec<El>) -> El {
    let live = live(s);
    let maximum = rune::memo::window_layout("composer-options").map_or(200.0, |r| r[2].max(80.0));
    let secondary_max = maximum.min(if wide { 148.0 } else { 136.0 });
    let mut content = row()
        .key("composer-options")
        .flex_wrap()
        .gap(4.0)
        .center_y();
    let session = &live.app.sessions[index];
    let choices = live.app.choices.get(&session.scope);
    let providers = live.app.available_providers(Some(&session.scope.project));
    if providers.iter().any(|&p| p != session.scope.provider) {
        content = content.child(
            Select::choices(
                "provider",
                providers
                    .iter()
                    .map(|p| Choice::new(p.as_str(), p.name()))
                    .collect(),
            )
            .label("Provider")
            .display(session.scope.provider.name())
            .menu_description("Choose the provider for the next message in this conversation.")
            .disabled(!live.app.can_switch_provider(index))
            .current(Some(session.scope.provider.as_str()))
            .placement(Placement::TopStart)
            .open(live.menu == Some(("provider", index)))
            .on_toggle(move |s: &mut Workspace| {
                toggle_menu_for(s, "provider", index);
                let l = live_mut(s);
                if l.menu.is_some_and(|(name, _)| name == "provider") {
                    l.refresh_installed_providers();
                }
            })
            .on_close(|s: &mut Workspace| live_mut(s).menu = None)
            .on_choose(move |s: &mut Workspace, value, _| {
                let l = live_mut(s);
                if l.menu != Some(("provider", index)) {
                    return;
                }
                if let Some(&provider) = providers.iter().find(|p| p.as_str() == value)
                    && l.app.switch_provider(index, provider)
                {
                    l.schedule();
                }
                l.menu = None;
                l.focus();
            })
            .build(k, layers)
            .max_w(maximum),
        );
    }
    content = content.child(
        Select::new::<&str>("model", &[])
            .current(
                choices
                    .and_then(|c| {
                        c.models
                            .iter()
                            .find(|m| Some(&m.id) == session.options.model.as_ref())
                    })
                    .map(|m| m.name.as_str())
                    .or(session.options.model.as_deref()),
            )
            .placeholder("Provider default")
            .label("Model")
            .prominent()
            .placement(Placement::TopStart)
            .open(live.models.is_open())
            .disabled(
                session.archived() || session.archiving() || !session.scope.provider_available(),
            )
            .on_toggle(|s: &mut Workspace| crate::models::open(s, None))
            .trigger(k)
            .max_w(maximum.min(if wide { 196.0 } else { 172.0 }))
            .min_w(0.0),
    );
    if let Some(choices) = choices {
        let model_id = session
            .options
            .model
            .as_ref()
            .or(choices.default_model.as_ref());
        if let Some(model) = choices
            .models
            .iter()
            .find(|model| Some(&model.id) == model_id)
            && !model.efforts.is_empty()
        {
            let default = model
                .default_effort
                .as_deref()
                .and_then(|id| model.efforts.iter().find(|e| e.id == id))
                .map(choice_label);
            let mut efforts = vec![
                Choice::new("", "Model default").detail(default.unwrap_or("Let the model choose")),
            ];
            efforts.extend(model.efforts.iter().map(effort_choice));
            let current = session.options.effort.as_deref().unwrap_or("");
            let display = model
                .efforts
                .iter()
                .find(|e| e.id == current)
                .map(choice_label)
                .or(default.filter(|_| current.is_empty()))
                .unwrap_or(if current.is_empty() {
                    "Default"
                } else {
                    current
                });
            content = content.child(
                Select::choices("effort", efforts)
                    .current(Some(current))
                    .display(display)
                    .label("Reasoning effort")
                    .menu_description("Depth of reasoning for the next message")
                    .width(280.0)
                    .placement(Placement::TopStart)
                    .open(live.menu == Some(("effort", index)))
                    .disabled(session.archived() || session.archiving())
                    .on_toggle(move |s: &mut Workspace| toggle_menu_for(s, "effort", index))
                    .on_close(|s: &mut Workspace| live_mut(s).menu = None)
                    .on_choose(move |s: &mut Workspace, value, _| {
                        let live = live_mut(s);
                        live.app
                            .set_effort(index, (!value.is_empty()).then(|| value.into()));
                        live.menu = None;
                        live.focus();
                    })
                    .build(k, layers)
                    .max_w(secondary_max),
            );
        }
        if !choices.agents.is_empty() {
            let mut agents =
                vec![Choice::new("", "Default agent").detail("Use the provider's default agent")];
            agents.extend(
                choices
                    .agents
                    .iter()
                    .map(|agent| Choice::new(&agent.id, choice_label(agent))),
            );
            content = content.child(
                Select::choices("agent", agents)
                    .current(Some(session.options.agent.as_deref().unwrap_or("")))
                    .label("Agent")
                    .menu_description("Agent for the next message")
                    .width(280.0)
                    .placement(Placement::TopStart)
                    .open(live.menu == Some(("agent", index)))
                    .disabled(session.archived() || session.archiving())
                    .on_toggle(move |s: &mut Workspace| toggle_menu_for(s, "agent", index))
                    .on_close(|s: &mut Workspace| live_mut(s).menu = None)
                    .on_choose(move |s: &mut Workspace, value, _| {
                        let live = live_mut(s);
                        live.app.sessions[index].options.agent =
                            (!value.is_empty()).then(|| value.into());
                        live.app.options_changed(index);
                        live.menu = None;
                        live.focus();
                    })
                    .build(k, layers)
                    .max_w(secondary_max),
            );
        }
    }
    if session.scope.provider == caelum_core::application::Provider::Codex
        && caelum_core::remote::native::checkout_id(&session.scope.project).is_some()
    {
        use caelum_core::application::CodexPermissions;
        let current = session.options.permissions.unwrap_or_default();
        let choices = CodexPermissions::ALL
            .iter()
            .map(|p| Choice::new(p.as_str(), p.label()).detail(p.description()))
            .collect();
        content = content.child(
            Select::choices("permissions", choices)
                .current(Some(current.as_str()))
                .display(current.short_label())
                .label("Permissions")
                .menu_description("Approval and sandbox policy for Codex in this VM")
                .width(300.0)
                .placement(Placement::TopStart)
                .open(live.menu == Some(("permissions", index)))
                .disabled(session.archived() || session.archiving())
                .on_toggle(move |s: &mut Workspace| toggle_menu_for(s, "permissions", index))
                .on_close(|s: &mut Workspace| live_mut(s).menu = None)
                .on_choose(move |s: &mut Workspace, value, _| {
                    let live = live_mut(s);
                    if let Some(permissions) = CodexPermissions::from_id(value) {
                        live.app.set_permissions(index, permissions);
                    }
                    live.menu = None;
                    live.focus();
                })
                .build(k, layers)
                .max_w(secondary_max),
        );
    }
    content
}

fn effort_choice(effort: &caelum_protocol::ProviderChoice) -> Choice {
    let choice = Choice::new(&effort.id, choice_label(effort));
    match effort_description(&effort.id) {
        Some(description) => choice.detail(description),
        None => choice,
    }
}

pub(super) fn effort_description(id: &str) -> Option<&'static str> {
    match id.to_ascii_lowercase().as_str() {
        "none" => Some("Respond without extra reasoning"),
        "minimal" | "low" => Some("Less reasoning, quicker responses"),
        "medium" => Some("Balance reasoning depth and speed"),
        "high" => Some("Think more deeply about complex tasks"),
        "xhigh" | "max" => Some("Use the maximum reasoning effort for complex tasks"),
        _ => None,
    }
}

fn toggle_menu_for(s: &mut Workspace, name: &'static str, index: usize) {
    let live = live_mut(s);
    let next = Some((name, index));
    live.menu = if live.menu == next { None } else { next };
}

pub fn open_effort(s: &mut Workspace, index: usize) {
    let live = live_mut(s);
    live.menu = Some(("effort", index));
    live.drafts[index].focused = false;
}
