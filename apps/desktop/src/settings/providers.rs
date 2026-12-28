use super::{
    CONTROL_WIDTH, Page, group, group_heading, group_rows, picker, picker_field, provider_location,
    row_key, setting_row, settings_project, settings_provider,
};
use crate::{
    Workspace,
    live::{live, live_mut},
    select::{Select, agent_label, agent_option_label, choice_label, provider_option_label},
    ui::{self, Button},
};
use caelum_core::application::{CodexPermissions, Provider, Scope};
use caelum_core::opencode::ORCHESTRATOR_AGENT_ID;
use caelum_core::remote::native::checkout_id;
use caelum_protocol::{ProviderChoices, ProviderModelChoice, SubagentChoice};
use rune::{El, col, row, text};
use rune_kit::{ButtonVariant, Kit, SelectAppearance, Switch, glyphs};

const MODEL_DEFAULT: &str = "Model default";

fn refresh_choices(s: &mut Workspace, provider: Provider) {
    if let Some(project) = settings_project(s) {
        live_mut(s)
            .app
            .refresh_choices_for(Scope { project, provider });
    }
}

fn missing_cli(error: &str) -> bool {
    error.contains("CLI was not found") || error.contains("Could not find `agy` on PATH")
}

fn setup(s: &Workspace, provider: Provider, k: &Kit) -> El {
    let (status, command) = match provider {
        Provider::Codex => (
            "Codex CLI not found",
            "npm i -g @openai/codex && codex login",
        ),
        Provider::OpenCode => (
            "OpenCode CLI not found",
            "npm i -g @opencode/cli && opencode",
        ),
        Provider::Antigravity => (
            "agy not found on PATH",
            "curl -fsSL https://antigravity.google/cli/install.sh | bash",
        ),
    };
    let key = format!("settings-copy-{}", provider.as_str());
    let copied = s.copy_feedback.is_active(&key, s.clock);
    let copy = Button::new(if copied { "Copied" } else { "Copy" })
        .variant(ButtonVariant::GhostMuted)
        .on_press_tx(move |s, tx| crate::copy_feedback::text(s, tx, key.clone(), command))
        .build(k)
        .h(28.)
        .px(8.)
        .key("settings-provider-copy");
    let refresh = Button::new("Refresh")
        .on_press(move |s: &mut Workspace| {
            live_mut(s).refresh_installed_providers();
            refresh_choices(s, provider);
        })
        .build(k)
        .h(28.)
        .px(10.)
        .key("settings-provider-refresh");
    ui::group_surface(k)
        .key("settings-provider-setup")
        .mt(12.)
        .py(12.)
        .gap(6.)
        .child(
            row()
                .w_full()
                .center_y()
                .gap(6.)
                .child(ui::status_dot(k.c.warning.fg))
                .child(
                    text(status)
                        .font(k.ty.ui_medium)
                        .color(k.c.text_base)
                        .role("status"),
                ),
        )
        .child(
            row()
                .w_full()
                .center_y()
                .gap(8.)
                .child(
                    text(command)
                        .font(k.ty.mono)
                        .color(k.c.text_base)
                        .selectable(true)
                        .wrap_anywhere()
                        .min_w(0.)
                        .grow(1.),
                )
                .child(copy)
                .child(refresh),
        )
        .children((provider == Provider::OpenCode).then(|| {
            row()
                .center_y()
                .gap(6.)
                .child(ui::caption("In OpenCode", k))
                .child(
                    text("/connect")
                        .font(k.ty.mono)
                        .color(k.c.text_base)
                        .selectable(true),
                )
        }))
}

