use super::{ModelTarget, Tab, Workspace, chat, eyebrow, live, live_mut};
use crate::{context::EditMenu, models, ui};
use caelum_core::application::swarm::{MAX_WORKERS, Model};
use rune::{El, ScrollSpec, TextStyle, col, el, row, text};
use rune_kit::{ButtonVariant, Kit, ScrollBar, glyphs};

pub(super) fn start(s: &mut Workspace) {
    let l = live_mut(s);
    let Some(i) = l.swarm.owner.filter(|i| l.app.selected == Some(*i)) else {
        return;
    };
    let (Ok(workers), Ok(writers)) = (
        l.swarm.count.text.trim().parse(),
        l.swarm.writers.text.trim().parse(),
    ) else {
        l.swarm.error = Some("Enter whole numbers for workers and writers.".into());
        return;
    };
    let mut setup = l.swarm.setup.clone();
    setup.workers = workers;
    setup.writers = writers;
    match l
        .app
        .start_remote_swarm(i, l.swarm.goal.text.clone(), setup)
    {
        Ok(()) => {
            l.swarm.creating = false;
            l.swarm.goal.focused = false;
            l.swarm.error = None;
            l.swarm.tab = Tab::Workers;
            l.swarm.selection.clear();
            l.swarm.filter = None;
            l.swarm.diff_loaded = false;
        }
        Err(e) => l.swarm.error = Some(e),
    }
}

fn set_team(s: &mut Workspace, workers: usize, writers: usize) {
    let st = &mut live_mut(s).swarm;
    let workers = workers.clamp(1, MAX_WORKERS);
    let writers = writers.min(workers);
    st.count.replace_text(workers.to_string());
    st.writers.replace_text(writers.to_string());
    st.balance_setup();
}

fn selected_model(l: &crate::live::Live, i: usize, target: ModelTarget) -> Model {
    match target {
        ModelTarget::Orchestrator => Model {
            id: l.app.sessions[i].options.model.clone(),
            effort: l.app.sessions[i].options.effort.clone(),
        },
        ModelTarget::Default => l.swarm.setup.default_model.clone(),
        ModelTarget::Explorers => l.swarm.setup.explorer_model.clone(),
        ModelTarget::Writers => l.swarm.setup.writer_model.clone(),
        ModelTarget::Selected => unreachable!(),
    }
}

fn model_row(s: &Workspace, i: usize, target: ModelTarget, title: &str, k: &Kit) -> El {
    let l = live(s);
    let selected = selected_model(l, i, target);
    let choice = l
        .app
        .choices
        .get(&super::pool::catalogue(l, i, target))
        .and_then(|c| {
            c.models
                .iter()
                .find(|m| Some(&m.id) == selected.id.as_ref())
        });
    let label = choice
        .map(|m| m.name.as_str())
        .or(selected.id.as_deref())
        .unwrap_or(match target {
            ModelTarget::Orchestrator => "Provider default",
            ModelTarget::Default => "Automatic",
            _ => "Swarm default",
        });
    let mut line = row()
        .w_full()
        .center_y()
        .gap(8.0)
        .child(
            text(title)
                .font(k.ty.ui_medium)
                .color(k.c.text_base)
                .grow(1.0)
                .min_w(0.0)
                .truncate(),
        )
        .child(
            ui::Button::new(label)
                .icon(&glyphs::CHEVRON_DOWN)
                .variant(ButtonVariant::Outline)
                .on_press(move |s: &mut Workspace| models::open_swarm(s, i, target))
                .build(k)
                .key(target.anchor())
                .h(28.0)
                .self_center(),
        );
    if let Some(m) = choice.filter(|m| !m.efforts.is_empty()) {
        let efforts: Vec<_> = std::iter::once(None)
            .chain(m.efforts.iter().map(|e| Some(e.id.clone())))
            .collect();
        line = line.child(
            ui::Button::new(selected.effort.as_deref().unwrap_or("Default"))
                .variant(ButtonVariant::GhostMuted)
                .on_press(move |s: &mut Workspace| {
                    let l = live_mut(s);
                    let current = if target == ModelTarget::Orchestrator {
                        &l.app.sessions[i].options.effort
                    } else {
                        match target {
                            ModelTarget::Default => &l.swarm.setup.default_model.effort,
                            ModelTarget::Explorers => &l.swarm.setup.explorer_model.effort,
                            _ => &l.swarm.setup.writer_model.effort,
                        }
                    };
                    let next = efforts
                        .iter()
                        .position(|e| e == current)
                        .map_or(0, |n| (n + 1) % efforts.len());
                    if target == ModelTarget::Orchestrator {
                        l.app.sessions[i].options.effort = efforts[next].clone();
                        l.app.options_changed(i);
                    } else {
                        let setup = &mut l.swarm.setup;
                        let model = match target {
                            ModelTarget::Default => &mut setup.default_model,
                            ModelTarget::Explorers => &mut setup.explorer_model,
                            _ => &mut setup.writer_model,
                        };
                        model.effort = efforts[next].clone();
                    }
                })
                .build(k)
                .h(27.0)
                .self_center()
                .help("Cycle supported effort levels"),
        );
    }
    line
}

