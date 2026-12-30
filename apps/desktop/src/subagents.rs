//! Named, session-linked tasks using the transcript's existing disclosure state.
mod detail;
mod drawer;
mod strip;
mod summary;
mod tabs;

pub use drawer::State;
pub(crate) use drawer::{active_counts, panel};
pub use strip::{composer_strip, transcript_rows};

use crate::{
    Workspace,
    live::{live, live_mut},
    panels::Screen,
    quiet_button, ui,
};
use caelum_core::application::{Entry, presentation::now};
use rune::{El, col, icon, row, text};
use rune_kit::{ButtonVariant, Kit, ScrollBar, glyphs};

pub fn view(s: &Workspace, k: &Kit, index: usize, entries: &[Entry]) -> Option<El> {
    if entries.len() > 1 {
        return Some(strip::batch_view(s, k, index, entries));
    }
    let entry = entries.first()?;
    let l = live(s);
    let current_now = l.subagents.displayed_at();
    let task = drawer::build_item(s, index, 0, 0, entry, current_now)?;
    l.subagents
        .show_timer(current_now, task.outcome, &task.timing);
    let agent = &task.agent;
    let row_id = l.app.sessions[index].transcript_id(entry);
    let disclosure = row_id.to_string();
    let expanded = l.expanded.contains(&(index, disclosure.clone()));
    let state = drawer::status_label(&task);
    let ink = drawer::status_color(&task, k);
    let header = disclosure_row(k)
        .child(
            text(&task.description)
                .font(k.ty.small_medium)
                .color(k.c.text_base)
                .help_when_truncated(&task.description)
                .truncate()
                .min_w(0.0)
                .grow(1.0),
        )
        .children(expanded.then(|| {
            let meta = match &task.model {
                Some(model) => format!("{agent} · {model}"),
                None => agent.clone(),
            };
            ui::caption(&meta, k)
                .help_when_truncated(&meta)
                .truncate()
                .max_w(140.0)
                .min_w(0.0)
        }))
        .child(ui::caption(state, k).color(ink))
        .children((!task.timing.is_empty()).then(|| ui::caption(&task.timing, k)))
        .child(ui::disclosure(expanded, k))
        .label(format!("{agent}: {}", task.description))
        .description(state);
    let mut heading = row().w_full().center_y().gap(4.0).child(disclosure_button(
        header,
        k,
        index,
        disclosure,
        expanded,
        Some(entry.id.clone()),
    ));
    if expanded && task.session_id.is_some() {
        let id = entry.id.clone();
        heading = heading.child(
            quiet_button(&ui::EXTERNAL, "Open session")
                .on_press(move |s: &mut Workspace, tx: &mut rune::Tx| {
                    open_child(s, index, index, &id, tx)
                })
                .build(k)
                .key(format!("subagent-open-{index}-{row_id}")),
        );
    }
    let content = col().w_full().gap(4.0).child(heading);
    if !expanded {
        return Some(content);
    }
    let mut details = col().w_full().gap(6.0).pl(27.0).pr(6.0);
    if !task.error.is_empty() && task.error != task.output {
        details = details.child(ui::caption(&task.error, k).color(k.c.danger.fg));
    }
    if let Some(preview) = child_preview(s, k, index, &task) {
        details = details.child(preview);
    }
    for (name, value) in [
        ("Result", task.output.as_ref()),
        ("Prompt", task.prompt.as_str()),
    ] {
        if !value.is_empty() {
            details = details.child(section(s, k, index, &entry.id, name, value));
        }
    }
    Some(content.child(details))
}

fn disclosure_row(k: &Kit) -> El {
    row()
        .grow(1.0)
        .min_w(0.0)
        .center_y()
        .gap(7.0)
        .py(7.0)
        .px(6.0)
        .radius(7.0)
        .child(
            icon(&ui::SUBAGENTS, 14.0)
                .color(k.c.icon_muted)
                .group_color(k.c.icon_base)
                .a11y_hidden(),
        )
}

