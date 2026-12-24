//! Shared virtualized source and patch surfaces for Files, Changes and reviews.
use crate::{Workspace, theme};
use rune_kit::diff::{self, DiffRowKind, DiffState, DiffView, FileDiff};
use std::hash::{Hash, Hasher};

pub(crate) fn patch(
    k: &rune_kit::Kit,
    get: impl Fn(&Workspace) -> &DiffState + 'static,
    edit: impl Fn(&mut Workspace) -> &mut DiffState + 'static,
) -> DiffView<Workspace> {
    DiffView::new(get, edit)
        .header_height(theme::CODE_HEADER)
        .look(theme::diff_look(k))
        .syntax_theme(theme::syntax(k))
}

/// Routed only by the focused code surface, so two visible diffs cannot consume
/// each other's selection or steal copy/navigation from the composer.
pub fn key(state: &mut DiffState, ev: &rune::KeyEvent, tx: &mut rune::Tx) -> bool {
    match &ev.key {
        rune::Key::Text(value) if !ev.mods.cmd && !ev.mods.ctrl && !ev.mods.alt => {
            match value.as_str() {
                "j" => state.next_hunk(true, tx),
                "k" => state.next_hunk(false, tx),
                "]" => state.next_file(true, tx),
                "[" => state.next_file(false, tx),
                _ => false,
            }
        }
        rune::Key::Escape if state.selection().is_some() => {
            state.set_selection(None);
            true
        }
        _ => state.key(ev, tx),
    }
}

/// How the Files preview draws a document: its source or rendered contents.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FileView {
    #[default]
    Source,
    Rendered,
}

#[derive(Default)]
pub struct Document {
    pub diff: DiffState,
    pub position: Position,
    pub rendered_position: Position,
    view: FileView,
    initialized: bool,
    revision: u64,
}

#[derive(Default)]
pub struct Position(std::cell::Cell<Option<[f32; 2]>>);
impl Position {
    pub fn get(&self) -> Option<[f32; 2]> {
        self.0.get()
    }
    pub fn set(&self, offset: [f32; 2]) {
        self.0.set(Some(offset));
    }
    pub fn capture(&self, key: &str) {
        if let (Some(view), Some(rows), Some(view_origin), Some(rows_origin)) = (
            rune::memo::window_layout(&format!("{key}/scroll")),
            rune::memo::window_layout(&format!("{key}/scroll/rows")),
            rune::memo::layout(&format!("{key}/scroll")),
            rune::memo::layout(&format!("{key}/scroll/rows")),
        ) {
            self.0.set(Some([
                (rows_origin[0] - rows[0] - (view_origin[0] - view[0])).max(0.0),
                (rows_origin[1] - rows[1] - (view_origin[1] - view[1])).max(0.0),
            ]));
        }
    }
}

pub fn source_key(project: &str, path: &str) -> String {
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    (project, path).hash(&mut hash);
    format!("source-{:x}", hash.finish())
}

/// Keep the filename legible before spending space on its directory.
pub(crate) fn file_label(path: &str, k: &rune_kit::Kit) -> rune::El {
    let (directory, file) = path.rsplit_once('/').unwrap_or(("", path));
    rune::row()
        .min_w(0.0)
        .center_y()
        .gap(7.0)
        .child(
            rune::text(file)
                .font(k.ty.ui_medium)
                .color(k.c.text_base)
                .truncate_middle()
                .help_when_truncated(path)
                .shrink()
                .min_w(0.0),
        )
        .children((!directory.is_empty()).then(|| {
            crate::ui::caption(directory, k)
                .truncate_middle()
                .help_when_truncated(path)
                .min_w(0.0)
                .grow(1.0)
        }))
}

pub fn markdown_path(path: &str) -> bool {
    std::path::Path::new(path)
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            extension.eq_ignore_ascii_case("md") || extension.eq_ignore_ascii_case("markdown")
        })
}

pub fn svg_path(path: &str) -> bool {
    std::path::Path::new(path)
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("svg"))
}

