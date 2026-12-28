//! Merge provider history snapshots with the conversation's live stream.
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

use serde_json::Value;

use super::super::{AttachmentKind, Provider};
use super::{entry::AcpPrefix, Conversation, Entry, EntryKind};

pub(super) fn put_single(conversation: &mut Conversation, entry: Entry) {
    if entry.kind() != EntryKind::User
        && entry.previous_thread.is_none()
        && !entry.id.starts_with("handoff-")
    {
        if let Some(index) = conversation
            .entries
            .iter()
            .rposition(|old| old.previous_thread.is_none() && old.id == entry.id)
        {
            let placeholder = Entry::new(String::new(), EntryKind::Tool, String::new(), false);
            let current = std::mem::replace(&mut conversation.entries[index], placeholder);
            // ACP has already merged the partial tool update into the raw
            // invocation. Its content is a replacement, not a stream delta.
            conversation.entries[index] = if entry.metadata["acp"].is_object() {
                let mut entry = snapshot_entry(entry);
                entry.started_at = current.started_at.or(entry.started_at);
                entry
            } else {
                merge_entry(entry, current)
            };
            if subagent_relevant(&conversation.entries[index]) {
                super::subagents::reconcile(&mut conversation.entries);
            }
            return;
        }
        let entry = snapshot_entry(entry);
        let reconcile_subagents = subagent_relevant(&entry);
        conversation.entries.push(entry);
        if reconcile_subagents {
            super::subagents::reconcile(&mut conversation.entries);
        }
        return;
    }
    merge(conversation, vec![entry], false, None);
}

pub(super) fn subagent_relevant(entry: &Entry) -> bool {
    entry.name == "subagent"
        || super::subagents::codex::is_task(entry)
        || entry.metadata["source"] == "subagent"
        || entry.metadata["subagentReport"].is_string()
        || crate::application::subagents::child_id(entry).is_some()
}

pub(super) fn merge(
    conversation: &mut Conversation,
    mut history: Vec<Entry>,
    older: bool,
    provider: Option<Provider>,
) {
    if !history.is_empty() {
        let mut live = std::mem::take(&mut conversation.entries);
        let mut rows = conversation.handoff_rows(&mut live, &mut history);
        if live.is_empty() {
            rows.extend(history.into_iter().map(snapshot_entry));
        } else {
            merge_rows(&mut rows, live, history, older, provider);
        }
        conversation.entries = rows;
    }
    super::subagents::reconcile(&mut conversation.entries);
}

