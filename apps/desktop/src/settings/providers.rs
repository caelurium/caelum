use super::{picker, setting_row, settings_project, settings_provider};
use crate::{
    Workspace,
    live::{live, live_mut},
    select::Select,
    ui::{self, Button},
};
use caelum_core::application::{CodexPermissions, Provider, Scope};
use rune::{El, col, row, text};
use rune_kit::{ButtonVariant, Kit, SelectAppearance};

fn refresh_choices(s: &mut Workspace, provider: Provider) {
    if let Some(project) = settings_project(s) {
        live_mut(s)
            .app
            .refresh_choices_for(Scope { project, provider });
    }
}

pub(super) fn providers(s: &Workspace, k: &Kit, layers: &mut Vec<El>) -> El {
    let app = &live(s).app;
    let project = settings_project(s);
    let provider = settings_provider(s);
    let available = app.selectable_providers(project.as_deref());
    let mut body = col().w_full().child(super::heading("Providers", "", k));
    if available.len() > 1 {
        let names: Vec<String> = available
            .iter()
            .map(|&p| ui::provider_name(p).to_owned())
            .collect();
        let current = ui::provider_name(app.default_provider_for(project.as_deref()));
        let destination = project.clone();
        let providers_list = available.clone();
        let default_select = picker(
            s,
            k,
            layers,
            "default-provider",
            &names,
            current,
            move |s, value| {
                if let Some(&chosen) = providers_list
                    .iter()
                    .find(|&&p| ui::provider_name(p) == value)
                {
                    live_mut(s)
                        .app
                        .set_default_provider_for(destination.as_deref(), chosen);
                }
            },
        );
        body = body
            .child(setting_row(
                "Default for new sessions",
                "",
                row().justify_end().child(default_select),
                k,
            ))
            .child(ui::divider(k));
    }
    let mut tabs = ui::segmented_track().label("Provider settings");
    for &p in &available {
        tabs = tabs.child(
            ui::segment(ui::provider_name(p), p == provider, k)
                .on_press(move |s: &mut Workspace| {
                    live_mut(s).panels.settings_provider = p;
                    live_mut(s).panels.settings_menu = None;
                    refresh_choices(s, p);
                })
                .key(format!("settings-provider-{}", p.as_str())),
        );
    }
    let Some(project) = &project else {
        return body.child(tabs.py(10.0)).child(ui::empty(
            "No project open",
            "Open a project to discover available models and agents.",
            k,
        ));
    };
    let scope = Scope {
        provider,
        project: project.clone(),
    };
    let choices = app.choices.get(&scope);
    let (status_label, status_color) = if app.notices.contains_key(&scope) {
        ("Unavailable", k.c.danger.fg)
    } else if choices.is_some() {
        ("Available", k.c.success.fg)
    } else {
        ("Not connected", k.c.text_muted)
    };
    let status_pill = row()
        .center_y()
        .gap(5.0)
        .px(7.0)
        .py(2.0)
        .radius(5.0)
        .fill(k.alpha(status_color, 0.12))
        .child(
            rune::el()
                .size(6.0, 6.0)
                .radius(3.0)
                .fill(status_color)
                .a11y_hidden(),
        )
        .child(text(status_label).font(k.ty.small).color(status_color));
    let mut panel = col().w_full().gap(8.0).child(
        row()
            .w_full()
            .gap(8.0)
            .center_y()
            .child(tabs)
            .child(rune::el().grow(1.0))
            .child(status_pill)
            .child(
                crate::quiet_button(&ui::REFRESH, "Refresh provider status")
                    .on_press(move |s: &mut Workspace| refresh_choices(s, provider))
                    .build(k)
                    .key("settings-provider-refresh"),
            ),
    );
    if let Some(error) = app.notices.get(&scope) {
        panel = panel.child(
            col()
                .w_full()
                .gap(4.0)
                .px(12.0)
                .py(10.0)
                .radius(8.0)
                .fill(k.c.danger.bg)
                .role("alert")
                .child(
                    text("Connection unavailable")
                        .font(k.ty.ui_medium)
                        .color(k.c.danger.fg),
                )
                .child(ui::caption(error, k).wrap().selectable(true)),
        );
    }
    let options = app.provider_options(&scope).cloned().unwrap_or_default();
    let model = choices.and_then(|c| {
        c.models.iter().find(|m| {
            Some(m.id.as_str()) == options.model.as_deref().or(c.default_model.as_deref())
        })
    });
    let mut model_picker = Select::new::<&str>("settings-model", &[])
        .appearance(SelectAppearance::Field)
        .width(232.0)
        .current(options.model.as_deref())
        .placeholder("Provider default")
        .label("Default model")
        .open(live(s).models.is_open_for_defaults())
        .on_toggle(move |s: &mut Workspace| crate::models::open(s, Some(provider)));
    if let Some(model) = model.filter(|_| options.model.is_some()) {
        model_picker = model_picker.display(&model.name);
    }
    panel = panel.child(setting_row("Model", "", model_picker.trigger(k), k));
    let mut efforts = vec!["Model default".into()];
    if let Some(model) = model {
        efforts.extend(model.efforts.iter().map(|e| e.id.clone()));
    }
    if let Some(saved) = &options.effort
        && !efforts.contains(saved)
    {
        efforts.push(saved.clone());
    }
    let effort_scope = scope.clone();
    panel = panel.child(setting_row(
        "Reasoning effort",
        "",
        picker(
            s,
            k,
            layers,
            "Default effort",
            &efforts,
            options.effort.as_deref().unwrap_or("Model default"),
            move |s, value| {
                live_mut(s).app.edit_provider_options(&effort_scope, |o| {
                    o.effort = (value != "Model default").then(|| value.into())
                });
            },
        ),
        k,
    ));
    if provider == Provider::Codex
        && caelum_core::remote::native::checkout_id(&scope.project).is_some()
    {
        let perm_scope = scope.clone();
        let labels: Vec<String> = CodexPermissions::ALL
            .iter()
            .map(|p| p.label().to_owned())
            .collect();
        let current = options.permissions.unwrap_or_default().label();
        panel = panel.child(setting_row(
            "Permissions",
            "Approval and sandbox policy for Codex in this VM",
            picker(
                s,
                k,
                layers,
                "Default VM permissions",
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
    if provider == Provider::OpenCode {
        if let Some(checkout) = destination.filter(|checkout| checkout.opencode_runner)
            && let Some(id) = caelum_core::remote::native::checkout_id(&scope.project)
        {
            let detail = format!(
                "Use the OpenCode service on {}. This computer's login is unchanged.",
                checkout.title()
            );
            panel = panel.child(ui::divider(k)).child(setting_row(
                "ChatGPT sign-in on VM",
                &detail,
                crate::remote::login::settings_control(s, k, id),
                k,
            ));
        }
        let agent_scope = scope.clone();
        let mut agents = vec!["Provider default".into()];
        if let Some(choices) = choices {
            agents.extend(choices.agents.iter().map(|a| a.id.clone()));
        }
        panel = panel.child(setting_row(
            "Agent",
            "",
            picker(
                s,
                k,
                layers,
                "Default agent",
                &agents,
                options.agent.as_deref().unwrap_or("Provider default"),
                move |s, value| {
                    live_mut(s).app.edit_provider_options(&agent_scope, |o| {
                        o.agent = (value != "Provider default").then(|| value.into())
                    });
                },
            ),
            k,
        ));
        if let Some(choices) = choices.filter(|c| !c.subagents.is_empty()) {
            let orchestrator_enabled = choices
                .subagents
                .iter()
                .any(|a| a.id == caelum_core::opencode::ORCHESTRATOR_AGENT_ID);
            let off_scope = scope.clone();
            let on_scope = scope.clone();
            let orchestrator_toggle = ui::segmented_track()
                .child(
                    ui::segment("Off", !orchestrator_enabled, k)
                        .on_press(move |s: &mut Workspace| {
                            let l = live_mut(s);
                            l.app.set_orchestrator_preset(off_scope.clone(), false);
                            l.schedule();
                        })
                        .grow(1.0)
                        .key("settings-orchestrator-off"),
                )
                .child(
                    ui::segment("On", orchestrator_enabled, k)
                        .on_press(move |s: &mut Workspace| {
                            let l = live_mut(s);
                            l.app.set_orchestrator_preset(on_scope.clone(), true);
                            l.schedule();
                        })
                        .grow(1.0)
                        .key("settings-orchestrator-on"),
                );
            panel = panel
                .child(ui::divider(k))
                .child(
                    col()
                        .w_full()
                        .gap(2.0)
                        .child(
                            text("Subagent models")
                                .font(k.ty.ui_medium)
                                .color(k.c.text_base),
                        )
                        .child(ui::caption(
                            "Route OpenCode subagents to a separate model (saved in OpenCode config).",
                            k,
                        )),
                )
                .child(setting_row(
                    "Orchestrator subagent",
                    "Fans out parallel workers in one turn so the main session gets one wake-up.",
                    orchestrator_toggle,
                    k,
                ));
            for subagent in &choices.subagents {
                let subagent_scope = scope.clone();
                let subagent_id = subagent.id.clone();
                let chosen_model = subagent
                    .model
                    .as_deref()
                    .and_then(|id| choices.models.iter().find(|m| m.id == id));
                let mut efforts = vec!["Model default".into()];
                if let Some(model) = chosen_model {
                    efforts.extend(model.efforts.iter().map(|e| e.id.clone()));
                }
                if let Some(saved) = &subagent.effort
                    && !efforts.contains(saved)
                {
                    efforts.push(saved.clone());
                }
                let has_effort = subagent.model.is_some() && efforts.len() > 1;
                let mut select =
                    Select::new::<&str>(format!("settings-subagent-{}", subagent.id), &[])
                        .appearance(SelectAppearance::Field)
                        .width(232.0)
                        .current(subagent.model.as_deref())
                        .placeholder("Inherit parent model")
                        .label(format!("{} subagent model", subagent.name))
                        .open(live(s).models.is_open_for_subagent(&scope, &subagent.id))
                        .on_toggle(move |s: &mut Workspace| {
                            crate::models::open_subagent(
                                s,
                                subagent_scope.clone(),
                                subagent_id.clone(),
                            );
                        });
                if let Some(model) = chosen_model {
                    select = select.display(&model.name);
                }
                panel = panel.child(setting_row(&subagent.name, "", select.trigger(k), k));
                if has_effort {
                    let effort_scope = scope.clone();
                    let effort_agent = subagent.id.clone();
                    let effort_model = subagent.model.clone().unwrap_or_default();
                    let effort_key = format!("settings-subagent-effort-{}", subagent.id);
                    panel = panel.child(setting_row(
                        &format!("{} effort", subagent.name),
                        "",
                        picker(
                            s,
                            k,
                            layers,
                            &effort_key,
                            &efforts,
                            subagent.effort.as_deref().unwrap_or("Model default"),
                            move |s, value| {
                                let l = live_mut(s);
                                l.app.set_subagent_model(
                                    effort_scope.clone(),
                                    effort_agent.clone(),
                                    Some(effort_model.clone()),
                                    (value != "Model default").then(|| value.to_owned()),
                                );
                                l.schedule();
                            },
                        ),
                        k,
                    ));
                }
            }
        }
    }
    let mut actions = row().w_full().flex_wrap().gap(6.0).justify_end();
    if let Some(model) = &options.model {
        let id = model.clone();
        let favorite = app
            .favorite_models(&scope)
            .is_some_and(|f| f.contains(model));
        let favorite_scope = scope.clone();
        actions = actions.child(
            Button::new(if favorite {
                "★ Remove favourite"
            } else {
                "☆ Favourite model"
            })
            .variant(ButtonVariant::GhostMuted)
            .on_press(move |s: &mut Workspace| {
                live_mut(s).app.toggle_favorite_model(&favorite_scope, &id);
            })
            .build(k),
        );
    }
    panel = panel.child(ui::divider(k)).child(
        actions.child(
            Button::new("Reset provider defaults")
                .variant(ButtonVariant::GhostMuted)
                .on_press(move |s: &mut Workspace| {
                    live_mut(s).app.reset_provider_options(&scope);
                })
                .build(k),
        ),
    );
    body.child(
        col()
            .w_full()
            .gap(8.0)
            .pt(12.0)
            .child(
                text("Model & agent configuration")
                    .font(k.ty.ui_medium)
                    .color(k.c.text_base),
            )
            .child(panel),
    )
}
