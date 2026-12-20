//! Saved SSH destinations only. Discovery and Git creation use a short-lived
//! master; provider operations go through Desktop's normal native connection.
use super::{
    routes::{error, summary},
    Endpoint, Reply,
};
use caelum_core::{
    application::{Provider, Workspace},
    remote::{
        native::{add_ssh_worktree, inspect_ssh_worktrees, SshWorktree},
        SshMachine,
    },
};
use serde_json::{json, Value};

/// Shared by the OpenAPI document and the stdio tool definitions.
pub fn ssh_schema(name: &str) -> Value {
    let text = json!({"type":"string","minLength":1});
    let mut fields = json!({
        "machine":{"type":"string","minLength":1,"description":"Saved SSH machine ID or unique name from machines_list"},
        "worktree":{"type":"string","description":"Absolute Git checkout root on the SSH machine","pattern":"^/"}
    });
    let required = match name {
        "ssh_sessions_create" => {
            fields["provider"] = json!({"type":"string","enum":["opencode","codex"]});
            for key in [
                "model",
                "effort",
                "variant",
                "title",
                "prompt",
                "expected_branch",
            ] {
                fields[key] = text.clone();
            }
            json!(["machine", "worktree", "provider"])
        }
        "worktrees_create" => {
            fields["base"] = text.clone();
            fields["branch"] = text;
            json!(["machine", "worktree", "base", "branch"])
        }
        _ => json!(["machine"]),
    };
    json!({"type":"object","required":required,"properties":fields,"additionalProperties":false})
}

fn conflict(reason: String) -> Reply {
    error(409, &reason)
}

#[derive(Clone)]
struct Machine {
    id: String,
    endpoint: SshMachine,
}

impl Machine {
    fn resolve(app: &Workspace, name: &str) -> Result<Self, Reply> {
        let machines = &app.remote.saved.ssh_machines;
        let (id, endpoint) = if let Some(entry) = machines.get_key_value(name) {
            entry
        } else {
            let mut matches = machines.iter().filter(|(_, m)| m.name == name);
            let entry = matches
                .next()
                .ok_or_else(|| error(404, "Unknown SSH machine. Use machines_list."))?;
            if matches.next().is_some() {
                return Err(error(
                    409,
                    "Ambiguous SSH machine name. Use its ID from machines_list.",
                ));
            }
            entry
        };
        Ok(Self {
            id: id.clone(),
            endpoint: endpoint.clone(),
        })
    }

    fn check(&self, app: &Workspace) -> Result<(), Reply> {
        if app.remote.saved.ssh_machines.get(&self.id) != Some(&self.endpoint) {
            return Err(error(
                409,
                "SSH machine changed or was removed. Check machines_list.",
            ));
        }
        Ok(())
    }

    fn row(&self, tree: SshWorktree) -> Value {
        json!({"machine":self.id,"machine_name":self.endpoint.name,"path":tree.path,
            "branch":tree.branch,"available":tree.available})
    }
}

fn check_branch(expected: Option<&str>, actual: Option<&str>) -> Result<(), Reply> {
    if let Some(expected) = expected.filter(|b| Some(*b) != actual) {
        return Err(error(
            409,
            &format!(
                "Expected branch {expected}, found {}. Choose the matching worktree.",
                actual.unwrap_or("detached HEAD")
            ),
        ));
    }
    Ok(())
}