/// Read-only captured source, with the Files palette and line metrics. Keep the
/// gutter outside text selection so copying never adds line numbers to a snapshot.
pub fn snapshot(content: &str, path: &str, first: usize, k: &rune_kit::Kit) -> rune::El {
    use rune::{ScrollSpec, TextStyle, col, row, text};
    use rune_kit::{ScrollBar, syntax};
    let font = TextStyle {
        size: 13.0,
        line_height: 20.0,
        ..k.ty.mono
    };
    let language = std::path::Path::new(path)
        .extension()
        .and_then(|v| v.to_str());
    let spans = crate::theme::syntax(k).spans(
        &syntax::Highlighter::builtin().highlight(language, content),
        0,
    );
    let lines = content.lines().count();
    let numbers = (first..first.saturating_add(lines))
        .map(|n| n.to_string())
        .collect::<Vec<_>>()
        .join("\n");
    let gutter = rune::text::measure(&numbers, &[], font, None).0.max(20.0) + 16.0;
    let width = rune::text::measure(content, &[], font, None).0;
    let source = if content.is_empty() {
        col()
            .w_full()
            .padding(16.0)
            .child(crate::ui::caption("Empty file", k))
    } else {
        row()
            .w_full()
            .min_w(gutter + 12.0 + width + 16.0)
            .items_start()
            .py(12.0)
            .pr(16.0)
            .gap(12.0)
            .child(
                text(numbers)
                    .key("attachment-preview-lines")
                    .font(font)
                    .color(k.c.text_muted)
                    .w(gutter)
                    .align(rune::Align::End)
                    .a11y_hidden(),
            )
            .child(
                text(content)
                    .key("attachment-preview-text")
                    .font(font)
                    .color(k.c.text_base)
                    .spans(spans)
                    .selection_color(k.selection())
                    .selectable(true),
            )
    };
    col()
        .key("attachment-preview-scroll")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .radius(8.0)
        .fill(k.c.bg_base)
        .border(1.0, k.c.border_base)
        .scroll_xy()
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(source)
        .scroll_bar(k)
}

/// Stop on a complete row. Use Rune's actual folded row sequence and only
/// inspect the visible prefix, even for a patch with thousands of lines.
pub fn inline_height(diff: &DiffState, full: bool) -> (f32, bool) {
    // Leave room for three small replacements, each with an old and new line.
    const LINE: f32 = 20.;
    const COMPACT: f32 = 3. * (theme::CODE_HEADER + 2. * LINE);
    let limit = if full {
        rune::memo::window_layout("shell").map_or(400., |r| (r[3] * 0.5).clamp(240., 480.))
    } else {
        COMPACT
    };
    let mut height = 0.;
    for i in 0..diff.row_count() {
        let row = diff.row_meta(i).unwrap();
        let next = height
            + match row.kind {
                DiffRowKind::FileHeader => theme::CODE_HEADER,
                DiffRowKind::FileNote => 40.,
                DiffRowKind::Gap(_) => 32.,
                DiffRowKind::Line => LINE,
            };
        if next > limit {
            return (height, true);
        }
        height = next;
    }
    (height, height > COMPACT)
}

impl Document {
    pub fn view(&self) -> FileView {
        self.view
    }

    pub fn set_view(&mut self, view: FileView) {
        self.view = view;
    }

    pub fn patch(&mut self, path: &str, patch: &str) -> bool {
        let mut hash = std::collections::hash_map::DefaultHasher::new();
        (path, patch).hash(&mut hash);
        let revision = hash.finish();
        if self.revision == revision {
            return false;
        }
        replace_files(&mut self.diff, tool_files(path, patch));
        self.revision = revision;
        true
    }
    pub fn sync(&mut self, path: &str, content: &str) -> bool {
        if !self.initialized {
            self.view = if svg_path(path)
                || (markdown_path(path) && crate::diagrams::may_contain(content))
            {
                FileView::Rendered
            } else {
                FileView::Source
            };
            self.initialized = true;
        }
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (path, content).hash(&mut h);
        let revision = h.finish();
        if revision == self.revision {
            return false;
        }

        // A source document has only a right side. Keep context lines for
        // neutral syntax colours and use Rune's single-column split gutter.
        let mut patch = format!(
            "--- /dev/null\n+++ {}\n@@ -1,{n} +1,{n} @@\n",
            quoted("b", path),
            n = content.lines().count()
        );
        for line in content.lines() {
            patch.push(' ');
            patch.push_str(line);
            patch.push('\n');
        }
        if !content.is_empty() && !content.ends_with('\n') {
            patch.push_str("\\ No newline at end of file\n");
        }
        self.diff.set_mode(diff::DiffMode::Split);
        replace_files(&mut self.diff, diff::parse(&patch));
        self.revision = revision;
        true
    }
}

/// Tools also emit apply_patch syntax and old/new fragments without a unified
/// header. Normalize those once before handing them to the shared code surface.
pub fn tool_files(path: &str, patch: &str) -> Vec<FileDiff> {
    let parsed = diff::parse(patch);
    if !parsed.is_empty() {
        return parsed;
    }
    if patch.lines().any(|line| line.starts_with("@@ -")) && !patch.contains("*** Begin Patch") {
        return diff::parse(&format!(
            "--- {}\n+++ {}\n{patch}\n",
            quoted("a", path),
            quoted("b", path)
        ));
    }
    let mut files = Vec::new();
    let mut path = path.to_owned();
    let mut lines = Vec::new();
    let flush = |path: &str, lines: &mut Vec<String>, files: &mut Vec<FileDiff>| {
        if lines.is_empty() {
            return;
        }
        let old = lines.iter().filter(|l| !l.starts_with('+')).count();
        let new = lines.iter().filter(|l| !l.starts_with('-')).count();
        files.extend(diff::parse(&format!(
            "--- {}\n+++ {}\n@@ -1,{old} +1,{new} @@\n{}\n",
            quoted("a", path),
            quoted("b", path),
            lines.join("\n")
        )));
        lines.clear();
    };
    for line in patch.lines() {
        if let Some(name) = line
            .strip_prefix("*** Update File: ")
            .or_else(|| line.strip_prefix("*** Add File: "))
            .or_else(|| line.strip_prefix("*** Delete File: "))
        {
            flush(&path, &mut lines, &mut files);
            path = name.into();
        } else if !line.starts_with("***")
            && !line.starts_with("@@")
            && matches!(line.as_bytes().first(), Some(b'+' | b'-' | b' '))
        {
            lines.push(line.into());
        }
    }
    flush(&path, &mut lines, &mut files);
    files
}