fn merge_rows(
    before: &mut Vec<Entry>,
    mut live: Vec<Entry>,
    history: Vec<Entry>,
    older: bool,
    provider: Option<Provider>,
) {
    // Duplicate IDs consume the last live row at the first replay occurrence.
    let ids: HashMap<_, _> = history
        .iter()
        .enumerate()
        .rev()
        .map(|(index, entry)| (entry.id.as_str(), index))
        .collect();
    let codex_refresh = provider == Some(Provider::Codex) && !older;
    if codex_refresh {
        reconcile_codex_ids(&mut live, &history, &ids);
    }
    let optimistic = if older || !live.iter().any(needs_adoption) {
        BTreeMap::new()
    } else if provider == Some(Provider::Antigravity) {
        acp_user_adoptions(&mut live, &history)
    } else {
        adoptions(&live, &history)
    };
    let acp_live = if older || !live.iter().any(is_acp_live) {
        BTreeMap::new()
    } else {
        acp_adoptions(&live, &history, &optimistic)
    };
    let mut optimistic_context: BTreeMap<usize, Vec<Entry>> = BTreeMap::new();
    let insertion = live
        .iter()
        .position(|entry| ids.contains_key(entry.id.as_str()))
        .into_iter()
        .chain(optimistic.first_key_value().map(|(&index, _)| index))
        .chain(acp_live.first_key_value().map(|(&index, _)| index))
        .min()
        .unwrap_or(if older { 0 } else { live.len() });
    let acp_snapshot = history.iter().any(is_acp_replay);
    // A history page can omit live Codex items. Keep them with their turn
    // instead of moving them past every subsequent reply on each refresh.
    let turn_ends: HashMap<_, _> = if codex_refresh {
        history
            .iter()
            .enumerate()
            .filter_map(|(i, entry)| codex_turn(entry).map(|turn| (turn, i)))
            .collect()
    } else {
        HashMap::new()
    };
    let mut turn_extras: HashMap<usize, Vec<Entry>> = HashMap::new();
    let mut after = Vec::new();
    let mut existing = vec![None; history.len()];
    before.reserve(history.len());
    for (index, entry) in live.into_iter().enumerate() {
        if let Some(&history_index) = optimistic.get(&index) {
            optimistic_context
                .entry(history_index)
                .or_default()
                .push(entry);
        } else if let Some(&history_index) = acp_live.get(&index) {
            existing[history_index].get_or_insert(entry);
        } else if let Some(&history_index) = ids.get(entry.id.as_str()) {
            existing[history_index] = Some(entry);
        } else if (!older && is_acp_live(&entry) && entry.complete())
            || (acp_snapshot && is_acp_stale_on_snapshot(&entry))
        {
            continue;
        } else if let Some(&end) = codex_turn(&entry).and_then(|turn| turn_ends.get(turn)) {
            turn_extras.entry(end).or_default().push(entry);
        } else if index < insertion {
            before.push(entry);
        } else {
            after.push(entry);
        }
    }
    for (index, (snapshot, current)) in history.into_iter().zip(existing).enumerate() {
        let mut entry = match current {
            Some(current) => merge_entry(snapshot, current),
            None => snapshot_entry(snapshot),
        };
        // Keep the raw replay in entry.history, separate from local attachments.
        if let Some(adopted) = optimistic_context.remove(&index) {
            for optimistic in &adopted {
                preserve_context(&mut entry, optimistic);
            }
        }
        before.push(entry);
        if let Some(extras) = turn_extras.remove(&index) {
            before.extend(extras);
        }
    }
    before.extend(after);
}

fn is_acp_live(entry: &Entry) -> bool {
    entry.previous_thread.is_none() && entry.id.starts_with("acp-live-")
}

fn is_acp_user(entry: &Entry) -> bool {
    entry.previous_thread.is_none()
        && entry.kind() == EntryKind::User
        && entry.id.starts_with("acp-user-")
}

fn is_acp_replay(entry: &Entry) -> bool {
    entry.previous_thread.is_none()
        && entry.id.starts_with("acp-")
        && !entry.id.starts_with("acp-live-")
        && !entry.id.starts_with("acp-error-")
}

fn is_acp_stale_on_snapshot(entry: &Entry) -> bool {
    entry.previous_thread.is_none()
        && entry.id.starts_with("acp-")
        && !entry.id.starts_with("acp-error-")
        && entry.complete()
}

/// Match synthetic live Antigravity stream entries (`acp-live-*`) against sequential
/// history replay entries (`acp-*`) so refreshing history preserves timing metadata
/// without duplicating messages.
fn acp_adoptions(
    live: &[Entry],
    history: &[Entry],
    optimistic: &BTreeMap<usize, usize>,
) -> BTreeMap<usize, usize> {
    let claimed: HashSet<usize> = optimistic.values().copied().collect();
    let mut matches = BTreeMap::new();
    let mut end = history.len();

    for (index, entry) in live
        .iter()
        .enumerate()
        .rev()
        .filter(|(_, entry)| is_acp_live(entry))
    {
        if let Some(history_index) = history[..end]
            .iter()
            .enumerate()
            .rposition(|(h, snapshot)| {
                !claimed.contains(&h)
                    && snapshot.id.starts_with("acp-")
                    && !snapshot.id.starts_with("acp-live-")
                    && acp_live_matches(snapshot, entry)
            })
        {
            matches.insert(index, history_index);
            end = history_index;
        }
    }
    matches
}

fn acp_live_matches(snapshot: &Entry, live: &Entry) -> bool {
    if snapshot.kind() != live.kind() {
        return false;
    }
    if snapshot.text == live.text || snapshot.text.trim() == live.text.trim() {
        return true;
    }
    !live.complete()
        && !live.text.is_empty()
        && (snapshot.text.starts_with(&live.text) || live.text.starts_with(&snapshot.text))
}