pub(super) fn providers(s: &Workspace, k: &Kit, layers: &mut Vec<El>) -> El {
    let app = &live(s).app;
    let project = settings_project(s);
    let provider = settings_provider(live(s));
    let available = app.selectable_providers(project.as_deref());
    let remote = project.as_deref().and_then(checkout_id).is_some();
    let scope = project.clone().map(|project| Scope { provider, project });
    let heading = super::heading(Page::Providers, k).children(scope.clone().map(|scope| {
        super::sections::reset_button(
            "reset-provider-defaults",
            move |s| live_mut(s).app.reset_provider_options(&scope),
            k,
        )
        .label("Reset provider defaults")
        .help(format!(
            "Reset {} defaults\n{}",
            ui::provider_name(provider),
            provider_location(live(s))
        ))
    }));
    let mut context = row()
        .w_full()
        .min_h(28.)
        .center_y()
        .justify_between()
        .gap(8.)
        .child(super::scope::selector(s, k, layers));
    if available.len() > 1 {
        let names: Vec<String> = available
            .iter()
            .map(|&p| ui::provider_name(p).to_owned())
            .collect();
        let current = ui::provider_name(app.default_provider_for(project.as_deref()));
        let destination = project.clone();
        let providers_list = available.clone();
        let title = "Default for new sessions";
        let default_select =
            picker_field(s, "default-provider", &names, current, move |s, value| {
                if let Some(&chosen) = providers_list
                    .iter()
                    .find(|&&p| ui::provider_name(p) == value)
                {
                    live_mut(s)
                        .app
                        .set_default_provider_for(destination.as_deref(), chosen);
                }
            })
            .appearance(SelectAppearance::Inline)
            .label(title)
            .build(k, layers);
        context = context.flex_wrap().child(
            row()
                .center_y()
                .gap(6.)
                .key(row_key(title))
                .child(ui::caption(title, k))
                .child(default_select),
        );
    }
    if remote {
        let fill = if k.c.bg_base.a == 0.0 {
            k.alpha(k.c.surface_weak, if k.dark { 0.92 } else { 0.94 })
        } else {
            k.c.surface_base
        };
        context = context.fill(fill).sticky_top(0.);
    }
    let mut body = col().w_full().child(heading).child(context.mt(8.).mb(8.));
    let mut tabs = ui::segmented_track().label("Provider settings");
    // Keep setup and diagnostics accessible even for missing local CLIs.
    for &p in Provider::for_project(project.as_deref()) {
        let installed = available.contains(&p);
        tabs = tabs.child(
            ui::segment(ui::provider_name(p), p == provider, k)
                .on_press(move |s: &mut Workspace| {
                    live_mut(s).panels.diagnostics = None;
                    live_mut(s).panels.settings_provider = p;
                    live_mut(s).panels.settings_menu = None;
                    if installed {
                        refresh_choices(s, p);
                    }
                })
                .key(format!("settings-provider-{}", p.as_str())),
        );
    }
    let missing = !remote
        && app
            .services
            .installed_providers
            .as_ref()
            .is_some_and(|installed| !installed.contains(&provider));
    let Some(scope) = scope else {
        return body.child(tabs).child(if missing {
            setup(s, provider, k)
        } else {
            ui::empty("No project open", "", k)
        });
    };
    let choices = app.choices.get(&scope);
    let notice = app.notices.get(&scope);
    let show_setup = !remote && notice.map_or(missing, |error| missing_cli(error));
    let (status_label, status_color) = if notice.is_some() {
        ("Unavailable", k.c.danger.fg)
    } else if choices.is_some() {
        ("Available", k.c.success.fg)
    } else {
        ("Not connected", k.c.text_muted)
    };
    let mut actions = row().center_y().gap(6.);
    if !show_setup {
        actions = actions
            .child(ui::status_dot(status_color))
            .child(
                ui::caption(status_label, k)
                    .role("status")
                    .label(format!("{}: {status_label}", ui::provider_name(provider))),
            )
            .child(
                crate::quiet_button(&ui::REFRESH, "Refresh provider status")
                    .on_press(move |s: &mut Workspace| refresh_choices(s, provider))
                    .build(k)
                    .key("settings-provider-refresh"),
            );
    }
    body = body.child(
        row()
            .w_full()
            .flex_wrap()
            .gaps(4., 8.)
            .center_y()
            .justify_between()
            .child(tabs)
            .child(actions.child(super::diagnostics::control(s, &scope, k))),
    );
    if let Some(results) = super::diagnostics::results(s, &scope, k) {
        body = body.child(results);
    } else if !show_setup && let Some(error) = notice {
        body = body.child(
            ui::caption(error, k)
                .key("settings-provider-error")
                .w_full()
                .pt(12.)
                .color(k.c.danger.fg)
                .selectable(true)
                .role("alert"),
        );
    }
    if show_setup {
        body = body.child(setup(s, provider, k));
    }
    let options = app.provider_options(&scope).cloned().unwrap_or_default();
    let model = choices.and_then(|c| {
        c.models.iter().find(|m| {
            Some(m.id.as_str()) == options.model.as_deref().or(c.default_model.as_deref())
        })
    });
    let mut model_picker = Select::new::<&str>("settings-model", &[])
        .appearance(SelectAppearance::Field)
        .current(options.model.as_deref())
        .placeholder("Provider default")
        .label("Default model")
        .open(live(s).models.is_open_for_defaults())
        .on_toggle(move |s: &mut Workspace| crate::models::open(s, Some(provider)));
    if let Some(model) = model.filter(|_| options.model.is_some()) {
        model_picker = model_picker.display(&model.name);
    }
    let favorite = options.model.as_ref().map(|id| {
        let favorite = app.favorite_models(&scope).is_some_and(|f| f.contains(id));
        let favorite_scope = scope.clone();
        let id = id.clone();
        let (glyph, label) = if favorite {
            (&glyphs::STAR_FILLED, "Remove favourite")
        } else {
            (&glyphs::STAR, "Favourite model")
        };
        crate::quiet_button(glyph, label)
            .on_press(move |s: &mut Workspace| {
                live_mut(s).app.toggle_favorite_model(&favorite_scope, &id);
            })
            .build(k)
            .key("favorite-model")
    });
    let effort_scope = scope.clone();
    let effort = effort_field(
        s,
        "Default effort",
        model,
        options.effort.as_deref(),
        move |s, effort| {
            live_mut(s)
                .app
                .edit_provider_options(&effort_scope, |o| o.effort = effort);
        },
    )
    .label("Default reasoning effort")
    .build(k, layers);
    let model = model_picker.trigger(k);
    let mut defaults = Vec::new();
    if provider == Provider::OpenCode {
        if let Some(id) = checkout_id(&scope.project)
            && crate::remote::login::is_runner(crate::live::live(s), id)
        {
            defaults.push(setting_row(
                "ChatGPT sign-in on VM",
                "",
                crate::remote::login::settings_control(s, k, id),
                k,
            ));
        }
        let agent_scope = scope.clone();
        let mut agents = vec!["Provider default".into()];
        if let Some(choices) = choices {
            agents.extend(choices.agents.iter().map(|a| a.id.clone()));
        }
        let picker = picker_field(
            s,
            "Default agent",
            &agents,
            options.agent.as_deref().unwrap_or("Provider default"),
            move |s, value| {
                live_mut(s).app.edit_provider_options(&agent_scope, |o| {
                    o.agent = (value != "Provider default").then(|| value.into())
                });
            },
        )
        .option_label(|id| agent_option_label(id).into())
        .build(k, layers);
        defaults.push(
            model_row(
                field("Agent", picker, None, k),
                field("Model", model, favorite, k),
                Some(field("Reasoning effort", effort, None, k)),
            )
            .pt(14.)
            .pb(10.),
        );
    } else {
        if provider == Provider::Antigravity
            && let Some(modes) = choices.map(|c| &c.agents).filter(|m| !m.is_empty())
        {
            let mut labels = vec!["Provider default".to_owned()];
            labels.extend(modes.iter().map(|mode| mode.name.clone()));
            let current = modes
                .iter()
                .find(|m| Some(&m.id) == options.agent.as_ref())
                .map_or("Provider default", |m| m.name.as_str());
            let target = scope.clone();
            let modes = modes.clone();
            let mode = picker_field(s, "Default mode", &labels, current, move |s, label| {
                let id = modes.iter().find(|m| m.name == label).map(|m| m.id.clone());
                live_mut(s)
                    .app
                    .edit_provider_options(&target, |o| o.agent = id);
            })
            .build(k, layers);
            defaults.push(setting_row("Mode", "", mode, k));
        }
        defaults.push(setting_row(
            "Model",
            "",
            row()
                .center_y()
                .gap(6.)
                .children(favorite)
                .child(model.w(CONTROL_WIDTH)),
            k,
        ));
        defaults.push(setting_row("Reasoning effort", "", effort, k));
    }
    if provider == Provider::Codex && remote {
        let perm_scope = scope.clone();
        let labels: Vec<String> = CodexPermissions::ALL
            .iter()
            .map(|p| p.label().to_owned())
            .collect();
        let current = options.permissions.unwrap_or_default().label();
        defaults.push(setting_row(
            "Permissions",
            "Approval and sandbox policy for Codex",
            picker(
                s,
                k,
                layers,
                "Default remote permissions",
                &labels,
                current,
                move |s, value| {
                    if let Some(&permissions) =
                        CodexPermissions::ALL.iter().find(|p| p.label() == value)
                    {
                        live_mut(s).app.edit_provider_options(&perm_scope, |o| {
                            o.permissions = Some(permissions);
                        });
                    }
                },
            ),
            k,
        ));
    }
    let selected = app.focus_model(&scope);
    let target = scope.clone();
    let mut focus = Select::new::<&str>("settings-focus-model", &[])
        .appearance(SelectAppearance::Field)
        .current(selected)
        .placeholder("Provider titles")
        .label("Session titles and progress model")
        .open(live(s).models.is_open_for_focus())
        .on_toggle(move |s: &mut Workspace| crate::models::open_focus(s, target.clone()));
    if let Some(model) =
        choices.and_then(|c| c.models.iter().find(|m| Some(m.id.as_str()) == selected))
    {
        focus = focus.display(&model.name);
    }
    defaults.push(setting_row(
        "Session titles and progress",
        "",
        focus
            .trigger(k)
            .w(CONTROL_WIDTH)
            .help("Choosing a model sends recent messages for background updates and may incur usage charges"),
        k,
    ));
    body = body.child(
        group("Session defaults", defaults, k)
            .key(format!("settings-defaults-{}", provider.as_str()))
            .mt(16.),
    );
    if provider == Provider::OpenCode
        && let Some(choices) = choices
    {
        body = body.child(subagents(s, &scope, choices, k, layers));
    }
    body
}