impl Endpoint {
    pub(super) async fn ssh(&self, path: &str, body: &[u8]) -> Result<Reply, Reply> {
        let name = match path {
            "/api/ssh/worktrees" => "ssh_worktrees_list",
            "/api/ssh/worktrees/create" => "worktrees_create",
            "/api/ssh/sessions" => "ssh_sessions_create",
            _ => return Err(error(404, "Unknown SSH route")),
        };
        let args: Value = serde_json::from_slice(body).map_err(|_| error(400, "Expected JSON"))?;
        let schema = ssh_schema(name);
        for key in schema["required"].as_array().unwrap() {
            if args.get(key.as_str().unwrap()).is_none() {
                return Err(error(400, &format!("Missing {key}")));
            }
        }
        for (key, value) in args.as_object().unwrap() {
            if schema["properties"].get(key).is_none()
                || value
                    .as_str()
                    .is_none_or(|s| s.trim().is_empty() || s.contains('\0'))
            {
                return Err(error(
                    400,
                    &format!("Unknown or invalid SSH argument: {key}"),
                ));
            }
        }
        let selector = args["machine"].as_str().unwrap().to_owned();
        let root = args["worktree"].as_str();
        let discover = root.is_none();
        let (machine, mut roots) = self
            .workspace(
                |_| false,
                move |app| {
                    let machine = Machine::resolve(app, &selector)?;
                    let roots = app
                        .remote
                        .saved
                        .checkouts
                        .values()
                        .filter(|c| discover && c.ssh_machine_id() == Some(&machine.id))
                        .map(|c| {
                            c.root
                                .clone()
                                .unwrap_or_else(|| c.source.repository.clone())
                        })
                        .collect::<std::collections::BTreeSet<_>>();
                    Ok((machine, roots))
                },
            )
            .await?;
        if name == "worktrees_create" {
            let tree = add_ssh_worktree(
                &machine.endpoint,
                root.unwrap(),
                args["base"].as_str().unwrap(),
                args["branch"].as_str().unwrap(),
            )
            .await
            .map_err(conflict)?;
            return self
                .workspace(
                    |_| true,
                    move |app| {
                        machine.check(app)?;
                        let id = app
                            .register_ssh_checkout(&machine.id, &tree.path, Provider::OpenCode)
                            .map_err(conflict)?;
                        app.record_ssh_branch(&id, tree.branch.as_deref())
                            .map_err(conflict)?;
                        Ok((201, machine.row(tree)))
                    },
                )
                .await;
        }
        roots.extend(root.map(str::to_owned));
        let mut trees = inspect_ssh_worktrees(&machine.endpoint, roots, discover)
            .await
            .map_err(conflict)?;
        if name == "ssh_worktrees_list" {
            return Ok((
                200,
                Value::Array(trees.into_iter().map(|t| machine.row(t)).collect()),
            ));
        }
        let tree = trees.pop().filter(|t| t.available)
            .ok_or_else(|| error(409, "Not an available SSH Git checkout. Use its absolute top-level path from worktrees_list."))?;
        check_branch(args["expected_branch"].as_str(), tree.branch.as_deref())?;
        let provider = match args["provider"].as_str() {
            Some("opencode") => Provider::OpenCode,
            Some("codex") => Provider::Codex,
            _ => return Err(error(400, "Choose opencode or codex on this SSH machine.")),
        };
        if args.get("effort").is_some() && args.get("variant").is_some() {
            return Err(error(400, "Use either effort or variant, not both."));
        }
        let target = machine.clone();
        let root = tree.path.clone();
        let probe = self
            .workspace(
                |_| true,
                move |app| {
                    target.check(app)?;
                    app.probe_ssh_session(&target.id, &root, provider)
                        .map_err(conflict)
                },
            )
            .await?;
        let launch = probe
            .await
            .map_err(|_| error(503, "SSH connection closed."))?
            .map_err(conflict)?;
        self.workspace(
            |_| true,
            move |app| {
                machine.check(app)?;
                if !launch.matches(app, &machine.id, &tree.path) {
                    return Err(error(409, "SSH checkout changed or was removed."));
                }
                check_branch(args["expected_branch"].as_str(), launch.branch())?;
                let i = launch
                    .start(
                        app,
                        args["model"].as_str(),
                        args["effort"].as_str().or(args["variant"].as_str()),
                        args["title"].as_str(),
                        args["prompt"].as_str(),
                    )
                    .map_err(conflict)?;
                Ok((201, summary(app, &app.sessions[i])))
            },
        )
        .await
    }
}
