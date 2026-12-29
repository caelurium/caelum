use super::*;
use caelum_protocol::{ProjectEntryKind, ProjectFileEntry, ProjectSearchMode};
use tempfile::tempdir;

fn project_in(directory: &Path) -> PathBuf {
    let path = directory.join("project");
    fs::create_dir(&path).unwrap();
    path
}

#[test]
fn image_reads_are_scoped_to_the_project() {
    let directory = tempdir().unwrap();
    let project = project_in(directory.path());
    fs::write(project.join("image.png"), b"\x89PNG\r\n\x1a\n").unwrap();
    assert!(read_image(&project, "image.png")
        .unwrap()
        .starts_with("data:image/png;base64,"));
    assert!(read_image(&project, "../image.png").is_err());
    #[cfg(unix)]
    {
        fs::write(directory.path().join("outside.png"), b"\x89PNG\r\n\x1a\n").unwrap();
        std::os::unix::fs::symlink(
            directory.path().join("outside.png"),
            project.join("escape.png"),
        )
        .unwrap();
        assert!(read_image(&project, "escape.png").is_err());
    }
}

#[test]
fn search_honors_ignore_files_and_excludes_git_metadata_even_when_including_ignored() {
    let directory = tempdir().unwrap();
    let project = project_in(directory.path());
    fs::create_dir_all(project.join(".git/info")).unwrap();
    fs::create_dir(project.join("vendor")).unwrap();
    fs::write(project.join(".gitignore"), "vendor/\n").unwrap();
    fs::write(project.join(".ignore"), "local.txt\n").unwrap();
    fs::write(project.join(".git/info/exclude"), "excluded.txt\n").unwrap();
    for path in [
        "visible.txt",
        ".hidden.txt",
        "vendor/generated.txt",
        "local.txt",
        "excluded.txt",
        ".git/private.txt",
    ] {
        fs::write(project.join(path), "searchable marker").unwrap();
    }
    for mode in [ProjectSearchMode::Files, ProjectSearchMode::Content] {
        let query = if mode == ProjectSearchMode::Files {
            ".txt"
        } else {
            "marker"
        };
        let mut paths = search_project(&project, query, mode, false)
            .unwrap()
            .matches
            .into_iter()
            .map(|item| item.path)
            .collect::<Vec<_>>();
        paths.sort();
        assert_eq!(paths, [".hidden.txt", "visible.txt"]);
        let included = search_project(&project, query, mode, true).unwrap();
        assert_eq!(included.matches.len(), 5);
        assert!(included
            .matches
            .iter()
            .all(|item| !item.path.starts_with(".git/")));
    }
}

#[test]
fn filename_search_is_fuzzy_case_insensitive_and_ranks_exact_names_first() {
    let directory = tempdir().unwrap();
    let project = project_in(directory.path());
    fs::create_dir(project.join("src")).unwrap();
    for path in [
        "App.tsx",
        "App.test.tsx",
        "src/Application.tsx",
        "README.md",
    ] {
        fs::write(project.join(path), "").unwrap();
    }
    let matches = search_project(&project, "APP.TSX", ProjectSearchMode::Files, false)
        .unwrap()
        .matches;
    assert_eq!(matches.len(), 3);
    assert_eq!(matches[0].path, "App.tsx");
    assert!(matches
        .iter()
        .all(|item| item.line.is_none() && item.preview.is_none()));
    let fuzzy = search_project(&project, "sApn", ProjectSearchMode::Files, false).unwrap();
    assert_eq!(fuzzy.matches[0].path, "src/Application.tsx");
}

#[test]
fn content_search_is_literal_with_unicode_editor_coordinates_and_bounded_previews() {
    let directory = tempdir().unwrap();
    let project = project_in(directory.path());
    fs::write(
        project.join("source.txt"),
        format!(
            "unmatched\r\n🚀éTeSt.*\r\n{}test.*{}\n",
            "é".repeat(300),
            "x".repeat(400)
        ),
    )
    .unwrap();
    fs::write(project.join("binary.bin"), b"test.*\0binary").unwrap();
    fs::write(project.join("invalid.bin"), [255, 254]).unwrap();
    let found = search_project(&project, "test.*", ProjectSearchMode::Content, false).unwrap();
    assert_eq!(found.matches.len(), 2);
    assert_eq!(
        (found.matches[0].line, found.matches[0].column),
        (Some(2), Some(4))
    );
    assert_eq!(found.matches[0].preview.as_deref(), Some("🚀éTeSt.*"));
    assert_eq!(found.matches[1].column, Some(301));
    assert_eq!(
        found.matches[1].preview.as_ref().unwrap().chars().count(),
        240
    );
    assert!(!found.truncated);
    assert_eq!(found.skipped, 0);
    assert!(
        search_project(&project, " test.*", ProjectSearchMode::Content, false)
            .unwrap()
            .matches
            .is_empty()
    );
    assert!(
        search_project(&project, "absent", ProjectSearchMode::Content, false)
            .unwrap()
            .matches
            .is_empty()
    );
}