fn disclosure_button(
    header: El,
    k: &Kit,
    index: usize,
    disclosure: String,
    expanded: bool,
    peek: Option<String>,
) -> El {
    let key = format!("subagent-{index}-{disclosure}");
    let escape = disclosure.clone();
    let anchor = key.clone();
    ui::inline_action(header, k)
        .expanded(expanded)
        .key(&key)
        .on_key(move |s: &mut Workspace, ev, tx| {
            if ev.key == rune::Key::Escape && live_mut(s).expanded.remove(&(index, escape.clone()))
            {
                tx.keep_on_screen(&anchor);
                return true;
            }
            false
        })
        .on_press(move |s: &mut Workspace, tx: &mut rune::Tx| {
            tx.keep_on_screen(&key);
            let l = live_mut(s);
            if !l.expanded.remove(&(index, disclosure.clone())) {
                l.expanded.insert((index, disclosure.clone()));
                if let Some(id) = &peek {
                    l.app.peek_subagent(index, id);
                    l.sync_editors();
                }
            }
        })
}

fn child_preview(s: &Workspace, k: &Kit, parent: usize, task: &drawer::RowItem) -> Option<El> {
    use caelum_core::application::presentation::{excerpt, latest_assistant_message};
    let l = live(s);
    let index = l
        .app
        .subagent_session(parent, task.session_id.as_deref()?)
        .filter(|i| *i != parent)?;
    let session = &l.app.sessions[index];
    if let Some(question) = crate::questions::preview(l, index) {
        return Some(
            col()
                .w_full()
                .gap(3.0)
                .child(ui::caption("Needs your input", k).color(k.c.warning.fg))
                .child(
                    text(question)
                        .font(k.ty.small)
                        .color(k.c.text_base)
                        .wrap_anywhere()
                        .max_lines(3),
                ),
        );
    }
    if let Some(snippet) = latest_assistant_message(&session.conversation.entries)
        && snippet != excerpt(&task.output)
        && snippet != excerpt(&task.prompt)
    {
        return Some(
            text(snippet)
                .font(k.ty.small)
                .color(k.c.text_base)
                .wrap_anywhere()
                .max_lines(3),
        );
    }
    if let Some(error) = &session.error {
        return Some(ui::caption(excerpt(error), k).color(k.c.danger.fg));
    }
    session
        .loading()
        .then(|| ui::caption("Loading messages…", k))
}

fn section(s: &Workspace, k: &Kit, index: usize, id: &str, name: &str, value: &str) -> El {
    let key = format!("subagent-{name}-{index}-{id}");
    let expanded_id = format!("{id}:subagent-{name}");
    let full = live(s).expanded.contains(&(index, expanded_id.clone()));
    let cutoff = value.char_indices().nth(12_000).map(|(i, _)| i);
    let preview = cutoff.filter(|_| !full).map_or(value, |end| &value[..end]);
    let copy = value.to_owned();
    let mut body = col()
        .w_full()
        .gap(4.0)
        .child(
            row()
                .w_full()
                .center_y()
                .child(ui::caption(name, k).grow(1.0))
                .child(
                    quiet_button(&glyphs::COPY, &format!("Copy {}", name.to_lowercase()))
                        .on_press(move |_: &mut Workspace, tx: &mut rune::Tx| tx.copy(copy.clone()))
                        .build(k)
                        .key(format!("{key}-copy")),
                ),
        )
        .child(
            col()
                .w_full()
                .max_h(220.0)
                .scroll(rune::ScrollSpec {
                    stick_bottom: false,
                })
                .child(
                    text(preview)
                        .font(k.ty.small)
                        .color(k.c.text_base)
                        .wrap_anywhere()
                        .selectable(true)
                        .w_full(),
                )
                .scroll_bar(k)
                .key(format!("{key}-scroll")),
        );
    if cutoff.is_some() {
        body = body.child(
            ui::Button::new(if full { "Show less" } else { "Show full text" })
                .variant(ButtonVariant::GhostMuted)
                .on_press_tx(move |s: &mut Workspace, tx| {
                    tx.keep_on_screen(format!("{key}-scroll"));
                    let expanded = &mut live_mut(s).expanded;
                    if !expanded.remove(&(index, expanded_id.clone())) {
                        expanded.insert((index, expanded_id.clone()));
                    }
                })
                .build(k)
                .self_start(),
        );
    }
    body
}