fn stepper(
    label: &str,
    disabled: bool,
    help: &str,
    on_press: impl Fn(&mut Workspace) + 'static,
    k: &Kit,
) -> El {
    ui::Button::new(label)
        .variant(ButtonVariant::GhostMuted)
        .disabled(disabled)
        .on_press(on_press)
        .build(k)
        .size(26.0, 26.0)
        .px(0.0)
        .self_center()
        .help(help)
}

pub(super) fn view(s: &Workspace, i: usize, width: f32, k: &Kit) -> El {
    let l = live(s);
    let st = &l.swarm;
    let count = st.count.text.trim().parse::<usize>().ok();
    let writers = st.writers.text.trim().parse::<usize>().ok();
    let valid = count
        .zip(writers)
        .filter(|(c, w)| (1..=MAX_WORKERS).contains(c) && w <= c);
    let current_workers = count.unwrap_or(st.setup.workers).clamp(1, MAX_WORKERS);
    let current_writers = writers.unwrap_or(st.setup.writers).min(current_workers);
    let explorers = current_workers.saturating_sub(current_writers);
    let mut setup = st.setup.clone();
    setup.workers = count.unwrap_or(0);
    setup.writers = writers.unwrap_or(0);

    let blocker = if st.goal.text.trim().is_empty() {
        Some("Describe a shared goal to launch".to_owned())
    } else if valid.is_none() {
        Some(format!("Choose 1–{MAX_WORKERS} workers"))
    } else if !l.app.can_start_swarm(i) {
        Some("Wait for the lead session to finish its turn".to_owned())
    } else if setup.pool.is_empty() {
        Some("Select or provision a runner VM".to_owned())
    } else {
        setup.check_capacity().err()
    };

    let project_name = l
        .app
        .swarm_runner_source(i)
        .and_then(|p| {
            std::path::Path::new(&p)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
        })
        .unwrap_or_else(|| "Project".to_owned());

    let goal_input = rune::text_input(&st.goal, TextStyle::new(14.5, 400.0).lh(22.0))
        .label("Swarm goal")
        .placeholder(
            "Describe the goal for the swarm — the lead will split it into parallel assignments…",
            k.c.text_muted,
        )
        .color(k.c.text_base)
        .selection_color(k.selection())
        .px(4.0)
        .py(4.0)
        .h(96.0)
        .w_full()
        .edit_menu("swarm-goal", |s| Some(&mut live_mut(s).swarm.goal));

    let mut shapes = row().center_y().flex_wrap().gap(5.0);
    for (name, n, w) in [
        ("Explore · 4", 4, 0),
        ("Balanced · 8", 8, 2),
        ("Build · 12", 12, 4),
        ("Large · 16", 16, 4),
    ] {
        let active = count == Some(n) && writers == Some(w);
        shapes = shapes.child(
            ui::Button::new(name)
                .variant(if active {
                    ButtonVariant::Outline
                } else {
                    ButtonVariant::GhostMuted
                })
                .on_press(move |s: &mut Workspace| set_team(s, n, w))
                .build(k)
                .h(25.0)
                .px(8.0)
                .self_center()
                .help(format!("{n} workers ({} explorers, {w} writers)", n - w)),
        );
    }

    let launch = ui::Button::new("Launch swarm")
        .icon(&super::MARK)
        .variant(ButtonVariant::Contrast)
        .disabled(blocker.is_some())
        .on_press(start)
        .build(k)
        .h(32.0)
        .px(13.0)
        .self_center()
        .help(
            blocker
                .clone()
                .unwrap_or_else(|| "Launch swarm · ⌘↵".to_owned()),
        )
        .key("swarm-launch");

    let hero = ui::composer_surface(
        col()
            .w_full()
            .gap(10.0)
            .child(goal_input)
            .child(ui::divider(k))
            .child(
                row()
                    .w_full()
                    .flex_wrap()
                    .center_y()
                    .gap(8.0)
                    .child(shapes)
                    .child(el().grow(1.0))
                    .child(
                        ui::caption(blocker.as_deref().unwrap_or("Ready · ⌘↵"), k)
                            .color(if blocker.is_some() {
                                k.c.text_muted
                            } else {
                                k.c.success.fg
                            })
                            .truncate(),
                    )
                    .child(launch),
            ),
        k,
    );

    let count_input = ui::field(&st.count, "Total workers", "1–64", k)
        .w(54.0)
        .edit_menu("swarm-count", |s| Some(&mut live_mut(s).swarm.count));
    let writer_input = ui::field(&st.writers, "Writers", "0", k)
        .w(54.0)
        .edit_menu("swarm-writers", |s| Some(&mut live_mut(s).swarm.writers));

    let ratio_bar = row()
        .w_full()
        .h(5.0)
        .gap(2.0)
        .children((explorers > 0).then(|| {
            el().grow(explorers as f32)
                .min_w(0.0)
                .h(5.0)
                .radius(2.5)
                .fill(k.alpha(k.c.text_accent, 0.8))
        }))
        .children((current_writers > 0).then(|| {
            el().grow(current_writers as f32)
                .min_w(0.0)
                .h(5.0)
                .radius(2.5)
                .fill(k.alpha(k.c.success.fg, 0.85))
        }));

    let mut team_models = ui::card(k)
        .grow(1.0)
        .min_w(0.0)
        .gap(12.0)
        .child(
            row()
                .w_full()
                .center_y()
                .gap(8.0)
                .child(eyebrow("TEAM", k).grow(1.0))
                .child(ui::caption(
                    if current_writers == 0 {
                        format!("{explorers} explorers")
                    } else {
                        format!("{explorers} explorers · {current_writers} writers")
                    },
                    k,
                )),
        )
        .child(ratio_bar)
        .child(
            row()
                .w_full()
                .center_y()
                .gap(8.0)
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(1.0)
                        .child(
                            text("Total workers")
                                .font(k.ty.ui_medium)
                                .color(k.c.text_base),
                        )
                        .child(ui::caption("Parallel OpenCode agents", k)),
                )
                .child(
                    row()
                        .center_y()
                        .gap(3.0)
                        .child(stepper(
                            "−",
                            current_workers <= 1,
                            "Fewer workers",
                            move |s| {
                                set_team(s, current_workers.saturating_sub(1), current_writers)
                            },
                            k,
                        ))
                        .child(count_input)
                        .child(stepper(
                            "+",
                            current_workers >= MAX_WORKERS,
                            "More workers",
                            move |s| set_team(s, current_workers + 1, current_writers),
                            k,
                        )),
                ),
        )
        .child(
            row()
                .w_full()
                .center_y()
                .gap(8.0)
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(1.0)
                        .child(text("Writers").font(k.ty.ui_medium).color(k.c.text_base))
                        .child(ui::caption("Each gets an isolated Git worktree", k)),
                )
                .child(
                    row()
                        .center_y()
                        .gap(3.0)
                        .child(stepper(
                            "−",
                            current_writers == 0,
                            "Fewer writers",
                            move |s| {
                                set_team(s, current_workers, current_writers.saturating_sub(1))
                            },
                            k,
                        ))
                        .child(writer_input)
                        .child(stepper(
                            "+",
                            current_writers >= current_workers,
                            "More writers",
                            move |s| set_team(s, current_workers, current_writers + 1),
                            k,
                        )),
                ),
        )
        .child(super::concurrency_slider(
            st.setup.concurrency,
            false,
            "swarm-setup-concurrency",
            |s, n| live_mut(s).swarm.setup.concurrency = n,
            k,
        ))
        .child(ui::divider(k))
        .child(
            row()
                .w_full()
                .center_y()
                .gap(8.0)
                .child(eyebrow("MODELS", k).grow(1.0))
                .child(
                    ui::Button::new(if st.advanced {
                        "Hide role overrides"
                    } else {
                        "Override by role"
                    })
                    .variant(ButtonVariant::GhostMuted)
                    .on_press(|s: &mut Workspace| {
                        let st = &mut live_mut(s).swarm;
                        st.advanced = !st.advanced;
                    })
                    .build(k)
                    .h(24.0)
                    .px(6.0)
                    .self_center()
                    .key("swarm-roles"),
                ),
        )
        .child(model_row(
            s,
            i,
            ModelTarget::Orchestrator,
            "Orchestrator",
            k,
        ))
        .child(model_row(s, i, ModelTarget::Default, "Workers default", k));
    if st.advanced {
        team_models = team_models
            .child(model_row(s, i, ModelTarget::Explorers, "Explorers", k))
            .child(model_row(s, i, ModelTarget::Writers, "Writers", k));
    }

    let runners = super::pool::picker(s, i, &setup, k).grow(1.0).min_w(0.0);
    let config_grid = if width >= 760.0 {
        row().w_full().gap(12.0).child(team_models).child(runners)
    } else {
        col().w_full().gap(12.0).child(runners).child(team_models)
    };

    let heading = row()
        .w_full()
        .center_y()
        .gap(10.0)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(3.0)
                .child(
                    text("Start a swarm")
                        .font(TextStyle::new(24.0, 620.0))
                        .color(k.c.text_base),
                )
                .child(
                    ui::caption(
                        "One goal, split across parallel explorers and writers on remote Boat VMs.",
                        k,
                    )
                    .wrap(),
                ),
        )
        .child(
            row()
                .center_y()
                .gap(6.0)
                .px(9.0)
                .py(4.0)
                .radius(6.0)
                .fill(k.c.layer_01)
                .border(1.0, k.c.border_base)
                .child(rune::icon(&ui::FOLDER, 13.0).color(k.c.icon_muted))
                .child(
                    text(project_name)
                        .font(k.ty.small_medium)
                        .color(k.c.text_base),
                ),
        )
        .child(
            ui::Button::new("Cancel")
                .variant(ButtonVariant::GhostMuted)
                .on_press(chat)
                .build(k)
                .h(27.0)
                .self_center(),
        );

    let body = col()
        .w_full()
        .max_w(880.0)
        .gap(14.0)
        .child(heading)
        .child(hero)
        .children(
            st.error
                .as_ref()
                .map(|e| ui::notice("Couldn’t launch swarm", e, k)),
        )
        .child(config_grid);

    col()
        .key("swarm-setup")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(col().w_full().items_center().pb(12.0).child(body))
        .scroll_bar(k)
}
