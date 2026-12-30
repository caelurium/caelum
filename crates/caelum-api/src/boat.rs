//! Boat checkouts must already be registered by Desktop. Never start a VM or
//! infer another checkout from a repository name in response to an API call.
use crate::{
    routes::{error, Request},
    Reply,
};
use caelum_core::application::{Binding, ProjectGroup, Provider, Workspace};
use serde_json::{json, Value};
use std::collections::BTreeMap;

pub(super) fn machines(app: &Workspace) -> impl Iterator<Item = Value> {
    let mut machines = BTreeMap::new();
    for (id, c) in &app.remote.saved.checkouts {
        if c.is_personal(id) {
            continue;
        }
        let path = Workspace::member_scope(id, Provider::Codex).project;
        if let (Some(m), Ok(Some(key))) = (c.machine(), app.project_machine(&path)) {
            machines.insert(key.clone(), json!({"id":key,"name":m.name,"host":"boat"}));
        }
    }
    machines.into_values()
}

pub(super) fn is_host(app: &Workspace, selector: &str) -> bool {
    // Registered IDs take precedence over display names. Keep unknown Boat
    // selectors on the Boat route unless a saved SSH name actually matches.
    selector.starts_with("boat:")
        && (!app
            .remote
            .saved
            .ssh_machines
            .values()
            .any(|m| m.name == selector)
            || roots(app, selector).next().is_some())
}

fn roots<'a>(app: &'a Workspace, host: &'a str) -> impl Iterator<Item = (&'a str, &'a str)> {
    app.remote
        .saved
        .checkouts
        .iter()
        .filter_map(move |(id, c)| {
            if c.is_personal(id) {
                return None;
            }
            let path = Workspace::member_scope(id, Provider::Codex).project;
            (app.project_machine(&path).ok()?? == host).then_some((id.as_str(), c.root.as_deref()?))
        })
}

fn resolve(app: &Workspace, host: &str, provider: Provider, path: &str) -> Result<String, Reply> {
    let mut ids = roots(app, host).filter(|(_, p)| *p == path);
    let Some((id, _)) = ids.next() else {
        return Err(error(409, &format!("Missing Boat checkout: {path}")));
    };
    if ids.next().is_some() || !app.can_open_vm_session(id) {
        return Err(error(
            409,
            &format!("Ambiguous or offline Boat checkout: {path}"),
        ));
    }
    Ok(Workspace::member_scope(id, provider).project)
}

pub(super) fn members(
    app: &Workspace,
    host: &str,
    provider: Provider,
    mut projects: Vec<Binding>,
) -> Result<Vec<Binding>, Reply> {
    for p in &mut projects {
        p.worktree = resolve(app, host, provider, &p.worktree)?;
    }
    Ok(projects)
}

pub(super) fn save(
    app: &mut Workspace,
    host: &str,
    name: &str,
    group: ProjectGroup,
) -> Result<Reply, Reply> {
    let mut result = json!(group);
    result["machine"] = json!(host);
    let worktree = resolve(app, host, Provider::Codex, &group.worktree)?;
    let projects = members(app, host, Provider::Codex, group.projects)?;
    app.save_project_group(name, ProjectGroup { worktree, projects })
        .map_err(|e| error(409, &e))?;
    Ok((200, result))
}

pub(super) fn dispatch(
    app: &mut Workspace,
    name: &str,
    host: &str,
    args: Value,
) -> Result<Reply, Reply> {
    let root = args["worktree"].as_str();
    if name == "ssh_worktrees_list" {
        let rows = roots(app, host)
            .filter(|(_, p)| root.is_none_or(|r| r == *p))
            .map(|(id, path)| {
                let checkout = &app.remote.saved.checkouts[id];
                json!({"path":path,"machine":host,"machine_name":checkout.machine().map(|m|&m.name),
                       "branch":checkout.branch(),"available":app.can_open_vm_session(id)})
            })
            .collect();
        return Ok((200, Value::Array(rows)));
    }
    if name != "ssh_sessions_create"
        || args.as_object().unwrap().keys().any(|k| {
            !matches!(
                k.as_str(),
                "machine" | "worktree" | "provider" | "group" | "projects" | "prompt"
            )
        })
    {
        return Err(error(
            409,
            "Boat supports registered worktrees, provider, group, projects and prompt only.",
        ));
    }
    let provider = match args["provider"].as_str() {
        Some("opencode") => Provider::OpenCode,
        Some("codex") => Provider::Codex,
        _ => return Err(error(400, "Choose Codex or OpenCode on Boat.")),
    };
    let project = resolve(app, host, provider, root.unwrap())?;
    let projects = args
        .get("projects")
        .map(|v| {
            let parsed =
                serde_json::from_value(v.clone()).map_err(|e| error(400, &e.to_string()))?;
            members(app, host, provider, parsed)
        })
        .transpose()?;
    let text = |k: &str| args[k].as_str().map(str::to_owned);
    Ok(Request::Create(
        caelum_core::application::Scope { project, provider },
        text("prompt"),
        text("group"),
        projects,
    )
    .apply(app))
}