fn open_child(s: &mut Workspace, origin: usize, parent: usize, entry_id: &str, tx: &mut rune::Tx) {
    let l = live_mut(s);
    let Some(child) = l.app.peek_subagent(parent, entry_id) else {
        return;
    };
    l.sync_editors();
    l.subagents.return_to.insert(child, origin);
    show_in_pane(s, origin, child, tx);
}

fn show_in_pane(s: &mut Workspace, origin: usize, target: usize, tx: &mut rune::Tx) {
    use crate::split::{ActivePane, SecondaryPane, focus_pane};
    let l = live_mut(s);
    l.panels.set_overlay(None);
    l.panels.clear_routes();
    l.panels.screen = Screen::Conversation;
    let secondary = l
        .split
        .visible_secondary()
        .filter(|_| l.split.is_visible(l.window_width.get()));
    let pane = if l.app.selected == Some(target) {
        ActivePane::Primary
    } else if secondary == Some(&SecondaryPane::Session(target)) {
        ActivePane::Secondary
    } else if secondary == Some(&SecondaryPane::Session(origin)) {
        l.split
            .deck
            .retain(|p| p != &SecondaryPane::Session(target));
        l.split.deck[0] = SecondaryPane::Session(target);
        let position = l.reading_position(target);
        let key = format!("split-transcript-{target}");
        if position.offset[1] >= position.max[1] - 1.0 {
            tx.scroll_to_bottom_instant(key);
        } else {
            tx.scroll_to_instant(key, position.offset[0], position.offset[1]);
        }
        ActivePane::Secondary
    } else {
        l.split
            .deck
            .retain(|p| p != &SecondaryPane::Session(target));
        l.app.select(target);
        ActivePane::Primary
    };
    focus_pane(s, pane);
}

pub(crate) fn parent_target(s: &Workspace, index: usize) -> Option<usize> {
    let l = live(s);
    l.subagents
        .return_to
        .get(&index)
        .copied()
        .filter(|&i| {
            l.app
                .sessions
                .get(i)
                .is_some_and(|s| !s.archived() && !s.forgotten())
        })
        .or_else(|| l.app.subagent_parent(index))
}

pub(crate) fn parent_back_button(s: &Workspace, k: &Kit, index: usize) -> Option<El> {
    let parent = parent_target(s, index)?;
    let title = live(s).app.sessions[parent].title.trim();
    let help = if title.is_empty() {
        "Back to parent session".to_owned()
    } else {
        format!("Back to {title}")
    };
    Some(
        ui::Button::new("Back")
            .icon(&ui::BACK)
            .variant(ButtonVariant::GhostMuted)
            .on_press_tx(move |s: &mut Workspace, tx| {
                live_mut(s).subagents.return_to.remove(&index);
                show_in_pane(s, index, parent, tx);
            })
            .build(k)
            .h(26.0)
            .px(7.0)
            .self_center()
            .help(help)
            .key("subagent-parent"),
    )
}

