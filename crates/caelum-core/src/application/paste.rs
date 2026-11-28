//! Plain-text pastes remain usable until a bounded snapshot is ready.
#[cfg(test)]
mod tests;
mod trace;

use std::{path::Path, sync::Arc};

use caelum_protocol::ProjectFileContent;
use serde::{Deserialize, Serialize};

use super::{Attachment, AttachmentKind};
use crate::github::paste::Link;

const MAX_PASTE_BYTES: usize = 64 * 1024;
const MAX_SNAPSHOT_BYTES: usize = 16 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PasteKind {
    Issue,
    PullRequest,
    Actions,
    StackTrace,
}

/// Draft-only undo data; the provider receives only the bounded snapshot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Original {
    pub(super) at: usize,
    pub(super) text: Arc<str>,
}

enum Candidate {
    GitHub(Link),
    Trace(trace::Trace),
}

fn classify(text: &str) -> Option<Candidate> {
    if text.len() > MAX_PASTE_BYTES {
        return None;
    }
    let text = text.trim();
    if text.contains('\n') {
        trace::Trace::parse(text).map(Candidate::Trace)
    } else {
        Link::parse(text).map(Candidate::GitHub)
    }
}

pub(super) fn describe(text: &str) -> Option<(PasteKind, String)> {
    Some(match classify(text)? {
        Candidate::GitHub(link) => (link.kind(), link.label()),
        Candidate::Trace(trace) => (PasteKind::StackTrace, trace.label()),
    })
}

pub(super) fn local(project: &str, text: &str) -> Result<Attachment, String> {
    let root = Path::new(project);
    hydrate(
        root,
        text,
        |path| crate::files::read_text_file(root, path).ok(),
        |link| link.fetch(root, None),
    )
}

pub(crate) fn hydrate(
    root: &Path,
    text: &str,
    read: impl FnMut(&str) -> Option<ProjectFileContent>,
    fetch: impl FnOnce(&Link) -> Result<Attachment, String>,
) -> Result<Attachment, String> {
    match classify(text).ok_or("Unsupported paste")? {
        Candidate::GitHub(link) => fetch(&link),
        Candidate::Trace(trace) => trace.snapshot(root, read),
    }
}

pub(crate) fn snapshot(
    kind: PasteKind,
    label: String,
    mut content: String,
    partial: bool,
) -> Attachment {
    let end = content.floor_char_boundary(MAX_SNAPSHOT_BYTES);
    let partial = partial || end < content.len();
    content.truncate(end);
    let mut attachment = Attachment::new(label, content, None, partial);
    attachment.kind = AttachmentKind::Paste;
    attachment.paste_kind = Some(kind);
    attachment
}
