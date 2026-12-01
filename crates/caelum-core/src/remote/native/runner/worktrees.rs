use super::{paths, Access};
use std::process::Command;

impl Access {
    pub(crate) fn swarm_git(
        &self,
        path: &str,
        args: &[&str],
        index: Option<&str>,
    ) -> Result<Command, String> {
        if !self.runner || (path != self.root && paths::worker_suffix(&self.root, path).is_none()) {
            return Err("Git command outside the runner checkout.".into());
        }
        let env = index.map(|i| format!("GIT_INDEX_FILE={i}"));
        let mut command = vec!["-u", "GIT_INDEX_FILE"];
        command.extend(env.as_deref());
        command.extend([
            "GIT_TERMINAL_PROMPT=0",
            "git",
            "-C",
            path,
            "-c",
            "user.name=Caelum",
            "-c",
            "user.email=swarm@example.invalid",
        ]);
        command.extend_from_slice(args);
        Ok(self.invocation("env", &command).into_std())
    }

    fn git_text(&self, path: &str, args: &[&str], index: Option<&str>) -> Result<String, String> {
        let out = self
            .swarm_git(path, args, index)?
            .output()
            .map_err(|e| e.to_string())?;
        if !out.status.success() {
            return Err(format!(
                "Git {} failed on the runner ({}).",
                args[0], out.status
            ));
        }
        Ok(String::from_utf8_lossy(&out.stdout).trim_end().into())
    }

    pub(crate) fn verify_runner_path(&self, path: &str) -> Result<(), String> {
        if !self.runner {
            return Err("Not an OpenCode runner.".into());
        }
        if path == self.root {
            return Ok(());
        }
        let suffix = paths::worker_suffix(&self.root, path)
            .ok_or("Path is outside the runner’s swarm worktrees.")?;
        let repo = self.git_text(
            &self.root,
            &["rev-parse", "--path-format=absolute", "--git-common-dir"],
            None,
        )?;
        let checkout = self.git_text(
            path,
            &[
                "rev-parse",
                "--path-format=absolute",
                "--show-toplevel",
                "--git-common-dir",
                "--abbrev-ref",
                "HEAD",
            ],
            None,
        )?;
        if checkout != format!("{path}\n{repo}\nswarm/{suffix}") {
            return Err(
                "The worker checkout no longer matches its recorded branch and repository.".into(),
            );
        }
        Ok(())
    }

    pub(crate) fn provision_worker(&self, branch: &str, base: &str) -> Result<String, String> {
        let suffix = branch
            .strip_prefix("swarm/")
            .ok_or("Invalid worker branch")?;
        let path = paths::worker_path(&self.root, suffix)?;
        if !matches!(base.len(), 40 | 64) || !base.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("Invalid worker base commit.".into());
        }
        if self
            .io
            .block_on(self.exec("realpath", &["-m", "--", &path]))?
            .text()?
            .trim_end()
            != path
        {
            return Err("Worker checkout resolves outside the runner worktree directory.".into());
        }
        if self.io.block_on(self.exec("test", &["-e", &path]))?.code == 1 {
            self.git_text(
                &self.root,
                &[
                    "worktree",
                    "add",
                    "--no-track",
                    "-b",
                    branch,
                    "--",
                    &path,
                    base,
                ],
                None,
            )?;
        }
        self.verify_runner_path(&path)?;
        if self.git_text(&path, &["rev-parse", "HEAD"], None)? != base {
            return Err("Previously provisioned worker has moved from the pinned base.".into());
        }
        Ok(path)
    }

    pub(crate) fn worker_tree(&self, path: &str) -> Result<String, String> {
        self.verify_runner_path(path)?;
        let temp = self
            .io
            .block_on(self.exec("mktemp", &["-d", "--", "/tmp/caelum-swarm-XXXXXXXX"]))?
            .text()?
            .trim_end()
            .to_owned();
        if !temp
            .strip_prefix("/tmp/caelum-swarm-")
            .is_some_and(|t| t.len() == 8 && t.bytes().all(|b| b.is_ascii_alphanumeric()))
        {
            return Err("Invalid runner temporary directory.".into());
        }
        let index = format!("{temp}/index");
        let snapshot = (|| {
            self.git_text(path, &["read-tree", "HEAD"], Some(&index))?;
            self.git_text(path, &["add", "-A", "--", "."], Some(&index))?;
            self.git_text(path, &["write-tree"], Some(&index))
        })();
        let cleanup = self.io.block_on(self.exec("rm", &["-rf", "--", &temp]));
        let tree = snapshot?;
        cleanup?.text()?;
        Ok(tree)
    }
}