pub fn parent(s: &Workspace, k: &Kit, index: usize) -> Option<El> {
    let l = live(s);
    if let Some(caelum_protocol::SessionOrigin::PullRequestCheck {
        project,
        pr_url,
        pr_number,
        check_name,
        ..
    }) = l.app.sessions.get(index).and_then(|s| s.origin.as_ref())
    {
        let project = project.clone();
        let pr_url = pr_url.clone();
        let pr_number = *pr_number;
        let check_name = check_name.clone();
        let parent_session = l.app.origin_parent_session(index);
        return Some(
            row()
                .w_full()
                .center_y()
                .gap(8.0)
                .key("ci-fix-origin-bar")
                .child(
                    ui::Button::new(format!("Back to PR #{pr_number}"))
                        .icon(&ui::BACK)
                        .variant(ButtonVariant::GhostMuted)
                        .on_press(move |s: &mut Workspace| {
                            crate::panels::open_review(s, project.clone(), pr_url.clone());
                        })
                        .build(k)
                        .key("ci-fix-back-pr"),
                )
                .children(parent_session.map(|parent| {
                    ui::Button::new("Back to parent session")
                        .variant(ButtonVariant::GhostMuted)
                        .on_press(move |s: &mut Workspace| live_mut(s).app.select(parent))
                        .build(k)
                        .help(&l.app.sessions[parent].title)
                        .key("ci-fix-back-parent")
                }))
                .child(ui::caption(format!("CI fix · {check_name}"), k).truncate()),
        );
    }
    None
}

pub(crate) fn scene(s: &mut Workspace, status: &str) {
    use caelum_core::application::{Conversation, Provider};
    use serde_json::json;

    let l = live_mut(s);
    let session = &mut l.app.sessions[0];
    session.scope.provider = Provider::OpenCode;
    session.remote_id = Some("ses_parent".into());
    session.conversation = Conversation::default();
    let start = now().saturating_sub(12_000);
    let mut messages = vec![
        json!({"id":"msg_prompt", "type":"user", "text":"Map the request flow and review the retry behaviour."}),
        json!({
        "id":"msg_tasks", "type":"assistant", "time":{"created":start,"completed":start+100}, "content":[
            {"id":"explore", "type":"tool", "name":"subagent", "time":{"created":start,"completed":start+100}, "state":{
                "status":"completed", "input":{"agent":"explore", "description":"Map request flow", "prompt":"Trace the request from the router to the persistence layer. Identify the owning modules and report the relevant entry points.", "background":true},
                "metadata":{"sessionID":"ses_explore", "status":"running"}, "content":[{"type":"text","text":"Started"}]}}
        ]}),
    ];
    let status = if status == "mixed" {
        let tasks = messages[1]["content"].as_array_mut().unwrap();
        for (i, description) in [
            "Check router retries",
            "Inspect persistence tests",
            "Review timeout handling",
            "Trace validation errors",
            "Check cancellation",
            "Review reconnect handling",
            "Inspect queue ownership while new requests arrive and the previous worker is still draining its pending retries",
        ]
        .into_iter()
        .enumerate()
        {
            let mut task = tasks[0].clone();
            task["id"] = json!(format!("review-{i}"));
            task["state"]["input"]["description"] = json!(description);
            task["state"]["metadata"]["sessionID"] = json!(format!("ses_review_{i}"));
            tasks.push(task);
        }
        "completed"
    } else {
        status
    };
    if !matches!(status, "running" | "peek") {
        messages.push(json!({"id":"msg_report", "type":"synthetic", "time":{"created":start+9000}, "description":"Map request flow",
            "metadata":{"source":"subagent", "childID":"ses_explore", "agent":"explore", "state":status},
            "text": if status == "error" { "The review could not finish: the service was unavailable." } else { "Requests enter through the router, pass through validation, and reach the persistence worker.\n\nThe session owns the request generation, so late replies cannot overwrite newer work." }}));
    }
    session
        .conversation
        .history(Provider::OpenCode, &messages, false);
    l.expanded.insert((0, "opencode-tool-explore".into()));
    if status == "peek" {
        let child = l.app.peek_subagent(0, "opencode-tool-explore").unwrap();
        l.app.sessions[child].conversation.entries.push(Entry::new(
            "child-reply".into(), caelum_core::application::EntryKind::Assistant,
            "I found where the retry timer is armed. I’m checking what happens after a manual disconnect.".into(), true));
        l.sync_editors();
    }
}

