//! A tool row has one disclosure for its body. Patch previews fold independently
//! from command details, and may be waiting for a native document to arrive.
use super::{detail, detail::Part, invocation::Invocation, output, patch, toggle};
use crate::{
    Workspace,
    live::{live, live_mut},
    panels, quiet_button, theme, ui,
};
use caelum_core::application::{
    Entry, EntryKind,
    presentation::{Outcome, ToolResult, entry_text, now},
};
use rune::{El, col, icon, row, text};
use rune_kit::{ButtonVariant, Kit};
use std::rc::Rc;

pub(super) struct Row<'a> {
    pub entry: &'a Entry,
    pub invocation: Rc<Invocation>,
    pub result: ToolResult<'a>,
    expanded: bool,
}

pub fn tool(
    s: &Workspace,
    k: &Kit,
    reduced: bool,
    index: usize,
    entries: &[Entry],
    prefix: &str,
    density: theme::Density,
) -> El {
    let entry = &entries[0];
    if entry.name == "subagent"
        && entry.kind() == EntryKind::Tool
        && let Some(view) = crate::subagents::view(s, k, index, entries)
    {
        return view;
    }
    let live = live(s);
    let session = &live.app.sessions[index];
    let invocation = Invocation::for_entry(index, session.transcript_id(entry), entry);
    let tool = Row {
        entry,
        expanded: live.expanded.contains(&invocation.owner),
        result: invocation.call.result(entry, now()),
        invocation,
    };
    let owner = &tool.invocation.owner;
    let row_id = &owner.1;
    let call = &tool.invocation.call;
    let patch = !call.patch.is_empty();
    let preview = patch && !live.collapsed_patches.contains(owner);
    let diff = if patch {
        live.patches.get(owner).map(|p| &p.diff)
    } else {
        None
    };
    let count = diff.map_or(call.paths.len().max(1), |d| d.files().len());
    let mut content = col()
        .w_full()
        .gap(density.tool_gap)
        .child(tool.heading(k, density, preview, count));
    if tool.expanded {
        if let Some(fetch) = &call.fetch {
            content = content.child(
                detail::fetch_url(s, k, fetch, format!("copy-fetch-url-{index}-{row_id}")).pl(27.),
            );
        } else if !call.details.is_empty() {
            content = content.child(ui::caption(call.details.join(" · "), k).pl(27.0));
        }
    } else if tool.result.outcome == Outcome::Running
        && matches!(call.name.as_str(), "Run" | "Code")
        && !tool.result.output.is_empty()
    {
        content = content.child(output::recent(&tool.result.output, k));
    }
    if patch {
        content = patch::append(content, s, k, tool.invocation.clone(), diff, preview);
    }
    if !tool.expanded {
        return content;
    }
    if tool.narrative() {
        return content.child(
            crate::diagrams::transcript(s, k, prefix, index, row_id, entry_text(entry))
                .selectable(true)
                .streaming(!entry.complete() && session.working())
                .reveal(if reduced { 0.0 } else { 0.12 })
                .render(&theme::thought(k))
                .key(format!("reasoning-md-{index}-{row_id}"))
                .pl(27.0),
        );
    }
    if tool.files() && call.paths.len() > 1 {
        let mut paths = row().gap(6.0);
        for (i, path) in call.paths.iter().enumerate() {
            let invocation = tool.invocation.clone();
            paths = paths.child(
                ui::Button::new(path)
                    .variant(ButtonVariant::GhostMuted)
                    .on_press_tx(move |s: &mut Workspace, tx| {
                        panels::open_link(s, index, &invocation.call.paths[i], tx)
                    })
                    .build(k),
            );
        }
        content = content.child(col().w_full().pl(27.0).scroll_x().child(paths.self_start()));
    }
    for part in [Part::Command, Part::Arguments, Part::Error, Part::Output] {
        content = content.children(output::section(s, k, &tool, part));
    }
    content
}

