use super::super::sessions::file_change_lines;
use super::*;

#[test]
fn line_counts_handle_patch_headers_context_and_full_file_contents() {
    for (kind, diff, additions, deletions) in [
        ("update", "--- a/file\n+++ b/file\n@@ -1,2 +1,3 @@\n context\n-old\n+++literal\n+\n\\ No newline at end of file\n@@ -9 +10 @@\n-old2\n+new2\n", 3, 2),
        ("add", "first\n\nlast", 3, 0),
        ("delete", "first\nlast\n", 0, 2),
        ("add", "", 0, 0),
        ("update", "Binary files a/file and b/file differ", 0, 0),
    ] {
        assert_eq!(
            file_change_lines(&json!({ "kind": { "type": kind }, "diff": diff })),
            LineChanges { additions, deletions }
        );
    }
}

#[test]
fn branch_details_skip_turns_but_public_details_keep_changes() {
    let directory = TestDirectory::new();
    let project_path = directory.project();
    fs::write(directory.0.join("requests.log"), "").unwrap();
    let provider = directory.provider();
    provider.list_sessions(&project_path).unwrap();
    fs::write(directory.0.join("requests.log"), "").unwrap();
    let details = provider
        .session_details_without_changes(&project_path, "thread-existing")
        .unwrap();
    assert_eq!(
        (details.branch.as_deref(), details.changes),
        (Some("feature/sidebar"), None)
    );
    assert_eq!(rpc_requests(&directory), ["thread/read"]);
    fs::write(directory.0.join("requests.log"), "").unwrap();
    let public = provider
        .session_details(&project_path, "thread-existing")
        .unwrap();
    assert_eq!(
        public.changes,
        Some(LineChanges {
            additions: 4,
            deletions: 1,
        })
    );
    assert_eq!(
        rpc_requests(&directory),
        ["thread/read", "thread/turns/list"]
    );
    fs::write(directory.0.join("requests.log"), "").unwrap();
    assert!(matches!(
        provider.session_details_without_changes(&project_path, "foreign-thread"),
        Err(CodexError::ThreadNotInProject)
    ));
    assert_eq!(rpc_requests(&directory), ["thread/list", "thread/read"]);
    provider.shutdown();
}

fn rpc_requests(directory: &TestDirectory) -> Vec<String> {
    fs::read_to_string(directory.0.join("requests.log"))
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}
