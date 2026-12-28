use crate::{
    Workspace,
    live::{live, live_mut},
    theme, ui,
};
use caelum_core::{
    application::presentation::{Outcome, is_web_fetch},
    remote::{Line, ToolLoad, ToolOutput, ToolState},
};
use rune::{El, ScrollSpec, col, icon, row, text};
use rune_kit::{Kit, ScrollBar, glyphs};

pub(super) fn tool_status(state: ToolState) -> (Outcome, &'static str) {
    match state {
        ToolState::Running => (Outcome::Running, "Running"),
        ToolState::Complete => (Outcome::Success, "Completed"),
        ToolState::Failed => (Outcome::Failure, "Failed"),
        ToolState::Reported => (Outcome::Neutral, "Tool call"),
    }
}

pub(super) fn tool(
    s: &Workspace,
    k: &Kit,
    id: &str,
    owner: &str,
    line: &Line,
    state: ToolState,
    following: bool,
) -> El {
    let key = line.key.as_deref().unwrap_or("");
    let panel = live(s)
        .app
        .remote
        .tool
        .as_ref()
        .filter(|p| p.owns(id, owner, key));
    let state = match panel.map(|p| &p.load) {
        Some(ToolLoad::Ready(body))
            if matches!(body.state, ToolState::Complete | ToolState::Failed) =>
        {
            body.state
        }
        _ => state,
    };
    let (outcome, label) = if state == ToolState::Running && !following {
        (Outcome::Neutral, "Last seen running")
    } else {
        tool_status(state)
    };
    let fetch = is_web_fetch(&line.text);
    let name = if fetch { "Fetch" } else { &line.text };
    let glyph = match name.to_ascii_lowercase().as_str() {
        "fetch" => &ui::EXTERNAL,
        "bash" | "shell" | "exec_command" | "commandexecution" => &ui::TERMINAL,
        "execute" => &ui::CODE,
        "read" | "read_file" => &ui::FILE,
        "edit" | "write" | "apply_patch" => &ui::EDIT,
        "grep" | "glob" | "search" => &glyphs::SEARCH,
        _ => &ui::TOOL,
    };
    let detail = line.tool_detail.as_deref().unwrap_or("");
    let density = theme::density(live(s).app.preferences.density);
    let mut header = row()
        .w_full()
        .center_y()
        .gap(7.)
        .px(6.)
        .h(density.tool_height)
        .radius(k.radius.md)
        .label(format!("{name} · {label}"))
        .child(
            icon(glyph, 14.)
                .color(k.c.icon_muted)
                .group_color(k.c.icon_base),
        )
        .child(if outcome == Outcome::Running {
            ui::busy_text(if fetch { "Fetching" } else { name }, k.ty.small_medium, k)
        } else {
            text(name).font(k.ty.small_medium).color(k.c.text_base)
        })
        .child(
            ui::caption(detail, k)
                .help_when_truncated(detail)
                .truncate()
                .min_w(0.)
                .grow(1.),
        );
    header = match outcome {
        Outcome::Success => header.child(ui::status_dot(k.c.success.fg)),
        Outcome::Running if fetch => header,
        _ => header
            .child(ui::caption(label, k))
            .child(ui::outcome(outcome, k)),
    };
    if key.is_empty() || line.tool_source.is_none() {
        return header
            .role("group")
            .help("Only the summary is available for this saved call.");
    }
    let copy_key = format!("copy-vm-tool-{owner}-{key}");
    let (id, owner, line_key) = (id.to_owned(), owner.to_owned(), key.to_owned());
    let element = format!("vm-tool-{owner}-{key}");
    header = ui::inline_action(
        header.child(ui::disclosure(panel.is_some(), k).size(16., 16.)),
        k,
    )
    .expanded(panel.is_some())
    .key(&element)
    .on_press(move |s: &mut Workspace, tx: &mut rune::Tx| {
        tx.keep_on_screen(&element);
        live_mut(s).app.toggle_vm_tool(&id, &owner, &line_key);
    });
    col()
        .w_full()
        .gap(density.tool_gap)
        .child(header)
        .children(panel.map(|p| {
            match &p.load {
                ToolLoad::Loading(_) => ui::caption("Loading tool details…", k)
                    .pl(27.)
                    .role("status"),
                ToolLoad::Failed(e) => ui::caption(format!("{e} Close and reopen to retry."), k)
                    .color(k.c.danger.fg)
                    .wrap()
                    .pl(27.),
                ToolLoad::Ready(body) => details(s, body, k, following, &copy_key),
            }
        }))
}

