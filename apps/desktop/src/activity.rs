//! Session activity indicators and transcript work rows.
use crate::{Workspace, live::live, panels, ui};
use caelum_core::application::presentation::{Activity, ActivityKind, activity};
use rune::{El, icon, row, text};
use rune_kit::Kit;
use std::collections::HashSet;

mod background;
mod compaction;
mod detail;
pub(crate) mod group;
mod invocation;
mod output;
mod patch;
mod tool;

pub(crate) use background::background;
pub use compaction::compaction;
pub(crate) use detail::{fetch_markdown, fetch_url};
pub(crate) use output::{output_font, output_rail};
pub use tool::tool;

type RowKey = (usize, String);

fn toggle(set: &mut HashSet<RowKey>, key: &RowKey) {
    if !set.remove(key) {
        set.insert(key.clone());
    }
}

pub fn session_activity(s: &Workspace, index: usize) -> Option<Activity> {
    let app = &live(s).app;
    let session = &app.sessions[index];
    let activity = activity(session, app.needs_input(session));
    if !session.submitting()
        && !session.disconnected
        && activity
            .as_ref()
            .is_none_or(|a| matches!(a.kind, ActivityKind::Working | ActivityKind::Background))
        && let Some((waiting, running)) = crate::subagents::active_counts(s, index)
        && session.conversation.foreground_entry().is_none()
    {
        let noun = if waiting + running == 1 {
            "subagent"
        } else {
            "subagents"
        };
        let label = if waiting == 0 {
            format!("{running} {noun} running")
        } else if running == 0 {
            format!("{waiting} {noun} waiting")
        } else {
            format!("{waiting} waiting · {running} running")
        };
        Some(Activity {
            kind: if waiting == 0 {
                ActivityKind::Background
            } else {
                ActivityKind::Input
            },
            compact: None,
            label,
        })
    } else if activity.is_none()
        && !session.background_tasks.is_empty()
        && session.shell_controls_available()
    {
        let count = session.background_tasks.len();
        Some(Activity {
            kind: ActivityKind::Background,
            compact: Some("Background"),
            label: if count == 1 {
                let task = &session.background_tasks[0];
                let state = if task.running { "Running" } else { "Scheduled" };
                format!("{state} · {}", task.name)
            } else {
                format!("{count} background tasks")
            },
        })
    } else {
        activity
    }
}

pub fn indicator(activity: &Activity, agent: Option<&str>, k: &Kit) -> El {
    let waiting = matches!(
        activity.kind,
        ActivityKind::Input | ActivityKind::Background
    );
    let color = ui::activity_color(activity, k);
    row()
        .key("session-activity")
        .role("status")
        .label(&activity.label)
        .min_w(0.0)
        .min_h(24.0)
        .gap(6.0)
        .center_y()
        .help(format!(
            "{} · {}",
            agent.map_or("Agent", crate::select::agent_label),
            activity.label
        ))
        .child(if activity.kind == ActivityKind::Thinking {
            icon(&ui::BRAIN, 14.0).color(color)
        } else if !waiting {
            ui::busy_icon(&ui::MATRIX, 12.0, k).a11y_hidden()
        } else {
            rune::el()
                .size(5.0, 5.0)
                .radius(2.5)
                .fill(color)
                .a11y_hidden()
        })
        .child(if waiting {
            text(&activity.label)
                .font(k.ty.small_medium)
                .color(color)
                .truncate()
                .min_w(0.0)
        } else {
            ui::busy_text(&activity.label, k.ty.small_medium, k)
                .min_w(0.0)
                .clip_rounded(0.0)
        })
}

pub fn context(s: &Workspace, k: &Kit, index: usize, wide: bool) -> El {
    panels::context_meter(s, k, index, wide, false)
}