/// Preserve a recorded edit even when a provider supplied only a directive
/// (e.g. `*** Delete File:`) or a fragment the diff parser cannot interpret.
/// Show the raw patch as context, with line numbers belonging to the snapshot.
pub(crate) fn recorded_files(path: &str, patch: &str) -> Vec<FileDiff> {
    // A scoped old/new fragment gets file headers but no hunk header.
    // Don't count those headers as the first two changed lines.
    let fragment = patch
        .strip_prefix(&format!("--- a/{path}\n+++ b/{path}\n"))
        .filter(|body| !body.starts_with("@@ "))
        .unwrap_or(patch);
    let files = tool_files(path, fragment);
    if files.iter().any(|file| {
        !file.hunks.is_empty()
            || file.binary
            || file.status != diff::FileStatus::Modified
            || file.old_mode != file.new_mode
    }) {
        return files;
    }
    let snapshot = format!("{path}.patch");
    let count = patch.lines().count();
    let lines = patch
        .lines()
        .map(|line| format!(" {line}\n"))
        .collect::<String>();
    diff::parse(&format!(
        "--- {}\n+++ {}\n@@ -1,{count} +1,{count} @@\n{lines}",
        quoted("a", &snapshot),
        quoted("b", &snapshot),
    ))
}

fn quoted(prefix: &str, path: &str) -> String {
    serde_json::to_string(&format!("{prefix}/{path}")).expect("string")
}

// A rename's old path can also be another file's current path. Check all
// current paths before following a rename, and never follow a copy.
pub fn file_index(state: &DiffState, path: &str) -> Option<usize> {
    state
        .files()
        .iter()
        .position(|f| f.path() == path)
        .or_else(|| {
            state.files().iter().position(|f| {
                f.status == diff::FileStatus::Renamed && f.old_path.as_deref() == Some(path)
            })
        })
}

pub fn replace_files(state: &mut DiffState, files: Vec<FileDiff>) {
    let collapsed: Vec<_> = state
        .files()
        .iter()
        .enumerate()
        .filter(|(i, _)| state.collapsed(*i))
        .map(|(_, f)| f.path().to_owned())
        .collect();
    let selection = state
        .selection()
        .and_then(|s| state.files().get(s.file).map(|f| (f.path().to_owned(), s)));
    state.set_files(files);
    for path in collapsed {
        if let Some(i) = file_index(state, &path) {
            state.set_collapsed(i, true);
        }
    }
    if let Some((path, mut selection)) = selection
        && let Some(i) = file_index(state, &path)
    {
        selection.file = i;
        state.set_selection(Some(selection));
    }
}

pub fn review_files(files: &[caelum_protocol::GitHubPullRequestFile]) -> Vec<FileDiff> {
    files
        .iter()
        .flat_map(|file| {
            let old = file.previous_path.as_deref().unwrap_or(&file.path);
            let old = if file.status == "added" {
                "/dev/null".into()
            } else {
                quoted("a", old)
            };
            let new = if file.status == "removed" {
                "/dev/null".into()
            } else {
                quoted("b", &file.path)
            };
            let patch = file.patch.as_deref().unwrap_or("");
            let mut parsed = diff::parse(&format!(
                "diff --git {} {}\n--- {old}\n+++ {new}\n{patch}\n",
                quoted("a", file.previous_path.as_deref().unwrap_or(&file.path)),
                quoted("b", &file.path)
            ));
            for diff in &mut parsed {
                diff.status = match file.status.as_str() {
                    "added" => diff::FileStatus::Added,
                    "removed" => diff::FileStatus::Deleted,
                    "renamed" => diff::FileStatus::Renamed,
                    "copied" => diff::FileStatus::Copied,
                    _ => diff::FileStatus::Modified,
                };

                diff.binary |= file.patch.is_none();
            }
            parsed
        })
        .collect()
}

pub fn patch_row(file: &FileDiff, at: diff::LineRef) -> Option<usize> {
    file.hunks
        .iter()
        .flat_map(|h| &h.lines)
        .position(|row| row.number(at.side) == Some(at.line))
}