fn details(s: &Workspace, body: &ToolOutput, k: &Kit, following: bool, copy_key: &str) -> El {
    let mut content = col()
        .w_full()
        .pl(27.)
        .gap(theme::density(live(s).app.preferences.density).tool_gap);
    if let Some(fetch) = &body.fetch {
        content = content.child(crate::activity::fetch_url(
            s,
            k,
            fetch,
            format!("{copy_key}-url"),
        ));
    }
    if !body.command.is_empty() {
        content = content.child(ui::caption("Command", k)).child(
            col()
                .w_full()
                .max_h(100.)
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .child(
                    text(&body.command)
                        .font(crate::activity::output_font(k))
                        .color(k.c.text_base)
                        .wrap_anywhere()
                        .selectable(true)
                        .w_full(),
                )
                .scroll_bar(k),
        );
    }
    if body.output.is_empty() {
        let message = if following && body.state == ToolState::Running {
            "Waiting for tool result…"
        } else {
            "No text output reported."
        };
        content = content.child(ui::caption(message, k));
    } else {
        let error = body.state == ToolState::Failed;
        let copy = body.output.clone();
        let feedback_key = copy_key.to_owned();
        let output = if !error && body.fetch.as_ref().is_some_and(|f| f.markdown) {
            crate::activity::fetch_markdown(k, &body.output)
        } else {
            text(&body.output)
                .font(crate::activity::output_font(k))
                .color(k.c.text_base)
                .wrap_anywhere()
                .selectable(true)
        };
        content = content
            .child(
                row()
                    .w_full()
                    .center_y()
                    .child(ui::caption(if error { "Error" } else { "Output" }, k).grow(1.))
                    .child(
                        crate::copy_feedback::button(s, copy_key, "Copy displayed output")
                            .on_press(move |s: &mut Workspace, tx: &mut rune::Tx| {
                                crate::copy_feedback::text(
                                    s,
                                    tx,
                                    feedback_key.clone(),
                                    copy.clone(),
                                );
                            })
                            .build(k)
                            .key(copy_key),
                    ),
            )
            .child(crate::activity::output_rail(
                col()
                    .w_full()
                    .max_h(220.)
                    .scroll(ScrollSpec {
                        stick_bottom: false,
                    })
                    .child(output.w_full())
                    .scroll_bar(k),
                if error {
                    k.c.danger.fg
                } else {
                    k.c.border_muted
                },
            ));
    }
    content.children(body.clipped.then(|| ui::caption("Preview truncated", k)))
}

pub(super) fn summary(
    s: &Workspace,
    k: &Kit,
    id: &str,
    owner: &str,
    line: &Line,
    line_index: usize,
    following: bool,
) -> El {
    let label = if line.partial && following {
        "Thinking…"
    } else if line.text.is_empty() {
        "Reasoning activity"
    } else {
        "Reasoning summary"
    };
    let key = line.key.as_deref().unwrap_or("");
    let density = theme::density(live(s).app.preferences.density);
    let open = live(s)
        .remote
        .editors
        .get(owner)
        .and_then(|e| e.summary.as_deref())
        == Some(key);
    let mut header = row()
        .w_full()
        .gap(7.)
        .center_y()
        .px(6.)
        .h(density.tool_height)
        .radius(k.radius.md)
        .label(label)
        .child(
            icon(&ui::BRAIN, 14.)
                .color(k.c.icon_muted)
                .group_color(k.c.icon_base),
        )
        .child(if line.partial && following {
            ui::busy_text(label, k.ty.small_medium, k)
        } else {
            text(label).font(k.ty.small_medium).color(k.c.text_base)
        });
    if line.text.is_empty() || key.is_empty() {
        return header.role("group");
    }
    header = header
        .child(
            ui::caption(
                if open {
                    ""
                } else {
                    line.text.lines().next().unwrap_or("")
                },
                k,
            )
            .min_w(0.)
            .grow(1.)
            .truncate(),
        )
        .child(ui::disclosure(open, k).size(16., 16.));
    let element = format!("vm-summary-{owner}-{key}");
    let (checkout, thread, key) = (id.to_owned(), owner.to_owned(), key.to_owned());
    let header = ui::inline_action(header, k)
        .expanded(open)
        .key(&element)
        .on_press(move |s: &mut Workspace, tx: &mut rune::Tx| {
            let l = live_mut(s);
            if l.app.remote.saved.selected.as_ref() == Some(&checkout)
                && l.app.remote.saved.checkouts[&checkout]
                    .thread
                    .editor_key(&checkout)
                    == thread
                && let Some(editor) = l.remote.editors.get_mut(&thread)
            {
                editor.summary = (editor.summary.as_ref() != Some(&key)).then(|| key.clone());
                tx.keep_on_screen(&element);
            }
        });
    col()
        .w_full()
        .gap(density.tool_gap)
        .child(header)
        .children(open.then(|| {
            crate::diagrams::markdown(
                s,
                k,
                super::line_owner(id, owner, line, line_index),
                &line.text,
            )
            .selectable(true)
            .render(&theme::thought(k))
            .pl(27.)
        }))
}
