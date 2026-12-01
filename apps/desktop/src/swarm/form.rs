use super::{ModelTarget, State, Tab, Workspace, chat, eyebrow, live, live_mut};
use crate::{context::EditMenu, models, ui};
use caelum_core::application::swarm::{MAX_WORKERS, Model};
use rune::{El, ScrollSpec, TextStyle, col, row, text};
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

fn role_model(state: &State, target: ModelTarget) -> &Model {
    match target {
        ModelTarget::Default => &state.setup.default_model,
        ModelTarget::Explorers => &state.setup.explorer_model,
        ModelTarget::Writers => &state.setup.writer_model,
        ModelTarget::Selected => unreachable!(),
    }
}

fn model_row(s: &Workspace, i: usize, target: ModelTarget, title: &str, k: &Kit) -> El {
    let l = live(s);
    let selected = role_model(&l.swarm, target);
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
        .unwrap_or(if target == ModelTarget::Default {
            "Automatic"
        } else {
            "Swarm default"
        });
    let mut line = row()
        .w_full()
        .center_y()
        .gap(8.0)
        .child(
            text(title)
                .font(k.ty.ui_medium)
                .color(k.c.text_base)
                .grow(1.0),
        )
        .child(
            ui::Button::new(label)
                .icon(&glyphs::CHEVRON_DOWN)
                .variant(ButtonVariant::Outline)
                .on_press(move |s: &mut Workspace| models::open_swarm(s, i, target))
                .build(k)
                .key(target.anchor())
                .h(29.0)
                .self_center(),
        );
    if let Some(m) = choice.filter(|m| !m.efforts.is_empty()) {
        let efforts: Vec<_> = std::iter::once(None)
            .chain(m.efforts.iter().map(|e| Some(e.id.clone())))
            .collect();
        line = line.child(
            ui::Button::new(selected.effort.as_deref().unwrap_or("Default effort"))
                .variant(ButtonVariant::GhostMuted)
                .on_press(move |s: &mut Workspace| {
                    let setup = &mut live_mut(s).swarm.setup;
                    let model = match target {
                        ModelTarget::Default => &mut setup.default_model,
                        ModelTarget::Explorers => &mut setup.explorer_model,
                        _ => &mut setup.writer_model,
                    };
                    let next = efforts
                        .iter()
                        .position(|e| *e == model.effort)
                        .map_or(0, |n| (n + 1) % efforts.len());
                    model.effort = efforts[next].clone();
                })
                .build(k)
                .h(28.0)
                .self_center()
                .help("Cycle supported effort levels"),
        );
    }
    line
}

pub(super) fn view(s: &Workspace, i: usize, k: &Kit) -> El {
    let l = live(s);
    let st = &l.swarm;
    let count = st.count.text.trim().parse::<usize>().ok();
    let writers = st.writers.text.trim().parse::<usize>().ok();
    let valid = count
        .zip(writers)
        .filter(|(c, w)| (1..=MAX_WORKERS).contains(c) && w <= c);
    let count_input = ui::field(&st.count, "Total workers", "1–64", k)
        .w(72.0)
        .edit_menu("swarm-count", |s| Some(&mut live_mut(s).swarm.count));
    let writer_input = ui::field(&st.writers, "Writers", "0", k)
        .w(72.0)
        .edit_menu("swarm-writers", |s| Some(&mut live_mut(s).swarm.writers));
    let goal = rune::text_input(&st.goal, k.ty.ui)
        .label("Swarm goal")
        .placeholder(
            "What should the workers accomplish together?",
            k.c.text_muted,
        )
        .color(k.c.text_base)
        .selection_color(k.selection())
        .padding(12.0)
        .h(80.0)
        .w_full()
        .radius(7.0)
        .fill(k.c.bg_base)
        .border(
            1.0,
            if st.goal.focused {
                k.c.border_focus
            } else {
                k.c.border_base
            },
        )
        .edit_menu("swarm-goal", |s| Some(&mut live_mut(s).swarm.goal));
    let mut settings = ui::card(k)
        .gap(12.0)
        .child(eyebrow("WORKER MODELS", k))
        .child(model_row(s, i, ModelTarget::Default, "Swarm default", k))
        .child(
            ui::caption(
                "Automatic uses each runner’s agent profile and remote model default.",
                k,
            )
            .wrap(),
        )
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
            .h(25.0)
            .px(3.0)
            .key("swarm-roles"),
        );
    if st.advanced {
        settings = settings
            .child(ui::divider(k))
            .child(model_row(s, i, ModelTarget::Explorers, "Explorers", k))
            .child(model_row(s, i, ModelTarget::Writers, "Writers", k));
    }
    let team = ui::card(k)
        .gap(11.0)
        .child(eyebrow("TEAM", k))
        .child(
            row()
                .w_full()
                .center_y()
                .gap(10.0)
                .child(
                    text("Total workers")
                        .font(k.ty.ui_medium)
                        .color(k.c.text_base),
                )
                .child(count_input)
                .child(
                    text("Writers")
                        .font(k.ty.ui_medium)
                        .color(k.c.text_base)
                        .ml(12.0),
                )
                .child(writer_input),
        )
        .child(
            ui::caption(
                valid.map_or_else(
                    || format!("Choose 1–{MAX_WORKERS} workers and no more writers than workers."),
                    |(c, w)| {
                        format!(
                            "{} read-only explorers · {w} writers with individual Git worktrees",
                            c - w
                        )
                    },
                ),
                k,
            )
            .wrap(),
        );
    let mut setup = st.setup.clone();
    setup.workers = count.unwrap_or(0);
    setup.writers = writers.unwrap_or(0);
    let blocker = if st.goal.text.trim().is_empty() {
        Some("Enter a shared goal first.".to_owned())
    } else if valid.is_none() {
        Some(format!(
            "Choose 1–{MAX_WORKERS} workers and no more writers than workers."
        ))
    } else if !l.app.can_start_swarm(i) {
        Some("Wait for the lead session to finish its current turn.".to_owned())
    } else if setup.pool.is_empty() {
        Some("Select or provision at least one remote runner VM.".to_owned())
    } else {
        setup.check_capacity().err()
    };
    let button = ui::Button::new("Launch swarm")
        .icon(&super::MARK)
        .variant(ButtonVariant::Contrast)
        .disabled(blocker.is_some())
        .on_press(start)
        .build(k)
        .help(blocker.unwrap_or_else(|| "Launch swarm · ⌘↵".to_owned()))
        .key("swarm-launch");
    let body = col()
        .w_full()
        .max_w(760.0)
        .gap(14.0)
        .child(
            text("Start a swarm")
                .font(TextStyle::new(25.0, 610.0))
                .color(k.c.text_base),
        )
        .child(
            ui::caption(
                "Give the lead one goal. It assigns each OpenCode worker a distinct task.",
                k,
            )
            .wrap(),
        )
        .child(ui::card(k).child(eyebrow("SHARED GOAL", k)).child(goal))
        .child(team)
        .child(super::pool::picker(s, i, &setup, k))
        .child(settings)
        .children(
            st.error
                .as_ref()
                .map(|e| ui::notice("Couldn’t launch swarm", e, k)),
        )
        .child(
            row().gap(8.0).child(button).child(
                ui::Button::new("Cancel")
                    .variant(ButtonVariant::GhostMuted)
                    .on_press(chat)
                    .build(k),
            ),
        );
    col()
        .key("swarm-setup")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(body)
        .scroll_bar(k)
}
