use super::Access;
use crate::{
    files, git,
    remote::shell::{quote, quote_args},
};
use caelum_protocol::{
    GitFileDiff, GitRepositoryStatus, ProjectSearchMatch, ProjectSearchMode, ProjectSearchResults,
};
use std::{cmp::Reverse, collections::BinaryHeap};

const CONTENT_SEARCH: &str = r#"import json,os,subprocess,sys
root,query=sys.argv[1:]
needle=query.casefold()
env=os.environ.copy()
env["GIT_TERMINAL_PROMPT"]="0"
command=["git","-C",root,"--literal-pathspecs","grep","--untracked","--exclude-standard","-n","-z","-I","-i","-F","-e",query,"--","."]
process=subprocess.Popen(command,stdout=subprocess.PIPE,stderr=subprocess.PIPE,env=env)
matches=[]
truncated=False
while True:
    record=process.stdout.readline(1024*1024+1)
    if not record:
        break
    oversized=len(record)>1024*1024 and not record.endswith(b"\n")
    while oversized and not record.endswith(b"\n"):
        record=process.stdout.readline(1024*1024+1)
        if not record:
            break
    if oversized:
        truncated=True
    fields=record.rstrip(b"\n").split(b"\0",2)
    if len(fields)!=3:
        continue
    path=fields[0].decode("utf-8","replace")
    number=fields[1].decode("ascii","ignore")
    line=fields[2].decode("utf-8","replace")
    folded=line.casefold()
    found=folded.find(needle)
    if found<0:
        continue
    if len(matches)==200:
        truncated=True
        process.kill()
        break
    offset=0
    source_index=None
    for index,char in enumerate(line):
        if offset==found:
            source_index=index
            break
        offset+=len(char.casefold())
        if offset>found:
            break
        if offset==found:
            source_index=index+1
            break
    if source_index is None:
        column=None
        start=0
    else:
        column=len(line[:source_index].encode("utf-16-le"))//2+1
        start=max(0,source_index-60)
    matches.append({"path":path,"line":int(number) if number.isdigit() else None,"column":column,"preview":line[start:start+240]})
process.communicate()
print(json.dumps({"matches":matches,"truncated":truncated},ensure_ascii=True))
"#;

fn file_matches(data: &[u8], query: &str) -> ProjectSearchResults {
    const LIMIT: usize = 200;
    let query = query.trim();
    let mut ranked = BinaryHeap::new();
    let mut truncated = false;
    for path in data.split(|b| *b == 0).filter(|p| !p.is_empty()) {
        let Ok(path) = std::str::from_utf8(path) else {
            continue;
        };
        let Some(score) = files::path_score(path, query) else {
            continue;
        };
        // The worst result is at the top: lowest score, then largest path.
        let candidate = (Reverse(score), path);
        if ranked.len() < LIMIT {
            ranked.push(candidate);
        } else {
            truncated = true;
            let mut worst = ranked.peek_mut().expect("full result set");
            if candidate < *worst {
                *worst = candidate;
            }
        }
    }
    let matches = ranked
        .into_sorted_vec()
        .into_iter()
        .map(|(_, path)| ProjectSearchMatch {
            path: path.into(),
            line: None,
            column: None,
            preview: None,
        })
        .collect();
    ProjectSearchResults {
        matches,
        truncated,
        skipped: 0,
    }
}

impl Access {
    async fn git(&self, args: &[&str], codes: &[i32]) -> Result<Vec<u8>, String> {
        self.git_output(args, codes, false).await
    }