#[test]
fn search_bounds_results_queries_and_large_file_content() {
    let directory = tempdir().unwrap();
    let project = project_in(directory.path());
    for index in 0..205 {
        fs::write(project.join(format!("entry-{index}.txt")), "marker\n").unwrap();
    }
    let page = list_directory(&project, "", 1, 3).unwrap();
    assert_eq!(page.total, 205);
    assert_eq!(page.next_offset, Some(4));
    assert_eq!(page.entries[0].name, "entry-1.txt");
    assert_eq!(page.entries[1].name, "entry-10.txt");
    assert_eq!(page.entries[2].name, "entry-100.txt");
    for mode in [ProjectSearchMode::Files, ProjectSearchMode::Content] {
        let query = if mode == ProjectSearchMode::Files {
            "entry"
        } else {
            "marker"
        };
        let result = search_project(&project, query, mode, false).unwrap();
        assert_eq!(result.matches.len(), 200);
        assert!(result.truncated);
        if mode == ProjectSearchMode::Files {
            for (index, found) in result.matches.iter().enumerate() {
                assert_eq!(found.path, format!("entry-{index}.txt"));
            }
        }
    }
    assert!(
        search_project(&project, "", ProjectSearchMode::Content, false)
            .unwrap()
            .matches
            .is_empty()
    );
    assert!(matches!(
        search_project(&project, &"x".repeat(257), ProjectSearchMode::Files, false),
        Err(FileBrowserError::QueryTooLong)
    ));
    fs::write(
        project.join("large.txt"),
        format!("{}tail-only", "x".repeat(MAX_TEXT_FILE_BYTES)),
    )
    .unwrap();
    let result = search_project(&project, "tail-only", ProjectSearchMode::Content, false).unwrap();
    assert!(result.matches.is_empty());
    assert!(result.truncated);
}

#[test]
fn content_search_validates_the_entire_preview_before_returning_matches() {
    let directory = tempdir().unwrap();
    let project = directory.path();
    let mut bytes = b"find me\n".to_vec();
    bytes.resize(16 * 1024, b'x');
    bytes.push(0);
    fs::write(project.join("nul"), &bytes).unwrap();
    *bytes.last_mut().unwrap() = 255;
    fs::write(project.join("invalid"), &bytes).unwrap();
    let prefix = "x".repeat(8190);
    fs::write(project.join("text"), format!("{prefix}find me find me\r\n")).unwrap();
    let result = search_project(project, "find me", ProjectSearchMode::Content, false).unwrap();
    assert_eq!(result.skipped, 0);
    assert!(!result.truncated);
    assert_eq!(result.matches.len(), 1);
    assert_eq!(result.matches[0].path, "text");
    assert_eq!(result.matches[0].column, Some(8191));
    assert_eq!(
        result.matches[0].preview.as_deref(),
        Some(&format!("{}find me find me", "x".repeat(60))[..])
    );
}

#[cfg(unix)]
#[test]
fn search_stays_inside_the_project_without_following_file_or_directory_symlinks() {
    use std::os::unix::fs::symlink;
    let directory = tempdir().unwrap();
    let project = project_in(directory.path());
    let outside = directory.path().join("outside");
    fs::create_dir(&outside).unwrap();
    fs::write(outside.join("private.txt"), "marker").unwrap();
    fs::write(project.join("inside.txt"), "marker").unwrap();
    symlink(&outside, project.join("linked-directory")).unwrap();
    symlink(outside.join("private.txt"), project.join("linked-file.txt")).unwrap();
    for mode in [ProjectSearchMode::Files, ProjectSearchMode::Content] {
        let query = if mode == ProjectSearchMode::Files {
            ".txt"
        } else {
            "marker"
        };
        let result = search_project(&project, query, mode, true).unwrap();
        assert_eq!(result.matches.len(), 1);
        assert_eq!(result.matches[0].path, "inside.txt");
    }
}

#[test]
fn lists_one_directory_level_with_directories_first_and_pagination() {
    let directory = tempdir().unwrap();
    let project = project_in(directory.path());
    fs::create_dir(project.join("z-folder")).unwrap();
    fs::create_dir(project.join("a-folder")).unwrap();
    fs::write(project.join("b.txt"), "b").unwrap();
    fs::write(project.join("a.txt"), "a").unwrap();
    fs::create_dir(project.join(".git")).unwrap();

    let first_page = list_directory(&project, "", 0, 2).unwrap();
    assert_eq!(first_page.total, 4);
    assert_eq!(first_page.entries[0].name, "a-folder");
    assert_eq!(first_page.entries[1].name, "z-folder");
    assert_eq!(first_page.next_offset, Some(2));

    let second_page = list_directory(&project, "", 2, 2).unwrap();
    assert_eq!(second_page.entries[0].name, "a.txt");
    assert_eq!(second_page.entries[0].size_bytes, Some(1));
    assert_eq!(second_page.entries[1].name, "b.txt");
    assert_eq!(second_page.next_offset, None);
    let empty = list_directory(&project, "", usize::MAX, 0).unwrap();
    assert_eq!(empty.total, 4);
    assert!(empty.entries.is_empty());
    assert_eq!(empty.next_offset, None);
}