fn field(title: &str, control: El, action: Option<El>, k: &Kit) -> El {
    col()
        .gap(4.0)
        .role("group")
        .label(title)
        .key(row_key(title))
        .child(
            row()
                .center_y()
                .h(24.0)
                .gap(4.0)
                .child(ui::caption(title, k))
                .children(action),
        )
        .child(model_control(control).w_full())
}

fn narrow_columns() -> bool {
    rune::memo::window_layout("settings-page").is_some_and(|r| r[2] <= 800.)
}

fn model_control(control: El) -> El {
    let control = control.h(34.);
    if narrow_columns() {
        control.px(6.).gap(4.)
    } else {
        control.px(10.)
    }
}

// Size the columns independently of picker padding and reserve the effort slot
// even when a subagent inherits its parent's model.
fn model_row(agent: El, model: El, effort: Option<El>) -> El {
    row()
        .w_full()
        .gap(if narrow_columns() { 8. } else { 12. })
        .center_y()
        .child(agent.grow(1.0).min_w(132.0))
        .child(model.w(CONTROL_WIDTH).shrink())
        .child(
            col()
                .grow(1.0)
                .min_w(124.0)
                .max_w(CONTROL_WIDTH)
                .children(effort.map(|e| e.w_full())),
        )
}

fn effort_field(
    s: &Workspace,
    key: &str,
    model: Option<&ProviderModelChoice>,
    saved: Option<&str>,
    change: impl Fn(&mut Workspace, Option<String>) + Clone + 'static,
) -> Select {
    let mut efforts = vec![MODEL_DEFAULT.to_owned()];
    if let Some(model) = model {
        efforts.extend(model.efforts.iter().map(|e| e.id.clone()));
    }
    if let Some(saved) = saved
        && !efforts.iter().any(|id| id == saved)
    {
        efforts.push(saved.to_owned());
    }
    let current = saved.unwrap_or(MODEL_DEFAULT);
    let field = picker_field(s, key, &efforts, current, move |s, value| {
        change(s, (value != MODEL_DEFAULT).then(|| value.to_owned()));
    })
    .option_label(provider_option_label);
    if let Some(choice) = model.and_then(|m| m.efforts.iter().find(|e| e.id == current)) {
        field.display(choice_label(choice))
    } else {
        field
    }
}

