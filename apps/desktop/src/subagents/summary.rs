use super::drawer::{RowItem, short_model, status_color};
use crate::{live::Live, models, ui};
use caelum_core::application::{
    EntryKind,
    presentation::{Outcome, excerpt, latest_assistant_message, running_step, visible_text},
};
use regex::Regex;
use rune::{El, el, icon};
use rune_kit::Kit;
use std::{fmt::Write, sync::LazyLock};

pub(super) fn counts(items: &[RowItem], completed: &str) -> String {
    let [
        mut waiting,
        mut running,
        mut done,
        mut failed,
        mut cancelled,
        mut finished,
    ] = [0usize; 6];
    for item in items {
        match (item.needs_input, item.outcome) {
            (true, _) => waiting += 1,
            (_, Outcome::Running) => running += 1,
            (_, Outcome::Success) => done += 1,
            (_, Outcome::Failure) => failed += 1,
            (_, Outcome::Interrupted) => cancelled += 1,
            _ => finished += 1,
        }
    }
    let mut summary = String::new();
    for (count, label) in [
        (waiting, "waiting"),
        (running, "running"),
        (done, completed),
        (failed, "failed"),
        (cancelled, "cancelled"),
        (finished, "finished"),
    ] {
        if count > 0 {
            if !summary.is_empty() {
                summary.push_str(" · ");
            }
            write!(summary, "{count} {label}").unwrap();
        }
    }
    summary
}

pub(super) fn model<'a>(l: &'a Live, item: &'a RowItem) -> &'a str {
    let Some(id) = item.model.as_deref() else {
        return &item.agent;
    };
    let scope = &l.app.sessions[item.owner_index].scope;
    l.app
        .choices
        .get(scope)
        .and_then(|c| c.models.iter().find(|m| m.id == id))
        .map(|m| m.name.as_str())
        .filter(|name| !name.is_empty() && *name != id)
        .unwrap_or_else(|| short_model(id))
}

pub(super) fn mark(l: &Live, item: &RowItem, k: &Kit) -> El {
    let glyph = item
        .model
        .as_deref()
        .and_then(|id| {
            models::brand_glyph(short_model(id))
                .or_else(|| models::brand_glyph(id.split('/').next()?))
        })
        .unwrap_or_else(|| ui::provider_glyph(l.app.sessions[item.owner_index].scope.provider));
    let ink = status_color(item, k);
    let status = if item.outcome == Outcome::Running && !item.needs_input {
        crate::overview::running_spinner(8., ink)
    } else {
        ui::status_dot(ink)
    };
    el().size(18., 18.)
        .a11y_hidden()
        .child(icon(glyph, 14.).color(k.c.icon_base))
        .child(
            el().absolute(10., 10.)
                .size(8., 8.)
                .radius(4.)
                .fill(k.c.surface_base)
                .center()
                .child(status),
        )
}

pub(super) fn duration(item: &RowItem) -> String {
    match item.timing.split_once('.') {
        Some((seconds, _)) if seconds != "0" => format!("{seconds}s"),
        _ => item.timing.clone(),
    }
}

// Reports may use different envelope attributes than the original launch,
// and an assistant excerpt can end halfway through a tag.
pub(super) fn plain(value: &str) -> String {
    static TAG: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?s)</?[a-zA-Z_!?](?:[^>"']|"[^"]*"|'[^']*')*(?:>|$|"[^"]*$|'[^']*$)"#)
            .unwrap()
    });
    let text = visible_text(value);
    let text = TAG.replace_all(&text, " ");
    if ui::markdown::has_markup(&text) {
        let plain = ui::markdown::plain_text(&text, None);
        TAG.replace_all(&plain, " ").trim().to_owned()
    } else {
        text.trim().to_owned()
    }
}

// Only unwrap the provider envelope. Tags inside code, links and indentation
// are part of the Markdown report, unlike the compact list excerpt.
pub(super) fn report(value: &str) -> String {
    static ENVELOPE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?s)^<(task_result|background-result|subagent|result)\b(?:[^>"']|"[^"]*"|'[^']*')*>"#).unwrap()
    });
    let trimmed = value.trim();
    if let Some(open) = ENVELOPE.captures(trimmed)
        && let Some(body) = trimmed[open[0].len()..].strip_suffix(&format!("</{}>", &open[1]))
    {
        return visible_text(body.trim_matches(['\n', '\r']));
    }
    visible_text(value)
}

pub(super) fn snippet(value: &str) -> Option<String> {
    if value.is_empty() {
        return None;
    }
    let head = &value[..value.floor_char_boundary(value.len().min(4096))];
    let text = excerpt(&plain(head));
    (!text.is_empty()).then_some(text)
}

pub(super) fn request(l: &Live, item: &RowItem) -> Option<String> {
    let id = item.session_id.as_deref()?;
    let scope = &l.app.sessions[item.owner_index].scope;
    let matches = |provider: &str, project: &str, session: &str| {
        provider == scope.provider.as_str() && project == scope.project && session == id
    };
    if let Some(index) = item.child_index
        && let Some(text) = crate::questions::preview(l, index)
    {
        return snippet(&text);
    }
    if let Some(question) = l
        .app
        .questions
        .iter()
        .find(|q| matches(&q.provider, &q.project_path, &q.session_id))
    {
        return snippet(&question.title);
    }
    let approval = l.app.approvals.iter().find(|a| {
        a.session_id
            .as_deref()
            .is_some_and(|id| matches(&a.provider, &a.project_path, id))
    })?;
    snippet(&crate::live::approval_detail(approval))
}

pub(super) fn hint(l: &Live, item: &RowItem) -> Option<String> {
    if item.needs_input {
        return Some(request(l, item).unwrap_or_else(|| "Needs your input".into()));
    }
    if let Some(error) = snippet(&item.error) {
        return Some(error);
    }
    // A child can be reused. A finished call's own report belongs to that
    // launch, while the latest reply may already describe a follow-up.
    let report = || snippet(&item.output);
    let activity = || {
        let child = &l.app.sessions[item.child_index?];
        let entries = &child.conversation.entries;
        if item.outcome == Outcome::Running
            && let Some(step) = entries
                .iter()
                .rev()
                .find(|e| e.kind() == EntryKind::Tool && !e.complete())
            && let Some(hint) = snippet(&running_step(step, &child.scope.project))
        {
            return Some(hint);
        }
        latest_assistant_message(entries)
            .as_deref()
            .and_then(snippet)
            .or_else(|| child.error.as_deref().and_then(snippet))
    };
    if item.outcome == Outcome::Running {
        activity().or_else(report)
    } else {
        report().or_else(activity)
    }
    .or_else(|| snippet(&item.prompt))
}
