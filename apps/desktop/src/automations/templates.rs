//! One set of starters for the first visit and the editor's template menu.
use rune::{El, col, row, text};
use rune_kit::Kit;

use super::{
    controls,
    form::{Editor, PolicyChoice, TriggerKind},
};
use crate::{Workspace, live::live_mut, ui};

pub(super) struct Template {
    pub name: &'static str,
    prompt: &'static str,
    trigger: TriggerKind,
    argument: &'static str,
    policy: PolicyChoice,
}

pub(super) const ALL: [Template; 7] = [
    Template {
        name: "Custom",
        prompt: "",
        trigger: TriggerKind::Manual,
        argument: "",
        policy: PolicyChoice::ReadOnly,
    },
    Template {
        name: "Morning briefing",
        prompt: "Summarize recent commits, outstanding reviews and failing checks. Prioritize what needs attention.",
        trigger: TriggerKind::Cron,
        argument: "0 9 * * 1-5",
        policy: PolicyChoice::ReadOnly,
    },
    Template {
        name: "Fix failing CI",
        prompt: "Investigate the failed check in {{event}}. Fix the cause and run focused tests.",
        trigger: TriggerKind::CheckFailure,
        argument: "",
        policy: PolicyChoice::WorktreeWrite,
    },
    Template {
        name: "Address review comments",
        prompt: "Review {{event}} and make the necessary changes. Summarize the changes and any open questions.",
        trigger: TriggerKind::ReviewComment,
        argument: "",
        policy: PolicyChoice::WorktreeWrite,
    },
    Template {
        name: "Triage issues",
        prompt: "Triage {{event}}. Identify likely causes, related code and next steps.",
        trigger: TriggerKind::IssueLabeled,
        argument: "needs-triage",
        policy: PolicyChoice::ReadOnly,
    },
    Template {
        name: "Dependency audit",
        prompt: "Review dependency updates and known security advisories. Summarize actionable findings.",
        trigger: TriggerKind::Cron,
        argument: "0 8 * * 1",
        policy: PolicyChoice::ReadOnly,
    },
    Template {
        name: "Update documentation",
        prompt: "Check recent changes for outdated examples and update the documentation.",
        trigger: TriggerKind::Cron,
        argument: "0 9 * * 5",
        policy: PolicyChoice::WorktreeWrite,
    },
];

impl Template {
    pub fn apply(&self, editor: &mut Editor) {
        editor.template = self.name;
        editor
            .name
            .replace_text(if self.trigger == TriggerKind::Manual {
                ""
            } else {
                self.name
            });
        editor.prompt.replace_text(self.prompt);
        editor.trigger = self.trigger;
        editor.policy = self.policy;
        editor.schedule = super::schedule::Schedule::new(if self.trigger == TriggerKind::Cron {
            self.argument
        } else {
            super::schedule::DEFAULT
        });
        editor
            .label
            .replace_text(if self.trigger == TriggerKind::IssueLabeled {
                self.argument
            } else {
                ""
            });
    }

    fn summary(&self) -> String {
        match self.trigger {
            TriggerKind::Cron => super::schedule::description(self.argument)
                .unwrap_or_else(|| self.argument.to_owned()),
            TriggerKind::IssueLabeled => format!("Issue label · {}", self.argument),
            _ => self.trigger.label().to_owned(),
        }
    }
}

pub(super) fn starters(compact: bool, k: &Kit) -> El {
    let groups = if compact { col() } else { row() };
    groups.w_full().gap(16.).pt(16.).children(
        [("Scheduled templates", true), ("GitHub templates", false)].map(|(label, scheduled)| {
            let group = ui::group(label, starters_for(scheduled, k), k);
            if compact { group } else { group.w(0.).grow(1.) }
        }),
    )
}

fn starters_for(scheduled: bool, k: &Kit) -> impl Iterator<Item = El> {
    ALL.iter()
        .enumerate()
        .skip(1)
        .filter(move |(_, t)| (t.trigger == TriggerKind::Cron) == scheduled)
        .map(move |(index, template)| {
            let trigger = template.summary();
            let key = format!("automation-starter-{index}");
            k.interactive(
                row()
                    .w_full()
                    .center_y()
                    .gap(10.)
                    .px(4.)
                    .py(8.)
                    .radius(7.)
                    .hover_group()
                    .child(
                        col()
                            .grow(1.)
                            .min_w(0.)
                            .gap(3.)
                            .child(
                                text(template.name)
                                    .font(k.ty.ui_medium)
                                    .color(k.c.text_base)
                                    .truncate(),
                            )
                            .child(ui::caption(&trigger, k).truncate()),
                    )
                    .child(ui::caption(template.policy.label(), k))
                    .child(controls::disclosure(false, k)),
            )
            .key(&key)
            .role("button")
            .focusable(true)
            .press_on_return()
            .focus_ring(1.5, -1.5, k.c.border_focus)
            .label(template.name)
            .description(format!("{trigger} · {}", template.policy.label()))
            .on_press(move |s: &mut Workspace| {
                super::new(s);
                if let Some(editor) = &mut live_mut(s).automations.editor {
                    template.apply(editor);
                    editor.return_to = key.clone();
                }
            })
        })
}
