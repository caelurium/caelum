//! One disclosure for consecutive work. Open steps stay separate virtual rows.
use crate::{Workspace, theme::Density, ui};
use caelum_core::application::{
    Entry, EntryKind,
    presentation::{self, Outcome},
};
use rune::{El, col, el, row, text};
use rune_kit::Kit;
use std::{fmt::Write, ops::Range};

pub(crate) enum Step {
    Thought,
    Read,
    Fetch,
    Tool,
}

impl Step {
    pub(crate) fn entry(entry: &Entry) -> Option<Self> {
        match entry.kind() {
            EntryKind::Reasoning => Some(Self::Thought),
            EntryKind::Tool if !entry.background() => {
                if presentation::command_action(entry).is_some() {
                    Some(Self::Read)
                } else {
                    Self::tool(&entry.name)
                }
            }
            _ => None,
        }
    }

    pub(crate) fn tool(name: &str) -> Option<Self> {
        if name.eq_ignore_ascii_case("subagent") || name.eq_ignore_ascii_case("background shell") {
            None
        } else if presentation::is_web_fetch(name) {
            Some(Self::Fetch)
        } else if name.eq_ignore_ascii_case("read")
            || name.eq_ignore_ascii_case("read_file")
            || name.eq_ignore_ascii_case("imageView")
        {
            Some(Self::Read)
        } else {
            Some(Self::Tool)
        }
    }
}

#[derive(Clone, Copy, Default, Hash)]
pub(crate) struct Counts {
    thoughts: usize,
    reads: usize,
    fetches: usize,
    tools: usize,
    failed: usize,
    pub running: Option<usize>,
}

/// Count each step on arrival; a retry does not erase a previous failed attempt.
pub(crate) fn runs<T>(
    rows: &[T],
    step: impl Fn(&T) -> Option<(Step, Outcome)>,
) -> impl Iterator<Item = (Range<usize>, Option<Counts>)> {
    let mut start = 0;
    std::iter::from_fn(move || {
        rows.get(start)?;
        let mut counts = Counts::default();
        for (kind, outcome) in rows[start..].iter().map_while(&step) {
            match outcome {
                Outcome::Running => counts.running = Some(start + counts.len()),
                Outcome::Failure => counts.failed += 1,
                _ => {}
            }
            match kind {
                Step::Thought => counts.thoughts += 1,
                Step::Read => counts.reads += 1,
                Step::Fetch => counts.fetches += 1,
                Step::Tool => counts.tools += 1,
            }
        }
        let range = start..start + counts.len().max(1);
        start = range.end;
        Some((range, (counts.len() >= 3).then_some(counts)))
    })
}

impl Counts {
    pub(crate) fn len(self) -> usize {
        self.thoughts + self.reads + self.fetches + self.tools
    }

    fn label(self) -> String {
        let mut label = String::new();
        for (n, one, many) in [
            (self.thoughts, "thought", "thoughts"),
            (self.reads, "read", "reads"),
            (self.fetches, "fetch", "fetches"),
            (self.tools, "tool call", "tool calls"),
        ] {
            if n == 0 {
                continue;
            }
            if !label.is_empty() {
                label.push_str(" · ");
            }
            write!(label, "{n} {}", if n == 1 { one } else { many }).unwrap();
        }
        label
    }
}

#[derive(Clone, Hash)]
pub(crate) struct Disclosure {
    pub key: String,
    pub counts: Counts,
    pub duration_ms: Option<u64>,
    // Individual details and earlier groups can both hold this group open.
    pub open_keys: Vec<String>,
}

pub(crate) struct Running {
    pub label: String,
    pub started_at: Option<u64>,
}

impl Disclosure {
    pub(crate) fn expanded(&self) -> bool {
        !self.open_keys.is_empty()
    }

    pub(crate) fn view(
        &self,
        k: &Kit,
        padding: f32,
        density: Density,
        running: Option<Running>,
        anchor: String,
        toggle: impl Fn(&mut Workspace, &Self) + 'static,
    ) -> El {
        let open = self.expanded();
        let label = self.counts.label();
        let failed =
            (!open && self.counts.failed > 0).then(|| format!("{} failed", self.counts.failed));
        let action = if open { "Hide" } else { "Show" };
        let mut description = String::new();
        if let Some(failed) = &failed {
            write!(description, "{failed} · ").unwrap();
        }
        let active = running.is_some();
        let status = if let Some(running) = running {
            let time = running.started_at.map(|start| {
                let ms = presentation::now().saturating_sub(start);
                if ms < 60_000 {
                    format!("{}s", ms / 1000)
                } else {
                    presentation::duration(ms)
                }
            });
            description.push_str(&running.label);
            if let Some(time) = &time {
                write!(description, " · {time}").unwrap();
            }
            description.push_str(" · ");
            let status = row()
                .center_y()
                .justify_end()
                .gap(8.)
                .min_w(56.)
                .grow(1.)
                .child(
                    ui::caption(&running.label, k)
                        .key("running-step")
                        .min_w(0.)
                        .shrink()
                        .truncate()
                        .help_when_truncated(&running.label),
                )
                .children(time.map(|value| ui::metadata(value, k).key("running-time")));
            Some(status)
        } else if let Some(ms) = self.duration_ms {
            let time = presentation::duration(ms);
            write!(description, "Worked for {time} · ").unwrap();
            Some(ui::metadata(time, k))
        } else {
            None
        };
        write!(description, "{action} {} steps", self.counts.len()).unwrap();
        let counts = text(&label)
            .font(k.ty.small_medium)
            .color(k.c.text_muted)
            .group_color(k.c.text_base)
            .min_w(0.)
            .truncate()
            .help_when_truncated(&label);
        let group = self.clone();
        let button = ui::inline_action(
            row()
                .w_full()
                .center_y()
                .gap(8.)
                .px(6.)
                .h(density.tool_height)
                .radius(k.radius.md)
                .child(ui::disclosure(open, k).size(18., 18.).mx(-3.))
                .child(if active {
                    counts.shrink()
                } else {
                    counts.grow(1.)
                })
                .children(
                    failed.map(|label| text(label).font(k.ty.small_medium).color(k.c.danger.fg)),
                )
                .children(status),
            k,
        )
        .key(&anchor)
        .label(label)
        .description(description)
        .expanded(open)
        .on_press(move |s: &mut Workspace, tx: &mut rune::Tx| {
            // Keep the reader at the disclosure when a running step finishes
            // and its output pushes the end of the transcript out of view.
            if active && !open {
                tx.release_stick_bottom(&anchor);
            }
            tx.keep_on_screen(&anchor);
            toggle(s, &group);
        });
        col()
            .w_full()
            .px(padding)
            .py(density.folded_py)
            .child(button)
    }
}

/// Only the step being opened should glide. The disclosure and its siblings
/// keep their virtual row identities and the transcript's normal scroll anchor.
pub(crate) fn step(body: El, density: Density, reduced: bool) -> El {
    let body = body.py(density.folded_py);
    if reduced {
        body.instant_changes()
    } else {
        body.fold_glide(rune::Spring::new(0.14, 0.))
            .fold_feather(0.)
    }
}

/// Continue the guide under the disclosure across independently measured rows.
pub(crate) fn nested(body: El, padding: f32, k: &Kit) -> El {
    body.pl(padding + 20.).child(
        el().w(1.)
            .fill(k.c.border_weak)
            .pin(Some(padding + 12.), Some(0.), None, Some(0.))
            .a11y_hidden(),
    )
}
