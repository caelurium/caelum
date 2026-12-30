use std::borrow::Cow;

use serde::{Deserialize, Serialize};

use super::Options;

const TEXT_LIMIT: usize = 64 * 1024;

pub(super) fn command_files(prompt: &str) -> Vec<caelum_protocol::OpenCodeCommandFile> {
    use base64::{engine::general_purpose::STANDARD, Engine};
    split_context(prompt)
        .1
        .iter()
        .filter(|a| matches!(a.kind, AttachmentKind::File | AttachmentKind::Image))
        .map(|a| caelum_protocol::OpenCodeCommandFile {
            uri: if a.kind == AttachmentKind::Image {
                a.content.clone()
            } else {
                format!(
                    "data:text/plain;base64,{}",
                    STANDARD.encode(a.content.as_bytes())
                )
            },
            name: a.path.clone(),
            description: format!(
                "{}{}{}",
                a.start_line
                    .zip(a.end_line)
                    .map(|(start, end)| format!("Lines {start}–{end} of "))
                    .unwrap_or_else(|| "Snapshot of ".into()),
                a.path,
                if a.truncated { " (truncated)" } else { "" }
            ),
        })
        .collect()
}

/// Immutable context captured when the user attaches it, never re-read on send.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Attachment {
    #[serde(default)]
    pub kind: AttachmentKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paste_kind: Option<super::PasteKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) original_paste: Option<super::paste::Original>,
    pub id: String,
    pub path: String,
    pub content: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start_line: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub end_line: Option<usize>,
    pub truncated: bool,
}