#[test]
fn directory_pages_preserve_case_ties_unicode_and_provider_metadata() {
    let files = ["ä", "z", "a", "A", "Ä", "b"]
        .into_iter()
        .enumerate()
        .map(|(i, name)| ProjectFileEntry {
            name: name.into(),
            path: format!("src/{name}"),
            kind: ProjectEntryKind::File,
            size_bytes: Some(i as u64),
        })
        .collect::<Vec<_>>();
    let middle = directory_page(files.clone(), "src", 1, 4);
    assert_eq!(middle.total, 6);
    assert_eq!(middle.next_offset, Some(5));
    assert_eq!(
        middle.entries,
        [
            files[2].clone(),
            files[5].clone(),
            files[1].clone(),
            files[4].clone()
        ]
    );
    let first = directory_page(files, "src", 0, 0);
    assert_eq!(first.entries.len(), 1);
    assert_eq!(first.entries[0].name, "A");
}

#[test]
fn nested_directory_listing_and_file_read_are_project_scoped() {
    let directory = tempdir().unwrap();
    let project = project_in(directory.path());
    fs::create_dir(project.join("src")).unwrap();
    fs::write(project.join("src/main.rs"), "fn main() {}\n").unwrap();

    let listing = list_directory(&project, "src", 0, DEFAULT_DIRECTORY_PAGE_SIZE).unwrap();
    assert_eq!(listing.entries.len(), 1);
    assert_eq!(listing.entries[0].path, "src/main.rs");
    assert_eq!(listing.entries[0].kind, ProjectEntryKind::File);

    let content = read_text_file(&project, "src/main.rs").unwrap();
    assert_eq!(content.content, "fn main() {}\n");
    assert!(!content.truncated);
}

#[test]
fn large_text_files_return_a_bounded_preview() {
    let directory = tempdir().unwrap();
    let project = project_in(directory.path());
    fs::write(
        project.join("large.txt"),
        vec![b'x'; MAX_TEXT_FILE_BYTES + 32],
    )
    .unwrap();

    let content = read_text_file(&project, "large.txt").unwrap();
    assert_eq!(content.content.len(), MAX_TEXT_FILE_BYTES);
    assert!(content.truncated);
    assert_eq!(content.size_bytes, (MAX_TEXT_FILE_BYTES + 32) as u64);
}

#[test]
fn truncated_text_preview_ends_at_a_valid_utf8_boundary() {
    let directory = tempdir().unwrap();
    let project = project_in(directory.path());
    let mut bytes = vec![b'a'; MAX_TEXT_FILE_BYTES - 1];
    bytes.extend_from_slice("€".as_bytes());
    fs::write(project.join("boundary.txt"), bytes).unwrap();

    let content = read_text_file(&project, "boundary.txt").unwrap();
    assert!(content.truncated);
    assert_eq!(content.content.len(), MAX_TEXT_FILE_BYTES - 1);
    assert!(content.content.is_char_boundary(content.content.len()));
}

#[test]
fn rejects_binary_files_and_paths_outside_the_project() {
    let directory = tempdir().unwrap();
    let project = project_in(directory.path());
    fs::write(project.join("binary.bin"), [0, 1, 2]).unwrap();
    fs::write(directory.path().join("outside.txt"), "outside").unwrap();

    assert!(matches!(
        read_text_file(&project, "binary.bin"),
        Err(FileBrowserError::NotTextFile(_))
    ));
    assert!(matches!(
        read_text_file(&project, "../outside.txt"),
        Err(FileBrowserError::InvalidPath(_))
    ));
    assert!(matches!(
        list_directory(&project, "missing", 0, 10),
        Err(FileBrowserError::Project(ProjectError::Resolve { .. }))
    ));
}

#[test]
fn reads_external_text_files_and_rejects_relative_or_parent_paths() {
    let directory = tempdir().unwrap();
    let plan = directory.path().join("implementation_plan.md");
    fs::write(&plan, "# Plan\n\nStep 1\n").unwrap();

    let content = read_external_text_file(&plan).unwrap();
    assert_eq!(content.path, plan.to_string_lossy());
    assert_eq!(content.content, "# Plan\n\nStep 1\n");
    assert!(!content.truncated);

    assert!(matches!(
        read_external_text_file("relative/plan.md"),
        Err(FileBrowserError::InvalidPath(_))
    ));
    assert!(matches!(
        read_external_text_file(directory.path().join("../implementation_plan.md")),
        Err(FileBrowserError::InvalidPath(_))
    ));
}

#[cfg(unix)]
#[test]
fn rejects_symlinks_that_escape_the_project() {
    use std::os::unix::fs::symlink;

    let directory = tempdir().unwrap();
    let project = project_in(directory.path());
    let outside = directory.path().join("outside.txt");
    fs::write(&outside, "outside").unwrap();
    symlink(&outside, project.join("outside-link.txt")).unwrap();

    assert!(matches!(
        read_text_file(&project, "outside-link.txt"),
        Err(FileBrowserError::Project(
            ProjectError::OutsideProject { .. }
        ))
    ));
}