pub(crate) fn pane_scene(s: &mut Workspace) {
    use caelum_core::application::Provider;
    use serde_json::json;

    let l = live_mut(s);
    let parent = &mut l.app.sessions[0];
    parent.scope.provider = Provider::OpenCode;
    parent.remote_id = Some("ses_parent".into());
    parent.title = "Map the workspace".into();
    parent.conversation = Default::default();
    let start = now().saturating_sub(18_000);
    let earlier = start - 120_000;
    let prompt = "Find the desktop entry point and trace how a provider event reaches the conversation view. Start with the workspace manifest, then follow the imports from the desktop binary into the shared crates.

Identify which layer owns the session history, which layer renders messages, and where a new client would subscribe to changes. Check whether the CLI uses the same state.

Return a short guide with links to the relevant files. Keep the investigation read-only.";
    let report = "The desktop app lives in `apps/desktop`. It renders native views and sends editor actions to the shared workspace.

### From event to screen

- [main.rs](apps/desktop/src/main.rs) builds the window and lays out the conversation.
- [events.rs](apps/desktop/src/live/events.rs) applies provider updates to the active session.
- [transcript.rs](apps/desktop/src/live/transcript.rs) turns visible entries into messages and groups related tool calls.

**Session state** lives in `crates/caelum-core`. Both the desktop app and the CLI use it.";
    parent.conversation.history(Provider::OpenCode, &[
        json!({"id":"prompt", "type":"user", "text":"Find the desktop entry points and the checks to run before a change."}),
        json!({"id":"tasks","type":"assistant","time":{"created":earlier,"completed":start+13_000},"content":[
            {"id":"checks","type":"tool","name":"subagent","state":{
                "status":"completed","time":{"start":earlier,"end":earlier+5000},
                "input":{"agent":"explore","description":"Check the test workflow","model":"opencode/claude-sonnet-4-6","prompt":"Identify the checks used by CI."},
                "metadata":{"sessionID":"ses_checks"},
                "content":[{"type":"text","text":"<task_result>Run `make check` for lint and tests.\n\n### Workflow\n\n- See the [Makefile](Makefile) for the full check target.\n- Use `make previews` to review theme changes.</task_result>"}]}},
            {"id":"layout","type":"tool","name":"subagent","state":{
                "status":"completed","time":{"start":start,"end":start+13_000},
                "input":{"agent":"explore","description":"Repo layout recon","model":"openai/gpt-5.4","prompt":prompt},
                "metadata":{"sessionID":"ses_layout"},
                "content":[{"type":"text","text":report}]}}
        ]}),
    ], false);
    l.app.choices.insert(
        parent.scope.clone(),
        serde_json::from_value(json!({
            "agents": [], "models":[
                {"id":"openai/gpt-5.4","name":"GPT-5.4","efforts":[]},
                {"id":"opencode/claude-sonnet-4-6","name":"Claude Sonnet 4.6","efforts":[]}
            ]
        }))
        .unwrap(),
    );
    let child = l.app.peek_subagent(0, "opencode-tool-layout").unwrap();
    l.app.sessions[child].conversation.history(Provider::OpenCode, &[
        json!({"id":"delegation","type":"user","text":prompt}),
        json!({"id":"work","type":"assistant","time":{"created":start,"completed":start+13_000},"content":[
            {"id":"manifest","type":"tool","name":"read","state":{"status":"completed","input":{"filePath":"Cargo.toml"},"time":{"start":start,"end":start+500}}},
            {"id":"main","type":"tool","name":"read","state":{"status":"completed","input":{"filePath":"apps/desktop/src/main.rs"},"time":{"start":start+1000,"end":start+1800}}},
            {"id":"workspace","type":"tool","name":"grep","state":{"status":"completed","input":{"pattern":"struct Workspace"},"time":{"start":start+2000,"end":start+3400}}},
            {"id":"summary","type":"text","text":report}
        ]})
    ], false);
    l.sync_editors();
    drawer::open(s, 0);
}
