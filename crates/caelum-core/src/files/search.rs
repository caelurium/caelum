use std::{
    cmp::Reverse,
    collections::BinaryHeap,
    fs::File,
    io::{self, Read},
    ops::ControlFlow,
    path::Path,
    time::{Duration, Instant},
};

use caelum_protocol::{ProjectSearchMatch, ProjectSearchMode, ProjectSearchResults};
use regex::Regex;

use super::{decode_text, lowercase_key, FileBrowserError, Project, MAX_TEXT_FILE_BYTES};

const MAX_RESULTS: usize = 200;

/// Bounded, ignore-aware search. File search uses fuzzy path matching; content
/// search is a case-insensitive literal search with editor-ready coordinates.
pub fn search_project(
    project_path: impl AsRef<Path>,
    query: &str,
    mode: ProjectSearchMode,
    include_ignored: bool,
) -> Result<ProjectSearchResults, FileBrowserError> {
    let project = Project::open(project_path)?;
    let query = match mode {
        ProjectSearchMode::Files => query.trim(),
        ProjectSearchMode::Content => query,
    };
    if query.chars().nth(256).is_some() {
        return Err(FileBrowserError::QueryTooLong);
    }
    let mut result = ProjectSearchResults {
        matches: Vec::new(),
        truncated: false,
        skipped: 0,
    };
    match mode {
        ProjectSearchMode::Files => {
            let query = query.to_lowercase();
            let mut ranked = BinaryHeap::new();
            walk(
                project.path(),
                include_ignored,
                &mut result,
                |_, path, result| {
                    if let Some(score) = path_score_lower(path, &query) {
                        result.truncated |= rank(&mut ranked, score, path);
                    }
                    Ok(ControlFlow::Continue(0))
                },
            );
            result.matches = ranked
                .into_sorted_vec()
                .into_iter()
                .map(|(_, path)| ProjectSearchMatch {
                    path,
                    line: None,
                    column: None,
                    preview: None,
                })
                .collect();
        }
        ProjectSearchMode::Content if !query.trim().is_empty() => {
            let pattern = regex::RegexBuilder::new(&regex::escape(query))
                .case_insensitive(true)
                .build()
                .map_err(|_| FileBrowserError::QueryTooLong)?;
            let mut buffer = Vec::new();
            walk(
                project.path(),
                include_ignored,
                &mut result,
                |file, path, result| search_content(file, path, &pattern, &mut buffer, result),
            );
        }
        ProjectSearchMode::Content => {}
    }
    Ok(result)
}

// Visitors return the number of searchable bytes consumed, or stop when the
// result limit is exceeded. Walker errors and unreadable files count alike.
fn walk(
    root: &Path,
    include_ignored: bool,
    result: &mut ProjectSearchResults,
    mut visit: impl FnMut(&Path, &str, &mut ProjectSearchResults) -> io::Result<ControlFlow<(), usize>>,
) {
    let mut walker = ignore::WalkBuilder::new(root);
    walker
        .hidden(false)
        .follow_links(false)
        .require_git(false)
        .git_ignore(!include_ignored)
        .git_exclude(!include_ignored)
        .git_global(!include_ignored)
        .ignore(!include_ignored)
        .filter_entry(|entry| entry.file_name() != ".git");
    let started = Instant::now();
    let mut bytes_read = 0;
    for (visited, entry) in walker.build().enumerate() {
        if visited >= 50_000
            || bytes_read >= 32 * MAX_TEXT_FILE_BYTES
            || started.elapsed() > Duration::from_secs(2)
        {
            result.truncated = true;
            break;
        }
        let Ok(entry) = entry else {
            result.skipped += 1;
            continue;
        };
        if !entry.file_type().is_some_and(|kind| kind.is_file()) {
            continue;
        }
        let Some(path) = entry.path().strip_prefix(root).ok().and_then(Path::to_str) else {
            result.skipped += 1;
            continue;
        };
        #[cfg(windows)]
        let path = &path.replace('\\', "/");
        match visit(entry.path(), path, result) {
            Ok(ControlFlow::Continue(bytes)) => bytes_read += bytes,
            Ok(ControlFlow::Break(())) => {
                result.truncated = true;
                break;
            }
            Err(_) => result.skipped += 1,
        }
    }
}

// The worst retained result is at the root. Once full, only copy a path
// when it displaces that result, preserving lexical order for tied scores.
fn rank(ranked: &mut BinaryHeap<(Reverse<i64>, String)>, score: i64, path: &str) -> bool {
    let score = Reverse(score);
    if ranked.len() < MAX_RESULTS {
        ranked.push((score, path.to_owned()));
        return false;
    }
    if let Some(mut worst) = ranked.peek_mut() {
        if (score, path) < (worst.0, worst.1.as_str()) {
            worst.0 = score;
            path.clone_into(&mut worst.1);
        }
    }
    true
}

pub(crate) fn path_score(path: &str, query: &str) -> Option<i64> {
    path_score_lower(path, lowercase_key(query).as_deref().unwrap_or(query))
}

fn path_score_lower(path: &str, query: &str) -> Option<i64> {
    let folded = lowercase_key(path);
    let path = folded.as_deref().unwrap_or(path);
    let mut remaining = path.chars();
    let mut gaps = 0;
    for character in query.chars() {
        gaps += remaining.position(|value| value == character)?;
    }
    let name = path.rsplit('/').next().unwrap_or(path);
    let bonus = if name == query {
        10_000
    } else if name.starts_with(query) {
        5_000
    } else if name.contains(query) {
        2_000
    } else {
        0
    };
    Some(bonus - gaps as i64 - path.len() as i64)
}

fn search_content(
    file: &Path,
    path: &str,
    pattern: &Regex,
    buffer: &mut Vec<u8>,
    result: &mut ProjectSearchResults,
) -> io::Result<ControlFlow<(), usize>> {
    // The walker already identified a regular file. Probe a small prefix for
    // binary data, then read one byte past the preview limit to detect truncation.
    const PROBE: usize = 8192;
    let mut file = File::open(file)?;
    buffer.clear();
    file.by_ref().take(PROBE as u64).read_to_end(buffer)?;
    if buffer.len() == PROBE {
        if buffer.contains(&0) {
            return Ok(ControlFlow::Continue(0));
        }
        file.take((MAX_TEXT_FILE_BYTES + 1 - PROBE) as u64)
            .read_to_end(buffer)?;
    }
    let size = buffer.len() as u64;
    let (content, truncated) = match decode_text(std::mem::take(buffer), size) {
        Ok(text) => text,
        Err(bytes) => {
            *buffer = bytes;
            return Ok(ControlFlow::Continue(0));
        }
    };
    result.truncated |= truncated;
    // Skip the per-line regex calls entirely for files without a match.
    if pattern.is_match(&content) {
        for (index, line) in content.lines().enumerate() {
            let Some(found) = pattern.find(line) else {
                continue;
            };
            if result.matches.len() == MAX_RESULTS {
                return Ok(ControlFlow::Break(()));
            }
            let before = &line[..found.start()];
            let start = before.char_indices().rev().nth(59).map_or(0, |(i, _)| i);
            result.matches.push(ProjectSearchMatch {
                path: path.to_owned(),
                line: Some(index + 1),
                column: Some(before.encode_utf16().count() + 1),
                preview: Some(line[start..].chars().take(240).collect()),
            });
        }
    }
    *buffer = content.into_bytes();
    Ok(ControlFlow::Continue(buffer.len()))
}
