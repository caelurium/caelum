use super::{
    conflict, error, Binding, Endpoint, Machine, ProjectGroup, Provider, Reply, SshWorktree,
    Workspace,
};
use crate::routes::{summary, Request};
use caelum_core::remote::native::inspect_ssh_worktrees;
use serde_json::{json, Value};
use uuid::Uuid;

pub(super) fn check_members(members: &[Binding], trees: &[SshWorktree]) -> Result<(), Reply> {
    for member in members {
        if !trees
            .iter()
            .any(|t| t.available && t.path == member.worktree)
        {
            return Err(error(
                409,
                &format!(
                    "Missing or noncanonical SSH Git checkout: {}",
                    member.worktree
                ),
            ));
        }
    }
    Ok(())
}

impl Machine {
    pub(super) fn register_members(
        &self,
        app: &mut Workspace,
        provider: Provider,
        mut members: Vec<Binding>,
        trees: &[SshWorktree],
    ) -> Result<Vec<Binding>, Reply> {
        self.check(app)?;
        check_members(&members, trees)?;
        for member in &mut members {
            let tree = trees.iter().find(|t| t.path == member.worktree).unwrap();
            let id = match app.ssh_checkout_at(&self.id, &tree.path) {
                Some(id) => id.to_owned(),
                None => app
                    .register_ssh_checkout(&self.id, &tree.path, provider)
                    .map_err(conflict)?,
            };
            app.record_ssh_branch(&id, tree.branch.as_deref())
                .map_err(conflict)?;
            member.worktree = Workspace::member_scope(&id, provider).project;
        }
        Ok(members)
    }
}

impl Endpoint {
    pub(super) async fn ssh_projects(
        &self,
        machine: &Machine,
        provider: Provider,
        args: &Value,
    ) -> Result<Option<Vec<Binding>>, Reply> {
        let explicit = args
            .get("projects")
            .map(|v| serde_json::from_value(v.clone()))
            .transpose()
            .map_err(|e| error(400, &e.to_string()))?;
        let Some(name) = args["group"].as_str().map(str::to_owned) else {
            return Ok(explicit);
        };
        let root = args["worktree"].as_str().unwrap().to_owned();
        let machine = machine.clone();
        self.workspace(
            |_| false,
            move |app| {
                machine.check(app)?;
                let mut saved = app
                    .preferences
                    .project_groups
                    .get(&name)
                    .ok_or_else(|| error(404, "Unknown project group"))?
                    .clone();
                if explicit.is_some() {
                    saved.projects.clear();
                }
                let resolved = app
                    .resolve_group(&saved, Some(&machine.id), provider)
                    .map_err(conflict)?;
                let group = app.physical_group(&resolved.worktree, &resolved.projects);
                if group.worktree != root {
                    return Err(error(409, "Group primary does not match SSH worktree."));
                }
                Ok(Some(explicit.unwrap_or(group.projects)))
            },
        )
        .await
    }

    pub(crate) async fn save_ssh_group(
        &self,
        selector: String,
        name: String,
        group: ProjectGroup,
    ) -> Result<Reply, Reply> {
        let target = self
            .workspace(
                |r| matches!(r, Ok((200, _))),
                move |app| {
                    if crate::boat::is_host(app, &selector) {
                        return crate::boat::save(app, &selector, &name, group).map(Ok);
                    }
                    Ok(Err((Machine::resolve(app, &selector)?, name, group)))
                },
            )
            .await?;
        let (machine, name, group) = match target {
            Ok(reply) => return Ok(reply),
            Err(remote) => remote,
        };
        let paths = std::iter::once(group.worktree.clone())
            .chain(group.projects.iter().map(|p| p.worktree.clone()))
            .collect();
        let trees = inspect_ssh_worktrees(&machine.endpoint, paths, false)
            .await
            .map_err(conflict)?;
        let primary = trees
            .iter()
            .find(|t| t.available && t.path == group.worktree)
            .ok_or_else(|| error(409, "Missing or noncanonical SSH primary checkout."))?;
        let branch = primary.branch.clone();
        self.workspace(
            |_| true,
            move |app| {
                let projects = machine.register_members(
                    app,
                    Provider::Codex,
                    group.projects.clone(),
                    &trees,
                )?;
                let id = if let Some(id) = app.ssh_checkout_at(&machine.id, &group.worktree) {
                    id.to_owned()
                } else {
                    app.register_ssh_checkout(&machine.id, &group.worktree, Provider::Codex)
                        .map_err(conflict)?
                };
                app.record_ssh_branch(&id, branch.as_deref())
                    .map_err(conflict)?;
                app.save_project_group(
                    &name,
                    ProjectGroup {
                        worktree: Workspace::member_scope(&id, Provider::Codex).project,
                        projects,
                    },
                )
                .map_err(conflict)?;
                let mut result = json!(group);
                result["machine"] = json!(machine.id);
                Ok((200, result))
            },
        )
        .await
    }

    pub(crate) async fn update_projects(
        &self,
        id: Uuid,
        projects: Vec<Binding>,
    ) -> Result<Reply, Reply> {
        let local = projects.clone();
        let target = self
            .workspace(
                |r| matches!(r, Ok((200, _))),
                move |app| {
                    let session = app
                        .sessions
                        .iter()
                        .find(|s| s.local_id == id && !s.forgotten())
                        .ok_or_else(|| error(404, "Unknown session"))?;
                    let Some(host) = app
                        .project_machine(&session.scope.project)
                        .map_err(conflict)?
                    else {
                        return Ok(Ok(Request::Projects(id, local).apply(app)));
                    };
                    if host.starts_with("boat:") {
                        let members =
                            crate::boat::members(app, &host, session.scope.provider, local)?;
                        return Ok(Ok(Request::Projects(id, members).apply(app)));
                    }
                    Ok(Err((
                        Machine::resolve(app, &host)?,
                        session.scope.clone(),
                        session.projects.clone(),
                    )))
                },
            )
            .await?;
        let (machine, scope, previous) = match target {
            Ok(reply) => return Ok(reply),
            Err(remote) => remote,
        };
        scope
            .provider
            .validate_access(&projects)
            .map_err(conflict)?;
        let paths = projects.iter().map(|p| p.worktree.clone()).collect();
        let trees = if projects.is_empty() {
            vec![]
        } else {
            inspect_ssh_worktrees(&machine.endpoint, paths, false)
                .await
                .map_err(conflict)?
        };
        self.workspace(
            |_| true,
            move |app| {
                let i = app
                    .sessions
                    .iter()
                    .position(|s| {
                        s.local_id == id
                            && !s.forgotten()
                            && s.scope == scope
                            && s.projects == previous
                    })
                    .ok_or_else(|| error(409, "Session changed during SSH inspection."))?;
                let members = machine.register_members(app, scope.provider, projects, &trees)?;
                app.set_session_projects(i, members).map_err(conflict)?;
                Ok((200, summary(app, &app.sessions[i])))
            },
        )
        .await
    }
}
