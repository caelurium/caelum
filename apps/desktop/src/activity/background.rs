use crate::{
    Workspace,
    live::{Live, live_mut},
    ui,
};
use caelum_core::opencode::BackgroundTask;
use chrono::{DateTime, Local};
use rune::{El, col, row, text};
use rune_kit::Kit;

fn clock(ms: u64) -> Option<String> {
    let time = DateTime::from_timestamp_millis(ms.try_into().ok()?)?.with_timezone(&Local);
    let format = if time.date_naive() == Local::now().date_naive() {
        "%H:%M:%S"
    } else {
        "%b %d %H:%M"
    };
    Some(time.format(format).to_string())
}

fn timing(task: &BackgroundTask) -> String {
    let mut parts = Vec::new();
    if task.running {
        parts.push("Running".into());
    } else if let Some(next) = task.next.and_then(clock) {
        parts.push(format!("Next {next}"));
    } else {
        parts.push("Scheduled".into());
    }
    if let Some(last) = task.last.and_then(clock) {
        let outcome = match task.outcome.as_deref() {
            Some("failed") => "Failed",
            Some("skipped") => "Skipped",
            _ => "Last run",
        };
        parts.push(format!("{outcome} {last}"));
    }
    if let Some(end) = task.expires.and_then(clock) {
        parts.push(format!("Until {end}"));
    }
    parts.join(" · ")
}

pub(crate) fn background(live: &Live, index: usize, k: &Kit) -> Option<El> {
    let session = &live.app.sessions[index];
    let tasks = &session.background_tasks;
    let first = tasks.first()?;
    if !session.shell_controls_available() {
        return None;
    }
    if tasks.len() == 1 {
        return Some(task_row(first, k).key("background-tasks"));
    }
    let owner = session.key()?;
    let expanded = live.expanded_tasks.contains(&owner);
    let label = format!("{} background tasks", tasks.len());
    let header = ui::composer_disclosure(k, expanded)
        .key("toggle-background-tasks")
        .w_full()
        .label(&label)
        .child(ui::status_dot(k.c.text_accent))
        .child(text(label).font(k.ty.small_medium).color(k.c.text_base))
        .on_press(move |s: &mut Workspace, _: &mut rune::Tx| {
            let open = &mut live_mut(s).expanded_tasks;
            if !open.remove(&owner) {
                open.insert(owner.clone());
            }
        });
    let mut body = col().w_full().child(header);
    if expanded {
        body = body.children(tasks.iter().map(|t| task_row(t, k)));
    }
    Some(body)
}

fn task_row(task: &BackgroundTask, k: &Kit) -> El {
    let detail = timing(task);
    let label = format!("{} · {detail}", task.name);
    let color = if task.outcome.as_deref() == Some("failed") {
        k.c.warning.icon
    } else {
        k.c.text_accent
    };
    row()
        .role("status")
        .label(&label)
        .help(label)
        .w_full()
        .min_h(24.)
        .center_y()
        .gap(6.)
        .child(ui::status_dot(color))
        .child(
            text(&task.name)
                .font(k.ty.small_medium)
                .color(color)
                .truncate()
                .min_w(0.),
        )
        .child(
            text(detail)
                .font(k.ty.small_medium)
                .color(k.c.text_muted)
                .truncate()
                .min_w(0.),
        )
}