impl Attachment {
    pub fn new(
        path: String,
        mut content: String,
        range: Option<(usize, usize)>,
        truncated: bool,
    ) -> Self {
        let end = content.floor_char_boundary(TEXT_LIMIT);
        let truncated = truncated || end < content.len();
        content.truncate(end);
        Self {
            kind: AttachmentKind::File,
            paste_kind: None,
            original_paste: None,
            id: uuid::Uuid::new_v4().to_string(),
            path,
            content,
            start_line: range.map(|v| v.0),
            end_line: range.map(|v| v.1),
            truncated,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AttachmentKind {
    #[default]
    File,
    PullRequest,
    Paste,
    Image,
}

impl Attachment {
    pub fn can_restore_paste(&self) -> bool {
        self.original_paste.is_some()
    }

    fn for_prompt(&self) -> Cow<'_, Self> {
        if self.original_paste.is_none() {
            Cow::Borrowed(self)
        } else {
            Cow::Owned(Self {
                original_paste: None,
                ..self.clone()
            })
        }
    }

    pub fn image(path: String, bytes: &[u8]) -> Result<Self, String> {
        Ok(Self::image_data(path, crate::images::data_url(bytes)?))
    }

    /// Keep an already bounded image snapshot intact, bypassing the text size limit.
    pub fn image_data(path: String, data: String) -> Self {
        Self {
            kind: AttachmentKind::Image,
            content: data,
            ..Self::new(path, String::new(), None, false)
        }
    }

    pub fn image_bytes(source: &str) -> Option<(String, Vec<u8>)> {
        use base64::{engine::general_purpose::STANDARD, Engine};
        let (mime, data) = source.strip_prefix("data:")?.split_once(";base64,")?;
        if !mime.starts_with("image/") || data.len() > 14 * 1024 * 1024 {
            return None;
        }
        Some((mime.into(), STANDARD.decode(data).ok()?))
    }
    pub fn pull_request(details: &caelum_protocol::GitHubPullRequestDetails) -> Self {
        let mut content = serde_json::to_string(details).expect("PR details");
        let truncated = content.len() > TEXT_LIMIT;
        if truncated {
            // Bound the fields before encoding so even escaped bodies leave valid JSON.
            let mut snapshot = details.clone();
            let body = std::mem::take(&mut snapshot.body);
            if serde_json::to_string(&snapshot).expect("PR metadata").len() > TEXT_LIMIT {
                snapshot.status_check_rollup = None;
                snapshot.pull_request.summary = None;
                snapshot.labels.clear();
            }
            snapshot.body = body;
            loop {
                content = serde_json::to_string(&snapshot).expect("PR snapshot");
                if content.len() <= TEXT_LIMIT {
                    break;
                }
                let body = &mut snapshot.body;
                if body.is_empty() {
                    let pr = &details.pull_request;
                    let title = &pr.title[..pr.title.floor_char_boundary(TEXT_LIMIT / 8)];
                    content = serde_json::json!({"number": pr.number, "title": title}).to_string();
                    break;
                }
                let excess = content.len() - TEXT_LIMIT;
                let end = body.len().saturating_sub(excess).max(body.len() / 2);
                body.truncate(body.floor_char_boundary(end));
            }
        }
        let mut attachment = Self::new(details.pull_request.url.clone(), content, None, truncated);
        attachment.kind = AttachmentKind::PullRequest;
        attachment
    }
    pub fn label(&self) -> String {
        if self.kind == AttachmentKind::PullRequest {
            if let Ok(value) = serde_json::from_str::<serde_json::Value>(&self.content) {
                return format!(
                    "#{} {}",
                    value["number"],
                    value["title"].as_str().unwrap_or("Pull request")
                );
            }
        }
        self.path.clone()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompletionKind {
    Command,
    Skill,
    File,
    PullRequest,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Completion {
    pub kind: CompletionKind,
    pub start: usize,
    pub end: usize,
    pub query: String,
}

/// Word-initial `$` positions and the remaining text after each one. A bare
/// trigger opens completion; submission needs an ID after it.
pub fn skill_mentions(draft: &str) -> impl Iterator<Item = (usize, &str)> {
    let text = if draft.trim_start().starts_with('/') {
        ""
    } else {
        draft
    };
    text.match_indices('$')
        .filter(move |&(start, _)| start == 0 || text[..start].ends_with(char::is_whitespace))
        .map(move |(start, _)| (start, &text[start + 1..]))
}

impl Completion {
    pub fn at(text: &str, anchor: usize, caret: usize) -> Option<Self> {
        if anchor != caret || !text.is_char_boundary(caret) {
            return None;
        }
        let prefix = text.get(..caret)?;
        let start = prefix
            .rfind(char::is_whitespace)
            .map_or(0, |i| i + prefix[i..].chars().next().unwrap().len_utf8());
        let word = &prefix[start..];
        let kind = match word.as_bytes().first()? {
            b'/' if start == 0 && !word.starts_with("//") => CompletionKind::Command,
            b'@' => CompletionKind::File,
            b'$' => CompletionKind::Skill,
            b'#' => CompletionKind::PullRequest,
            _ => return None,
        };
        let query = word.get(1..)?;
        let suffix = &text[caret..];
        let boundary = if kind == CompletionKind::Skill {
            suffix.find(char::is_whitespace)
        } else {
            let punctuation = ['@', '#', '`', '"'];
            if query.contains(punctuation) {
                return None;
            }
            suffix.find(|c: char| c.is_whitespace() || punctuation.contains(&c))
        };
        Some(Self {
            kind,
            start,
            end: boundary.map_or(text.len(), |n| caret + n),
            query: query.into(),
        })
    }
    pub fn replace(&self, draft: &str, value: &str) -> (String, usize) {
        let suffix = &draft[self.end..];
        let space = if suffix.starts_with(char::is_whitespace) {
            ""
        } else {
            " "
        };
        (
            format!("{}{value}{space}{suffix}", &draft[..self.start]),
            self.start + value.len() + space.len(),
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueuedPrompt {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skills: Vec<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub provider_command: bool,
    pub text: String,
    pub options: Options,
}

pub(super) fn with_context(text: &str, files: &[Attachment]) -> String {
    if files.is_empty() {
        return text.into();
    }
    let mut prompt = text.to_owned();
    for (kind, tag, key) in [
        (AttachmentKind::File, "caelum-file-context", "files"),
        (
            AttachmentKind::PullRequest,
            "caelum-pull-request-context",
            "pullRequests",
        ),
        (AttachmentKind::Paste, "caelum-paste-context", "items"),
        (AttachmentKind::Image, "caelum-image-context", "images"),
    ] {
        let values: Vec<_> = files
            .iter()
            .filter(|f| f.kind == kind)
            .map(Attachment::for_prompt)
            .collect();
        if !values.is_empty() {
            prompt.push_str(&format!(
                "\n\n<{tag}>\n{}\n</{tag}>",
                serde_json::json!({ "version":1, key:values })
            ));
        }
    }
    prompt
}

pub fn split_context(prompt: &str) -> (&str, Vec<Attachment>) {
    if let Some((text, suffix)) = prompt.rsplit_once("\n\n<caelum-image-context>\n") {
        if let Some(json) = suffix.strip_suffix("\n</caelum-image-context>") {
            if let Ok(value) = serde_json::from_str::<serde_json::Value>(json) {
                if value["version"] == 1 {
                    if let Ok(images) =
                        serde_json::from_value::<Vec<Attachment>>(value["images"].clone())
                    {
                        if !images.is_empty()
                            && images.len() <= 16
                            && images.iter().all(|a| {
                                a.kind == AttachmentKind::Image
                                    && a.content.len() <= 14 * 1024 * 1024
                                    && a.content.starts_with("data:image/")
                            })
                        {
                            let (text, mut files) = split_context(text);
                            files.extend(images);
                            return (text, files);
                        }
                    }
                }
            }
        }
    }
    for (kind, open, close, key) in [
        (
            AttachmentKind::Paste,
            "\n\n<caelum-paste-context>\n",
            "\n</caelum-paste-context>",
            "items",
        ),
        (
            AttachmentKind::PullRequest,
            "\n\n<caelum-pull-request-context>\n",
            "\n</caelum-pull-request-context>",
            "pullRequests",
        ),
    ] {
        let Some((text, json)) = prompt.strip_suffix(close).and_then(|s| s.rsplit_once(open))
        else {
            continue;
        };
        let Ok(value) = serde_json::from_str::<serde_json::Value>(json) else {
            continue;
        };
        if value["version"] != 1 {
            continue;
        }
        let Ok(items) = serde_json::from_value::<Vec<Attachment>>(value[key].clone()) else {
            continue;
        };
        if (1..=16).contains(&items.len())
            && items
                .iter()
                .all(|a| a.kind == kind && a.content.len() <= TEXT_LIMIT)
        {
            let (text, mut files) = split_context(text);
            files.extend(items);
            return (text, files);
        }
    }
    let Some((text, suffix)) = prompt.rsplit_once("\n\n<caelum-file-context>\n") else {
        return (prompt, Vec::new());
    };
    let Some(json) = suffix.strip_suffix("\n</caelum-file-context>") else {
        return (prompt, Vec::new());
    };
    let value: serde_json::Value = match serde_json::from_str(json) {
        Ok(value) => value,
        Err(_) => return (prompt, Vec::new()),
    };
    if value["version"] != 1 {
        return (prompt, Vec::new());
    }
    let files: Vec<Attachment> = match serde_json::from_value(value["files"].clone()) {
        Ok(files) => files,
        Err(_) => return (prompt, Vec::new()),
    };
    if files.is_empty()
        || files.len() > 16
        || files.iter().any(|f| {
            f.path.is_empty()
                || f.content.len() > TEXT_LIMIT
                || f.start_line
                    .zip(f.end_line)
                    .is_some_and(|(start, end)| start == 0 || end < start)
        })
    {
        return (prompt, Vec::new());
    }
    (text, files)
}

pub(crate) fn provider_prompt(prompt: &str) -> (String, Vec<Attachment>) {
    let (text, attachments) = split_context(prompt);
    if !attachments.iter().any(|a| a.kind == AttachmentKind::Image) {
        return (prompt.into(), Vec::new());
    }
    let (images, context): (Vec<_>, Vec<_>) = attachments
        .into_iter()
        .partition(|a| a.kind == AttachmentKind::Image);
    (with_context(text, &context), images)
}

pub(super) fn command_text(prompt: &str) -> String {
    let (text, attachments) = split_context(prompt);
    with_context(
        text,
        &attachments
            .into_iter()
            .filter(|a| matches!(a.kind, AttachmentKind::Paste | AttachmentKind::PullRequest))
            .collect::<Vec<_>>(),
    )
}