fn codex_turn(entry: &Entry) -> Option<&str> {
    if !entry.id.starts_with("codex-") || entry.previous_thread.is_some() {
        return None;
    }
    entry.metadata["turnId"]
        .as_str()
        .filter(|id| !id.is_empty())
}

/// Codex legacy history renumbers live provider item IDs as `item-N`. Adopt
/// those IDs in turn order so the normal history merge keeps the live metadata.
fn reconcile_codex_ids(live: &mut [Entry], history: &[Entry], history_ids: &HashMap<&str, usize>) {
    let numbered = |entry: &Entry| {
        entry.id.strip_prefix("codex-item-").is_some_and(|suffix| {
            !suffix.is_empty() && suffix.bytes().all(|byte| byte.is_ascii_digit())
        })
    };
    if !history.iter().any(numbered) {
        return;
    }
    let live_ids: HashSet<&str> = live.iter().map(|entry| entry.id.as_str()).collect();
    let mut turns: HashMap<&str, VecDeque<usize>> = HashMap::new();
    for (index, entry) in live.iter().enumerate() {
        if entry.complete() && !numbered(entry) && !history_ids.contains_key(entry.id.as_str()) {
            if let Some(turn) = codex_turn(entry) {
                turns.entry(turn).or_default().push_back(index);
            }
        }
    }
    let mut aliases = Vec::new();
    for snapshot in history.iter().filter(|e| numbered(e)) {
        // A refresh during streaming may have already inserted the numbered
        // answer before the live item completed under its original ID.
        if live_ids.contains(snapshot.id.as_str())
            && !(snapshot.kind() == EntryKind::Assistant && snapshot.complete())
        {
            continue;
        }
        let Some(candidates) = snapshot.metadata["turnId"]
            .as_str()
            .and_then(|id| turns.get_mut(id))
        else {
            continue;
        };
        if let Some(position) = candidates
            .iter()
            .position(|&i| same_codex_item(&live[i], snapshot))
        {
            aliases.push((candidates[position], &snapshot.id));
            candidates.drain(..=position);
        }
    }
    for (index, id) in aliases {
        live[index].id.clone_from(id);
    }
}

fn same_codex_item(live: &Entry, snapshot: &Entry) -> bool {
    if snapshot.kind() != live.kind() {
        return false;
    }
    if super::subagents::codex::is_task(snapshot) {
        // Two parallel workers may be given identical prompts.
        return super::subagents::codex::target_id(snapshot)
            .is_some_and(|target| super::subagents::codex::target_id(live) == Some(target));
    }
    match snapshot.kind() {
        EntryKind::Tool => {
            snapshot.name == live.name
                && snapshot.input == live.input
                && match snapshot.name.as_str() {
                    "plan" => snapshot.text == live.text,
                    "mcpToolCall" => {
                        snapshot.metadata["server"] == live.metadata["server"]
                            && snapshot.metadata["tool"] == live.metadata["tool"]
                    }
                    _ => true,
                }
        }
        _ => !snapshot.text.is_empty() && snapshot.text == live.text,
    }
}

// Prompts with an assigned OpenCode ID already participate in the normal
// ID merge. Matching their content could consume another client's send.
fn needs_adoption(entry: &Entry) -> bool {
    entry.optimistic() && !entry.id.starts_with("opencode-")
}

fn adoptions(live: &[Entry], history: &[Entry]) -> BTreeMap<usize, usize> {
    let positions: HashMap<_, _> = live
        .iter()
        .enumerate()
        .map(|(index, entry)| (entry.id.as_str(), index))
        .collect();
    let mut matches = BTreeMap::new();
    let mut end = history.len();

    for (index, entry) in live
        .iter()
        .enumerate()
        .rev()
        .filter(|(_, e)| needs_adoption(e))
    {
        if let Some(history_index) = history[..end].iter().rposition(|snapshot| {
            positions
                .get(snapshot.id.as_str())
                .is_none_or(|&known| known >= index)
                && optimistic_matches(snapshot, entry)
        }) {
            matches.insert(index, history_index);
            end = history_index;
        }
    }
    matches
}