impl Row<'_> {
    fn narrative(&self) -> bool {
        self.entry.kind() == EntryKind::Reasoning || self.entry.name == "plan"
    }

    fn files(&self) -> bool {
        // A search scope can be a directory. It isn't a file result to open.
        let call = &self.invocation.call;
        call.patch.is_empty() && call.name != "Search" && !call.paths.is_empty()
    }

    fn has_details(&self) -> bool {
        let call = &self.invocation.call;
        call.command.is_some()
            || call.fetch.is_some()
            || !Part::Arguments.value(call, &self.result).is_empty()
            || !self.result.output.is_empty()
            || !self.result.error.is_empty()
            || !call.details.is_empty()
            || self.files()
            || (self.narrative() && !call.summary.is_empty())
    }

    fn summary(&self, k: &Kit, count: usize) -> El {
        let call = &self.invocation.call;
        if !call.patch.is_empty() {
            // Only the file count needs a path tooltip, not the gap before the timing.
            return row().child(
                ui::caption(
                    format!("{count} file{}", if count == 1 { "" } else { "s" }),
                    k,
                )
                .truncate()
                .min_w(0.)
                .help(&call.summary),
            );
        }
        if self.expanded && call.fetch.is_some() {
            return ui::caption(call.details.join(" · "), k).truncate();
        }
        if self.expanded && self.narrative() {
            return rune::el();
        }
        let font = if matches!(call.name.as_str(), "Run" | "Code" | "Read") {
            k.ty.small.mono()
        } else {
            k.ty.small
        };
        text(&call.summary)
            .font(font)
            .color(k.c.text_muted)
            .help_when_truncated(&call.summary)
            .truncate()
    }

    fn heading(&self, k: &Kit, density: theme::Density, preview: bool, count: usize) -> El {
        let index = self.invocation.owner.0;
        let row_id = &self.invocation.owner.1;
        let call = &self.invocation.call;
        let patch = !call.patch.is_empty();
        let open = if patch { preview } else { self.expanded };
        let details = self.has_details();
        let can_expand = patch || details;
        let open_file = self.expanded && self.files() && call.paths.len() == 1;
        let header = row()
            .w_full()
            .gap(7.0)
            .center_y()
            .child(
                icon(detail::glyph(&call.name), 14.0)
                    .color(k.c.icon_muted)
                    .group_color(k.c.icon_base)
                    .key(&self.invocation.icon),
            )
            .child(if self.result.outcome == Outcome::Running {
                ui::busy_text(detail::running_label(&call.name), k.ty.small_medium, k)
            } else {
                text(&call.name)
                    .font(k.ty.small_medium)
                    .color(k.c.text_base)
            })
            .child(self.summary(k, count).grow(1.0).min_w(0.0));
        // Keep timing, status and disclosure aligned with adjacent trailing actions.
        let header = detail::status(header, &self.result, k)
            .children(can_expand.then(|| ui::disclosure(open, k).size(16., 16.)))
            .h(density.tool_height)
            .pl(6.)
            .pr(if open_file || (patch && details) {
                6.
            } else {
                34.
            })
            .radius(k.radius.md)
            .grow(1.0)
            .min_w(0.0)
            .label(format!("{} {}", call.name, call.summary))
            .key(&self.invocation.header);
        let header = if can_expand {
            ui::inline_action(header, k)
                .expanded(open)
                .on_press(disclose(self.invocation.clone(), patch))
        } else {
            header.role("group")
        };
        let mut heading = row().w_full().center_y().gap(4.0).child(header);
        if open_file {
            let invocation = self.invocation.clone();
            heading = heading.child(
                quiet_button(&ui::EXTERNAL, "Open file")
                    .on_press(move |s: &mut Workspace, tx: &mut rune::Tx| {
                        panels::open_link(s, index, &invocation.call.paths[0], tx)
                    })
                    .build(k)
                    .help(&call.paths[0])
                    .key(format!("open-tool-file-{index}-{row_id}")),
            );
        }
        if patch && details {
            heading = heading.child(
                quiet_button(
                    &ui::MORE,
                    if self.expanded {
                        "Hide tool details"
                    } else {
                        "Show tool details"
                    },
                )
                .on_press(disclose(self.invocation.clone(), false))
                .build(k)
                .key(format!("tool-details-{index}-{row_id}")),
            );
        }
        heading
    }
}

fn disclose(invocation: Rc<Invocation>, patch: bool) -> impl Fn(&mut Workspace, &mut rune::Tx) {
    move |s, tx| {
        tx.keep_on_screen(invocation.header.as_ref());
        let live = live_mut(s);
        let set = if patch {
            &mut live.collapsed_patches
        } else {
            &mut live.expanded
        };
        toggle(set, &invocation.owner);
    }
}
