use super::{Workspace, live_mut};
use crate::{theme, ui};
use caelum_core::application::swarm::{Role, Run};
use rune::{El, ScrollSpec, col, row};
use rune_kit::{Kit, Markdown, ScrollBar};

pub(crate) struct Report {
    title: &'static str,
    description: &'static str,
    text: String,
}

impl Report {
    pub(crate) fn reader(&self, k: &Kit) -> (&str, &str, El) {
        let body = col()
            .key("swarm-report-scroll")
            .role("region")
            .label(self.title)
            .w_full()
            .shrink()
            .min_h(0.0)
            .scroll(ScrollSpec {
                stick_bottom: false,
            })
            .child(
                Markdown::new(&self.text)
                    .selectable(true)
                    .render(&theme::markdown(k))
                    .w_full()
                    .pr(12.0),
            )
            .scroll_bar(k);
        (self.title, self.description, body)
    }
}

fn note(run: &Run, stage: Role) -> Option<&str> {
    match stage {
        Role::Explore => &run.explorer_confirmation,
        Role::Write => &run.writer_confirmation,
    }
    .as_deref()
    .map(str::trim)
    .filter(|body| !body.is_empty())
}

pub(super) fn orchestrator(s: &Workspace, lead: usize, run: &Run, k: &Kit) -> El {
    let mut links = Vec::new();
    for (stage, key, title, description) in [
        (
            Role::Explore,
            "swarm-writer-brief",
            "Brief for writers",
            "The orchestrator uses the explorers’ findings to tell the writers what to work on.",
        ),
        (
            Role::Write,
            "swarm-writer-review",
            "Review of writer changes",
            "The orchestrator summarized the writers’ reports, including what changed and what still needs attention.",
        ),
    ] {
        if note(run, stage).is_none() {
            continue;
        }
        links.push(
            ui::Button::new(title)
                .icon(&ui::FILE)
                .on_press(move |s: &mut Workspace| {
                    let l = live_mut(s);
                    if let Some(body) = l.app.sessions[lead]
                        .swarm
                        .run
                        .as_deref()
                        .and_then(|r| note(r, stage))
                    {
                        l.panels.open_swarm_report(Report {
                            title,
                            description,
                            text: body.to_owned(),
                        });
                    }
                })
                .build(k)
                .key(key)
                .h(28.0)
                .label(format!("Read: {title}"))
                .help(description),
        );
    }
    col()
        .key("swarm-orchestrator")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(8.0)
        .children((!links.is_empty()).then(|| {
            row()
                .w_full()
                .center_y()
                .flex_wrap()
                .gap(6.0)
                .child(ui::caption("From the orchestrator", k))
                .children(links)
        }))
        .child(crate::live::transcript_for(s, k, lead, true, 4.0, true))
}