/// ACP replays the whole session and can append to the last user row. Remember
/// what was visible at send time: after a missed adoption the live row itself
/// may already contain the new text.
pub(super) fn acp_prefix(live: &[Entry]) -> Option<AcpPrefix> {
    let mut users = live.iter().filter(|e| is_acp_user(e));
    let last = users.next_back()?;
    let text = if last.history.is_empty() {
        super::super::split_context(&last.text).0
    } else {
        &last.history
    };
    Some(AcpPrefix {
        user: users.count(),
        text: text.trim().to_owned(),
    })
}

fn acp_user_adoptions(live: &mut [Entry], history: &[Entry]) -> BTreeMap<usize, usize> {
    let users: Vec<_> = history
        .iter()
        .enumerate()
        .filter(|(_, e)| is_acp_user(e))
        .collect();
    let mut matches = BTreeMap::new();
    // Consume bytes in send order so a partial replay of two identical
    // submissions confirms the first one, even across multiple refreshes.
    let mut consumed = None;
    for index in 0..live.len() {
        if !needs_adoption(&live[index]) {
            continue;
        }
        if let Some((user, text)) = consumed {
            live[index].advance_acp_prefix(user, text);
        }
        let entry = &live[index];
        let seen = entry.acp_prefix();
        let first = seen.map_or(0, |p| p.user);
        for (user, &(history_index, snapshot)) in users.iter().enumerate().skip(first) {
            let start = if let Some(prefix) = seen.filter(|p| p.user == user) {
                let Some(added) = snapshot.text.trim_start().strip_prefix(&prefix.text) else {
                    continue;
                };
                snapshot.text.len() - added.len()
            } else {
                0
            };
            let end = if start == 0 && optimistic_matches(snapshot, entry) {
                // Without a send-time prefix, an already-known whole row
                // is ambiguous. Only a merged row can repair a stranded send.
                if seen.is_none() && live[..index].iter().any(|e| e.id == snapshot.id) {
                    continue;
                }
                snapshot.text.len()
            } else if let Some(end) = acp_merged_match(snapshot, entry, start) {
                end
            } else {
                continue;
            };
            matches.insert(index, history_index);
            consumed = Some((user, snapshot.text[..end].trim()));
            break;
        }
    }
    matches
}

fn acp_merged_match(history: &Entry, optimistic: &Entry, start: usize) -> Option<usize> {
    if start >= history.text.len() || history.started_at.is_some() || !history.media.is_empty() {
        return None;
    }
    let (history_text, history_attachments) = super::super::split_context(&history.text);
    if !history_attachments.is_empty() {
        return None;
    }
    let (optimistic_text, _) = super::super::split_context(&optimistic.text);
    let needle = optimistic_text.trim();
    if needle.is_empty() || needle == history_text.trim() {
        return None;
    }
    let pos = history_text.get(start..)?.find(needle)?;
    Some(start + pos + needle.len())
}

fn optimistic_matches(history: &Entry, optimistic: &Entry) -> bool {
    if history.kind() != EntryKind::User || optimistic.kind() != EntryKind::User {
        return false;
    }
    if optimistic.metadata["turnId"].is_string()
        && history.metadata["turnId"] != optimistic.metadata["turnId"]
    {
        return false;
    }
    if history.text == optimistic.text {
        return true;
    }
    let (history_text, history_attachments) = super::super::split_context(&history.text);
    let (optimistic_text, attachments) = super::super::split_context(&optimistic.text);
    let text_only_acp_replay = is_acp_user(history)
        && history.started_at.is_none()
        && history_attachments.is_empty()
        && history.media.is_empty();
    if text_only_acp_replay && history_text.trim() == optimistic_text.trim() {
        return true;
    }
    if history_text != optimistic_text
        || !attachments
            .iter()
            .any(|attachment| attachment.kind == AttachmentKind::Image)
    {
        return false;
    }
    let recent = history
        .started_at
        .zip(optimistic.started_at)
        .is_some_and(|(history, submitted)| history >= submitted);
    let image_matches = attachments
        .iter()
        .filter(|attachment| attachment.kind == AttachmentKind::Image)
        .all(|attachment| {
            history_attachments.iter().any(|existing| {
                existing.kind == AttachmentKind::Image && existing.content == attachment.content
            }) || history
                .media
                .iter()
                .any(|media| media.source == attachment.content || media.name == attachment.path)
        });
    recent
        || ((history.started_at.is_none() || optimistic.metadata["steering"] == true)
            && image_matches)
}