fn subagents(
    s: &Workspace,
    scope: &Scope,
    choices: &ProviderChoices,
    k: &Kit,
    layers: &mut Vec<El>,
) -> El {
    let heading = group_heading("Subagents", k)
        .label("Subagent models")
        .focusable(true)
        .focus_ring(1.0, 0.0, k.c.border_focus)
        .key("settings-subagent-models");
    let mut rows = Vec::new();
    let mut orchestrator = None;
    for subagent in &choices.subagents {
        if subagent.id == ORCHESTRATOR_AGENT_ID {
            orchestrator = Some(subagent);
            continue;
        }
        let name = agent_label(&subagent.name);
        let label = text(name)
            .font(crate::theme::row_title(k))
            .color(k.c.text_base)
            .help_when_truncated(name)
            .truncate();
        rows.push(subagent_row(s, scope, choices, subagent, label, k, layers));
    }

    // The preset owns a row even while disabled, so toggling it never moves
    // the other agents or replaces the focused switch.
    let enabled = orchestrator.is_some();
    let target = scope.clone();
    let toggle = Switch::new(enabled)
        .label("Orchestrator subagent")
        .hide_label()
        .on_toggle(move |s: &mut Workspace| {
            let l = live_mut(s);
            l.app.set_orchestrator_preset(target.clone(), !enabled);
            l.schedule();
        })
        .build(k)
        .help("Run parallel workers in one turn")
        .key("settings-orchestrator-switch");
    let label = row()
        .center_y()
        .gap(8.)
        .key(row_key("Orchestrator subagent"))
        .child(
            text("Orchestrator")
                .font(crate::theme::row_title(k))
                .color(k.c.text_base),
        )
        .child(toggle);
    rows.push(match orchestrator {
        Some(agent) => subagent_row(s, scope, choices, agent, label, k, layers),
        None => row()
            .key("settings-subagent-row-orchestrator")
            .center_y()
            .min_h(44.)
            .child(label),
    });
    col()
        .key("settings-subagents")
        .w_full()
        .mt(16.)
        .gap(6.)
        .child(heading)
        .child(group_rows(rows, k))
}

