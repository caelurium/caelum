use std::{
    path::Path,
    time::{Duration, Instant},
};

use caelum_protocol::{ProjectSearchMatch, ProjectSearchMode, ProjectSearchResults};

use super::{read_bounded_text_file, FileBrowserError, Project, MAX_TEXT_FILE_BYTES};

const MAX_RESULTS: usize = 200;

enum Search {
    Files(PathMatches<String>),
    Content(regex::Regex),
}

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
    if query.chars().count() > 256 {
        return Err(FileBrowserError::QueryTooLong);
    }
    let mut result = ProjectSearchResults {
        matches: Vec::new(),
        truncated: false,
        skipped: 0,
    };
    let mut search = match mode {
        ProjectSearchMode::Files => Search::Files(PathMatches::new(query)),
        ProjectSearchMode::Content if query.trim().is_empty() => return Ok(result),
        ProjectSearchMode::Content => Search::Content(
            regex::RegexBuilder::new(&regex::escape(query))
                .case_insensitive(true)
                .build()
                .map_err(|_| FileBrowserError::QueryTooLong)?,
        ),
    };
    let mut walker = ignore::WalkBuilder::new(project.path());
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
        let entry = match entry {
            Ok(entry) => entry,
            Err(_) => {
                result.skipped += 1;
                continue;
            }
        };
        if !entry.file_type().is_some_and(|kind| kind.is_file()) {
            continue;
        }
        let Some(path) = entry
            .path()
            .strip_prefix(project.path())
            .ok()
            .and_then(Path::to_str)
        else {
            result.skipped += 1;
            continue;
        };
        let path: std::borrow::Cow<'_, str> = if std::path::MAIN_SEPARATOR == '/' {
            std::borrow::Cow::Borrowed(path)
        } else {
            std::borrow::Cow::Owned(path.replace(std::path::MAIN_SEPARATOR, "/"))
        };
        let pattern = match &mut search {
            Search::Files(paths) => {
                paths.consider(path);
                continue;
            }
            Search::Content(pattern) => pattern,
        };
        let file = match read_bounded_text_file(entry.path(), &path) {
            Ok(file) => file,
            Err(FileBrowserError::NotTextFile(_)) => continue,
            Err(_) => {
                result.skipped += 1;
                continue;
            }
        };
        bytes_read += file.content.len();
        result.truncated |= file.truncated;
        for (index, line) in file.content.lines().enumerate() {
            if let Some(found) = pattern.find(line) {
                if result.matches.len() == MAX_RESULTS {
                    result.truncated = true;
                    return Ok(result);
                }
                let before = &line[..found.start()];
                result.matches.push(ProjectSearchMatch {
                    path: path.as_ref().to_owned(),
                    line: Some(index + 1),
                    column: Some(before.encode_utf16().count() + 1),
                    preview: Some(
                        line.chars()
                            .skip(before.chars().count().saturating_sub(60))
                            .take(240)
                            .collect(),
                    ),
                });
            }
        }
    }
    if let Search::Files(paths) = search {
        paths.finish(&mut result);
    }
    Ok(result)
}

/// Local walks own matching paths. VM listings can borrow them from `git ls-files`
/// until the final page is selected.
pub(crate) struct PathMatches<P> {
    query: String,
    ranked: Vec<(i64, P)>,
}

impl<P: Ord + Into<String>> PathMatches<P> {
    pub(crate) fn new(query: &str) -> Self {
        Self {
            query: query.trim().to_lowercase(),
            ranked: Vec::new(),
        }
    }

    pub(crate) fn consider(&mut self, path: impl AsRef<str> + Into<P>) {
        if let Some(score) = path_score_lower(path.as_ref(), &self.query) {
            self.ranked.push((score, path.into()));
        }
    }

    pub(crate) fn finish(mut self, result: &mut ProjectSearchResults) {
        self.ranked
            .sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        result.truncated |= self.ranked.len() > MAX_RESULTS;
        result.matches = self
            .ranked
            .into_iter()
            .take(MAX_RESULTS)
            .map(|(_, path)| ProjectSearchMatch {
                path: path.into(),
                line: None,
                column: None,
                preview: None,
            })
            .collect();
    }
}

fn path_score_lower(path: &str, query: &str) -> Option<i64> {
    let path = path.to_lowercase();
    let mut remaining = path.chars().enumerate();
    let mut gaps = 0;
    let mut previous = None;
    for character in query.chars() {
        let (index, _) = remaining.find(|(_, value)| *value == character)?;
        gaps += previous.map_or(index, |previous| index - previous - 1);
        previous = Some(index);
    }
    let name = path.rsplit('/').next().unwrap_or(&path);
    Some(
        if name == query {
            10_000
        } else if name.starts_with(query) {
            5_000
        } else if name.contains(query) {
            2_000
        } else {
            0
        } - gaps as i64
            - path.len() as i64,
    )
}

#[test]
fn filename_cutoff_breaks_ties_by_path_and_keeps_an_exact_match_seen_last() {
    let listing = (0..200)
        .rev()
        .map(|i| format!("file-{i:03}"))
        .collect::<Vec<_>>();
    let mut paths = PathMatches::<&str>::new(" FILE ");
    for path in &listing {
        paths.consider(path.as_str());
    }
    paths.consider("src/file");
    let mut result = ProjectSearchResults {
        matches: Vec::new(),
        truncated: false,
        skipped: 2,
    };
    paths.finish(&mut result);
    assert_eq!(result.matches.len(), 200);
    assert_eq!(result.matches[0].path, "src/file");
    assert_eq!(result.matches[1].path, "file-000");
    assert_eq!(result.matches[199].path, "file-198");
    assert!(result.truncated);
    assert_eq!(result.skipped, 2);
}