fn preserve_context(history: &mut Entry, source: &Entry) {
    if source.metadata["steering"] == true {
        super::set_metadata(history, "steering", true);
        history.started_at = source.started_at;
    }
    let (_, context) = super::super::split_context(&source.text);
    if context.is_empty() {
        return;
    }
    let (history_text, mut attachments) = super::super::split_context(&history.text);
    for attachment in context {
        if attachments.iter().any(|existing| {
            existing.id == attachment.id
                || (existing.kind == AttachmentKind::Image
                    && attachment.kind == AttachmentKind::Image
                    && existing.content == attachment.content)
        }) {
            continue;
        }
        if attachment.kind == AttachmentKind::Image
            && history
                .media
                .iter()
                .any(|media| media.source == attachment.content || media.name == attachment.path)
        {
            continue;
        }
        attachments.push(attachment);
    }
    history.text = super::super::composer::with_context(history_text, &attachments);
}

fn snapshot_entry(mut entry: Entry) -> Entry {
    // Finished rows reject deltas. Only ACP users still need their raw
    // replay text to distinguish a growing prompt from local attachments.
    if !entry.complete() || is_acp_user(&entry) {
        entry.history.clone_from(&entry.text);
    }
    if !entry.complete() {
        entry.history_output.clone_from(&entry.output);
    }
    entry
}

fn merge_metadata(target: &mut Value, source: Value, overwrite: bool) {
    let Value::Object(source) = source else {
        return;
    };
    let Value::Object(target) = target else {
        *target = Value::Object(source);
        return;
    };
    if overwrite {
        target.extend(source);
    } else {
        for (key, value) in source {
            target.entry(key).or_insert(value);
        }
    }
}

