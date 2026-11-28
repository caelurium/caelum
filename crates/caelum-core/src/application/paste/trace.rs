use std::{fmt::Write, path::Path};

use caelum_protocol::ProjectFileContent;

use super::{snapshot, Attachment, PasteKind};

const TRACE_BYTES: usize = 6 * 1024;
const MAX_FRAMES: usize = 8;
const MAX_SNIPPETS: usize = 6;
const RADIUS: usize = 3;

#[derive(Debug, PartialEq, Eq)]
struct Frame {
    path: String,
    line: usize,
}

pub(super) struct Trace {
    raw: String,
    frames: Vec<Frame>,
    partial: bool,
}

impl Trace {
    pub(super) fn parse(text: &str) -> Option<Self> {
        let mut frames = Vec::new();
        let mut partial = text.len() > TRACE_BYTES;
        for frame in text.lines().filter_map(frame) {
            if !frames.contains(&frame) {
                if frames.len() == MAX_FRAMES {
                    partial = true;
                    break;
                }
                frames.push(frame);
            }
        }
        if frames.is_empty() {
            return None;
        }
        if frames.len() == 1
            && !text.lines().any(|line| {
                let line = line.trim_start();
                line.starts_with("at ")
                    || line.starts_with("File \"")
                    || line.starts_with("--> ")
                    || line.starts_with("goroutine ")
                    || line.contains("panicked at ")
                    || line.contains("Error:")
                    || line.contains("Exception")
            })
        {
            return None;
        }
        Some(Self {
            raw: text[..text.floor_char_boundary(TRACE_BYTES)].to_owned(),
            frames,
            partial,
        })
    }

    pub(super) fn label(&self) -> String {
        let first = &self.frames[0];
        format!("Stack trace · {}:{}", first.path, first.line)
    }

    pub(super) fn snapshot(
        &self,
        root: &Path,
        mut read: impl FnMut(&str) -> Option<ProjectFileContent>,
    ) -> Result<Attachment, String> {
        let mut content = format!("## Stack trace\n\n```text\n{}\n```\n", self.raw);
        let mut partial = self.partial;
        let mut first = None;
        let mut matched = 0;
        for frame in &self.frames {
            if matched == MAX_SNIPPETS {
                partial = true;
                break;
            }
            let path = Path::new(&frame.path);
            let relative = path.strip_prefix(root).unwrap_or(path);
            let Some(path) = relative.strip_prefix(".").unwrap_or(relative).to_str() else {
                continue;
            };
            if crate::files::validate_relative_path(path).is_err() {
                continue;
            }
            let Some(file) = read(path) else { continue };
            let start = frame.line.saturating_sub(RADIUS).max(1);
            let lines: Vec<_> = file
                .content
                .lines()
                .skip(start - 1)
                .take(frame.line - start + RADIUS + 1)
                .collect();
            if lines.get(frame.line - start).is_none() {
                continue;
            }
            first.get_or_insert_with(|| format!("Stack trace · {path}:{}", frame.line));
            matched += 1;
            let _ = write!(content, "\n### {path}:{}\n\n```text\n", frame.line);
            for (line, value) in (start..).zip(lines) {
                let marker = if line == frame.line { '>' } else { ' ' };
                let end = value.floor_char_boundary(240);
                partial |= end < value.len();
                let _ = writeln!(content, "{marker} {line:>5} | {}", &value[..end]);
            }
            content.push_str("```\n");
        }
        let label = first.ok_or("No stack frames matched source lines in this checkout")?;
        Ok(snapshot(PasteKind::StackTrace, label, content, partial))
    }
}

fn frame(line: &str) -> Option<Frame> {
    let line = line.trim();
    if let Some((path, rest)) = line
        .strip_prefix("File \"")
        .and_then(|s| s.split_once("\", line "))
    {
        let number = rest.split(|c: char| !c.is_ascii_digit()).next()?;
        return source(path, number);
    }
    line.split_whitespace().find_map(|token| {
        let token = token.trim_matches(['(', ')', ',', '\'', '"', ';', ':']);
        let (prefix, last) = token.rsplit_once(':')?;
        let (path, number) = match prefix.rsplit_once(':') {
            Some((path, line))
                if line.parse::<usize>().is_ok() && last.parse::<usize>().is_ok() =>
            {
                (path, line)
            }
            _ => (prefix, last),
        };
        source(path.strip_prefix("file://").unwrap_or(path), number)
    })
}

fn source(path: &str, number: &str) -> Option<Frame> {
    let line = number.parse::<usize>().ok().filter(|n| *n > 0)?;
    if path.len() > 512 || path.contains("://") || path.contains('\0') {
        return None;
    }
    let ext = Path::new(path).extension()?.to_str()?;
    matches!(
        ext,
        "rs" | "ts"
            | "tsx"
            | "js"
            | "jsx"
            | "mjs"
            | "cjs"
            | "py"
            | "go"
            | "java"
            | "kt"
            | "swift"
            | "c"
            | "cc"
            | "cpp"
            | "h"
            | "hpp"
            | "rb"
            | "php"
            | "cs"
            | "ex"
            | "exs"
    )
    .then(|| Frame {
        path: path.to_owned(),
        line,
    })
}