    async fn git_output(
        &self,
        args: &[&str],
        codes: &[i32],
        include_branch: bool,
    ) -> Result<Vec<u8>, String> {
        let root = quote(&self.root);
        let args = quote_args(args.iter().copied());
        let branch = if include_branch {
            format!(
                "branch=$(git -C {root} branch --show-current) && printf '%s\\n' \"$branch\" && "
            )
        } else {
            String::new()
        };
        let script = format!(
            "test \"$(git -C {root} rev-parse --show-toplevel)\" = {root} && {branch}GIT_TERMINAL_PROMPT=0 GIT_OPTIONAL_LOCKS=0 LC_ALL=C.UTF-8 git -C {root} --literal-pathspecs {args}"
        );
        self.run(&script, 8 * 1024 * 1024, codes).await
    }
    pub(crate) async fn branch_context(&self) -> Result<git::GitBranchContext, String> {
        let branch = self.git(&["branch", "--show-current"], &[0]).await?;
        let branch = String::from_utf8(branch).map_err(|_| "Invalid VM branch")?;
        Ok(git::GitBranchContext {
            root: self.root.clone().into(),
            branch: (!branch.trim().is_empty()).then(|| branch.trim().into()),
        })
    }
    pub(super) async fn status(&self) -> Result<GitRepositoryStatus, String> {
        let data = self
            .git_output(git::PORCELAIN_STATUS_ARGS, &[0], true)
            .await?;
        let delimiter = data
            .iter()
            .position(|byte| *byte == b'\n')
            .ok_or("Invalid VM Git status response.")?;
        let (branch, status) = data.split_at(delimiter);
        let status = &status[1..];
        let branch = std::str::from_utf8(branch).map_err(|_| "Invalid VM branch.")?;
        let mut changes = git::parse_status(status).map_err(|e| e.to_string())?;
        self.stamps(&mut changes).await;
        Ok(GitRepositoryStatus {
            project_path: self.root.clone(),
            repository_root: Some(self.root.clone()),
            branch: (!branch.is_empty()).then(|| branch.into()),
            changes,
        })
    }
    pub(super) async fn diff(&self, path: &str) -> Result<GitFileDiff, String> {
        files::validate_relative_path(path).map_err(|e| e.to_string())?;
        let mut args = Vec::with_capacity(git::PORCELAIN_STATUS_ARGS.len() + 2);
        args.extend_from_slice(git::PORCELAIN_STATUS_ARGS);
        args.extend_from_slice(&["--", path]);
        let changes =
            git::parse_status(&self.git(&args, &[0]).await?).map_err(|e| e.to_string())?;
        let change = changes
            .iter()
            .find(|f| f.path == path)
            .ok_or("Not a changed file on the VM.")?;
        let read = async |extra: &[&str], paths: &[&str], codes: &[i32]| {
            let mut args = Vec::with_capacity(5 + extra.len() + paths.len());
            args.extend_from_slice(&["diff", "--no-ext-diff", "--no-textconv", "--color=never"]);
            args.extend_from_slice(extra);
            args.push("--");
            args.extend_from_slice(paths);
            self.git(&args, codes)
                .await
                .map(String::from_utf8_lossy_owned)
        };
        let target = [path];
        let untracked_paths = ["/dev/null", path];
        let untracked_fut = async {
            if change.index_status == "?" {
                read(&["--no-index"], &untracked_paths, &[0, 1]).await
            } else {
                Ok(String::new())
            }
        };
        let (staged, unstaged, untracked) = tokio::try_join!(
            read(&["--cached"], &target, &[0]),
            read(&[], &target, &[0]),
            untracked_fut,
        )?;
        Ok(GitFileDiff {
            path: path.into(),
            staged,
            unstaged,
            untracked,
        })
    }
    pub(super) async fn search(
        &self,
        query: &str,
        mode: ProjectSearchMode,
    ) -> Result<ProjectSearchResults, String> {
        if query.chars().count() > 256 || query.contains('\0') {
            return Err("Search query is too long or invalid.".into());
        }
        let mut result = ProjectSearchResults {
            matches: vec![],
            truncated: false,
            skipped: 0,
        };
        match mode {
            ProjectSearchMode::Files => {
                let data = self
                    .git(
                        &[
                            "ls-files",
                            "-z",
                            "--cached",
                            "--others",
                            "--exclude-standard",
                            "--deduplicate",
                        ],
                        &[0],
                    )
                    .await?;
                return Ok(file_matches(&data, query));
            }
            ProjectSearchMode::Content if !query.trim().is_empty() => {
                let root = quote(&self.root);
                let script = format!(
                    "cd -P {root} && python3 -c {} {root} {}",
                    quote(CONTENT_SEARCH),
                    quote(query)
                );
                let data = self.run(&script, 1024 * 1024, &[0]).await?;
                let response: serde_json::Value =
                    serde_json::from_slice(&data).map_err(|e| e.to_string())?;
                result.truncated = response["truncated"].as_bool().unwrap_or(false);
                for value in response["matches"].as_array().into_iter().flatten() {
                    result.matches.push(ProjectSearchMatch {
                        path: value["path"].as_str().unwrap_or_default().to_owned(),
                        line: value["line"]
                            .as_u64()
                            .and_then(|line| usize::try_from(line).ok()),
                        column: value["column"]
                            .as_u64()
                            .and_then(|column| usize::try_from(column).ok()),
                        preview: value["preview"].as_str().map(str::to_owned),
                    });
                }
            }
            _ => {}
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_search_keeps_late_better_matches_and_breaks_ties_by_path() {
        let mut data = b"\0\xff\0unrelated\0".to_vec();
        for n in (0..200).rev() {
            data.extend_from_slice(format!("src/{n:03}/note.rs\0").as_bytes());
        }
        assert!(!file_matches(&data, "note").truncated);
        data.extend_from_slice(b"note\0");
        let result = file_matches(&data, " note ");
        assert!(result.truncated);
        assert_eq!(result.matches.len(), 200);
        assert_eq!(result.matches[0].path, "note");
        assert_eq!(result.matches[1].path, "src/000/note.rs");
        assert_eq!(result.matches[199].path, "src/198/note.rs");
    }
}