fn subagent_row(
    s: &Workspace,
    scope: &Scope,
    choices: &ProviderChoices,
    subagent: &SubagentChoice,
    label: El,
    k: &Kit,
    layers: &mut Vec<El>,
) -> El {
    let name = agent_label(&subagent.name);
    let model = subagent
        .model
        .as_deref()
        .and_then(|id| choices.models.iter().find(|m| m.id == id));
    let subagent_scope = scope.clone();
    let subagent_id = subagent.id.clone();
    let mut select = Select::new::<&str>(format!("settings-subagent-{}", subagent.id), &[])
        .current(subagent.model.as_deref())
        .placeholder("Inherit parent model")
        .label(format!("{name} subagent model"))
        .open(live(s).models.is_open_for_subagent(scope, &subagent.id))
        .on_toggle(move |s: &mut Workspace| {
            crate::models::open_subagent(s, subagent_scope.clone(), subagent_id.clone());
        });
    if let Some(model) = model {
        select = select.display(&model.name);
    }
    let effort = subagent.model.as_ref().and_then(|id| {
        if subagent.effort.is_none() && model.is_none_or(|m| m.efforts.is_empty()) {
            return None;
        }
        let scope = scope.clone();
        let agent = subagent.id.clone();
        let id = id.clone();
        Some(
            effort_field(
                s,
                &format!("settings-subagent-effort-{}", subagent.id),
                model,
                subagent.effort.as_deref(),
                move |s, effort| {
                    let l = live_mut(s);
                    l.app.set_subagent_model(
                        scope.clone(),
                        agent.clone(),
                        Some(id.clone()),
                        effort,
                    );
                    l.schedule();
                },
            )
            .appearance(SelectAppearance::Inline)
            .label(format!("{name} subagent effort"))
            .build(k, layers),
        )
    });
    model_row(
        label,
        model_control(select.trigger(k)),
        effort.map(model_control),
    )
    .min_h(44.)
    .key(format!("settings-subagent-row-{}", subagent.id))
    .role("group")
    .label(name)
}