fn merge_entry(mut snapshot: Entry, mut current: Entry) -> Entry {
    if super::subagents::codex::is_task(&current) && super::subagents::codex::is_task(&snapshot) {
        super::subagents::codex::merge(&mut current, &snapshot);
        return current;
    }
    snapshot.started_at = snapshot.started_at.or(current.started_at);
    if !current.background()
        && (!current.complete() || current.settled_by_parent())
        && snapshot.background()
        && !snapshot.complete()
        && crate::application::subagents::child_id(&snapshot).is_some()
    {
        if snapshot.input.is_empty() {
            snapshot.input = current.input;
        }
        return snapshot_entry(snapshot);
    }
    if snapshot.metadata["source"] == "subagent" && current.metadata["source"] == "subagent" {
        return if super::subagents::report_order(&current)
            > super::subagents::report_order(&snapshot)
        {
            current
        } else {
            snapshot_entry(snapshot)
        };
    }
    if current.metadata["subagentReport"].is_string() && snapshot.complete() {
        return if current.complete() {
            current
        } else {
            snapshot_entry(snapshot)
        };
    }
    let codex_tool = snapshot.kind() == EntryKind::Tool && snapshot.id.starts_with("codex-");
    if snapshot.complete() {
        let shell = snapshot.background() && snapshot.id.starts_with("opencode-shell-");
        if shell {
            super::shells::merge_result(&mut snapshot, &current);
        }
        let prefer_snapshot = shell
            || codex_tool
            || snapshot.metadata["acp"].is_object()
            || (snapshot.background() && !current.complete());
        if is_acp_user(&current) && current.text != current.history {
            // ACP omits submitted images. Reuse the enriched text on unchanged
            // replays and carry its attachments forward only on prefix growth.
            let mut entry = snapshot_entry(snapshot);
            if entry.history == current.history {
                entry.text = current.text;
            } else if entry
                .history
                .trim_start()
                .starts_with(current.history.trim())
            {
                preserve_context(&mut entry, &current);
            }
            merge_metadata(&mut entry.metadata, current.metadata, !prefer_snapshot);
            return entry;
        }
        if snapshot.kind() == EntryKind::User && current.optimistic() && snapshot.media.is_empty() {
            // An inbox receipt confirms the ID, but may omit or resize the
            // images. Keep the submitted attachments until history supplies media.
            snapshot.text = current.text;
        } else if snapshot.kind() == EntryKind::Tool {
            // Codex may refine the parsed actions or omit the original invocation.
            if codex_tool && snapshot.input.is_empty() {
                if snapshot.name == "webSearch" && current.name == "webFetch" {
                    snapshot.name = current.name;
                }
                snapshot.input = current.input;
            }
            if codex_tool && snapshot.name == "plan" && snapshot.text.is_empty() {
                snapshot.text = current.text;
            }
            if snapshot.output.is_empty() {
                snapshot.output = current.output;
            }
        } else if snapshot.kind() == EntryKind::Compaction {
            let same_status = snapshot.status() == current.status();
            if snapshot.text.is_empty() {
                snapshot.text = current.text;
            }
            if snapshot.error.is_empty() && same_status {
                snapshot.error = current.error;
            }
        }
        merge_metadata(&mut snapshot.metadata, current.metadata, !prefer_snapshot);
        return snapshot_entry(snapshot);
    }
    if current.complete() || codex_tool {
        merge_metadata(&mut current.metadata, snapshot.metadata, false);
    }
    if current.complete() {
        current.started_at = current.started_at.or(snapshot.started_at);
        return current;
    }
    current.history = snapshot.text;
    reconcile_into(&mut current.text, &current.history, &current.stream);
    current.history_output = snapshot.output;
    if current.stream_output.is_empty() {
        current.output = reconcile(&current.history_output, &current.output);
    } else {
        reconcile_into(
            &mut current.output,
            &current.history_output,
            &current.stream_output,
        );
    }
    if current.name.is_empty() {
        current.name = snapshot.name;
    }
    if current.input.is_empty() {
        current.input = snapshot.input;
    }
    current
}

pub(super) fn append_delta(target: &mut String, snapshot: &str, stream: &mut String, delta: &str) {
    let append = snapshot.is_empty() && target.len() == stream.len();
    stream.push_str(delta);
    if append {
        target.push_str(delta);
    } else {
        reconcile_into(target, snapshot, stream);
    }
}

/// Linear-time snapshot/live overlap, including a stream that lags the snapshot.
pub(super) fn reconcile(snapshot: &str, stream: &str) -> String {
    let mut result = String::new();
    reconcile_into(&mut result, snapshot, stream);
    result
}

pub(super) fn reconcile_into(target: &mut String, snapshot: &str, stream: &str) {
    if stream.is_empty() || snapshot.contains(stream) {
        target.clear();
        target.push_str(snapshot);
        return;
    }
    if snapshot.is_empty() || stream.contains(snapshot) {
        target.clear();
        target.push_str(stream);
        return;
    }
    // Only the last `limit` snapshot bytes can overlap the stream prefix.
    // Containment above still considers both complete strings.
    let limit = snapshot.len().min(stream.len());
    let pattern = &stream.as_bytes()[..limit];
    let mut failure = vec![0; pattern.len()];
    let mut matched = 0;
    for index in 1..pattern.len() {
        while matched > 0 && pattern[index] != pattern[matched] {
            matched = failure[matched - 1];
        }
        if pattern[index] == pattern[matched] {
            matched += 1;
        }
        failure[index] = matched;
    }
    matched = 0;
    for &byte in &snapshot.as_bytes()[snapshot.len() - limit..] {
        while matched > 0 && byte != pattern[matched] {
            matched = failure[matched - 1];
        }
        if byte == pattern[matched] {
            matched += 1;
        }
    }
    debug_assert!(stream.is_char_boundary(matched));
    target.clear();
    target.reserve(snapshot.len() + stream.len() - matched);
    target.push_str(snapshot);
    target.push_str(&stream[matched..]);
}
