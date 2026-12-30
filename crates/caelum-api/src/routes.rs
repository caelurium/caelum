use caelum_core::application::{
    Binding, EntryKind, ProjectGroup, Provider, Scope, Session, Workspace,
};
use hyper::{Method, Uri};
use serde_json::{json, Value};
use uuid::Uuid;

use super::{Endpoint, Reply};

pub(super) enum Request {
    Machines,
    List,
    Get(Uuid),
    Create(Scope, Option<String>, Option<String>, Option<Vec<Binding>>),
    Archive(Uuid, bool),
    Projects(Uuid, Vec<Binding>),
    Groups,
    Save(String, ProjectGroup),
    SaveSsh(String, String, ProjectGroup),
    Delete(String),
    Prompt(Uuid, String),
    Messages(Uuid, Page),
    Worktrees,
}

pub(super) enum Page {
    Offset(usize),
    Cursor(String),
}

pub(super) fn error(code: u16, message: &str) -> Reply {
    (code, json!({"error":message}))
}

impl Request {
    pub fn parse(method: &Method, uri: &Uri, body: &[u8]) -> Result<Self, Reply> {
        let path: Vec<_> = uri.path().split('/').collect();
        let missing = || error(404, "Unknown route or session");
        let id = |s: &str| Uuid::parse_str(s).map_err(|_| missing());
        if let ("POST", ["", "api", "sessions", s, "archive"]) = (method.as_str(), path.as_slice())
        {
            let id = id(s)?;
            if body.is_empty() {
                return Ok(Self::Archive(id, true));
            }
            let fields: serde_json::Map<_, _> =
                serde_json::from_slice(body).map_err(|_| error(400, "Expected a JSON object"))?;
            let archived = match fields.get("archived") {
                None if fields.is_empty() => true,
                Some(Value::Bool(value)) if fields.len() == 1 => *value,
                _ => return Err(error(400, "Expected only an archived boolean")),
            };
            return Ok(Self::Archive(id, archived));
        }
        let data: Value = if method == Method::POST {
            serde_json::from_slice(body).map_err(|_| error(400, "Expected JSON"))?
        } else {
            Value::Null
        };
        let text = |key: &str| {
            data[key]
                .as_str()
                .filter(|s| !s.trim().is_empty())
                .map(str::to_owned)
                .ok_or_else(|| error(400, &format!("Expected nonempty {key}")))
        };
        match (method.as_str(), path.as_slice()) {
            ("GET", ["", "api", "groups"]) => Ok(Self::Groups),
            ("POST", ["", "api", "groups"]) => {
                let name = text("name")?;
                let group = serde_json::from_value(data["group"].clone())
                    .map_err(|e| error(400, &e.to_string()))?;
                Ok(if data.get("machine").is_some() {
                    Self::SaveSsh(text("machine")?, name, group)
                } else {
                    Self::Save(name, group)
                })
            }
            ("POST", ["", "api", "groups", "delete"]) => Ok(Self::Delete(text("name")?)),
            ("POST", ["", "api", "sessions", s, "projects"]) => Ok(Self::Projects(
                id(s)?,
                serde_json::from_value(data["projects"].clone())
                    .map_err(|e| error(400, &e.to_string()))?,
            )),
            ("GET", ["", "api", "sessions"]) => Ok(Self::List),
            ("GET", ["", "api", "machines"]) => Ok(Self::Machines),
            ("GET", ["", "api", "worktrees"]) => Ok(Self::Worktrees),
            ("GET", ["", "api", "sessions", s]) => Ok(Self::Get(id(s)?)),
            ("GET", ["", "api", "sessions", s, "messages"]) => {
                let page = match uri.query() {
                    None => Page::Offset(0),
                    Some(q) => match q.split_once('=') {
                        Some(("offset", n)) => {
                            Page::Offset(n.parse().map_err(|_| error(400, "Expected offset"))?)
                        }
                        Some(("cursor", c)) if !c.is_empty() && !c.contains('&') => {
                            Page::Cursor(c.to_owned())
                        }
                        _ => return Err(error(400, "Expected either cursor or offset")),
                    },
                };
                Ok(Self::Messages(id(s)?, page))
            }
            ("POST", ["", "api", "sessions", s, "prompt"]) => {
                Ok(Self::Prompt(id(s)?, text("prompt")?))
            }
            ("POST", ["", "api", "sessions"]) => {
                if data.as_object().is_some_and(|o| {
                    o.keys().any(|k| {
                        !matches!(
                            k.as_str(),
                            "worktree" | "provider" | "prompt" | "projects" | "group"
                        )
                    })
                }) {
                    return Err(error(
                        400,
                        "Use /api/ssh/sessions with a saved machine for remote launch options.",
                    ));
                }
                let project = text("worktree")?;
                let provider = Provider::ALL
                    .into_iter()
                    .find(|p| data["provider"] == p.as_str())
                    .ok_or_else(|| error(400, "Unknown provider"))?;
                let prompt = data.get("prompt").map(|_| text("prompt")).transpose()?;
                let group = data.get("group").map(|_| text("group")).transpose()?;
                let projects = data
                    .get("projects")
                    .map(|v| serde_json::from_value(v.clone()))
                    .transpose()
                    .map_err(|e| error(400, &e.to_string()))?;
                Ok(Self::Create(
                    Scope { project, provider },
                    prompt,
                    group,
                    projects,
                ))
            }
            _ => Err(missing()),
        }
    }

    pub fn apply(self, app: &mut Workspace) -> Reply {
        let id = match self {
            Self::Machines => return (200, Value::Array(app.remote.saved.ssh_machines.iter()
                .map(|(id,m)| json!({"id":id,"name":m.name,"address":m.display_address()})).chain(crate::boat::machines(app)).collect())),
            Self::List => return (200, Value::Array(app.sessions.iter().filter(|s| !s.forgotten())
                .map(|s| summary(app,s)).collect())),
            Self::Worktrees => return (200, Value::Array(app.projects.iter().map(|p|
                json!({"path":p.path,"project":app.group_path(&p.path),"available":app.checkout_available(&p.path)})
            ).collect())),
            Self::Groups => {
                let mut groups=json!({});
                for (name,group) in &app.preferences.project_groups {
                    let mut row=json!(app.physical_group(&group.worktree,&group.projects));
                    if let Ok(Some(machine))=app.project_machine(&group.worktree){row["machine"]=json!(machine);}
                    groups[name]=row;
                }
                return (200,groups);
            }
            Self::SaveSsh(..) => return error(409,"SSH inspection required"),
            Self::Save(name,group) => return match app.save_project_group(&name,group) {
                Ok(()) => (200,json!(app.preferences.project_groups[&name])),
                Err(e) => error(409,&e)
            },
            Self::Delete(name) => return match app.preferences.project_groups.remove(&name) {
                Some(_) => (200,json!({"deleted":name})),
                None => error(404,"Unknown project group")
            },
            Self::Create(scope,prompt,group,projects) => {
                let mut bindings = projects;
                if let Some(name) = group {
                    let Some(saved) = app.preferences.project_groups.get(&name) else { return error(404,"Unknown project group") };
                    let mut saved=saved.clone();
                    if bindings.is_some(){saved.projects.clear();}
                    let machine=match app.project_machine(&scope.project){Ok(m)=>m,Err(e)=>return error(409,&e)};
                    let group=match app.resolve_group(&saved,machine.as_deref(),scope.provider){Ok(g)=>g,Err(e)=>return error(409,&e)};
                    if group.worktree != scope.project { return error(409,"Group primary does not match worktree"); }
                    bindings.get_or_insert(group.projects);
                }
                if let Some(projects) = &bindings {
                    if let Err(e) = app.validate_projects(&scope,projects) { return error(409,&e); }
                }
                return create(app,scope,prompt,bindings);
            }
            Self::Archive(id, archived) => return match archive(app, id, archived) {
                Ok(Archive::Updated(summary)) => (200, summary),
                Ok(Archive::Pending(_)) => (202, Value::Null),
                Err(reply) => reply,
            },
            Self::Get(id) | Self::Messages(id,_) | Self::Prompt(id,_) | Self::Projects(id,_) => id,
        };
        let i = match session_index(app, id) {
            Ok(i) => i,
            Err(reply) => return reply,
        };
        match self {
            Self::Projects(_, projects) => match app.set_session_projects(i, projects) {
                Ok(()) => (200, summary(app, &app.sessions[i])),
                Err(e) => error(409, &e),
            },
            Self::Messages(_, page) => messages(app, i, page),
            Self::Prompt(_, prompt) => match app.send_background(i, prompt) {
                Ok(()) => (202, summary(app, &app.sessions[i])),
                Err(reason) => error(409, &reason),
            },
            _ => (200, summary(app, &app.sessions[i])),
        }
    }
}

fn session_index(app: &Workspace, id: Uuid) -> Result<usize, Reply> {
    app.sessions
        .iter()
        .position(|s| s.local_id == id && !s.forgotten())
        .ok_or_else(|| error(404, "Unknown session"))
}

enum Archive {
    Updated(Value),
    Pending(tokio::sync::oneshot::Receiver<Result<(), String>>),
}

fn archive(app: &mut Workspace, id: Uuid, archived: bool) -> Result<Archive, Reply> {
    let i = session_index(app, id)?;
    match app.archive_background(i, archived) {
        Ok(None) => Ok(Archive::Updated(summary(app, &app.sessions[i]))),
        Ok(Some(wait)) => Ok(Archive::Pending(wait)),
        Err(reason) => Err(error(409, reason)),
    }
}

impl Endpoint {
    pub(super) async fn archive(&self, id: Uuid, archived: bool) -> Result<Reply, Reply> {
        let wait = match self
            .workspace(|_| true, move |app| archive(app, id, archived))
            .await?
        {
            Archive::Updated(summary) => return Ok((200, summary)),
            Archive::Pending(wait) => wait,
        };
        tokio::time::timeout(std::time::Duration::from_secs(60), wait)
            .await
            .map_err(|_| {
                error(
                    504,
                    "Archive timed out. Check the session status before retrying.",
                )
            })?
            .map_err(|_| error(409, "Session changed during archive"))?
            .map_err(|reason| error(409, &reason))?;
        self.workspace(
            |_| false,
            move |app| {
                let session = &app.sessions[session_index(app, id)?];
                if session.archived() != archived {
                    return Err(error(409, "Session visibility changed again"));
                }
                Ok((200, summary(app, session)))
            },
        )
        .await
    }
}

fn create(
    app: &mut Workspace,
    scope: Scope,
    prompt: Option<String>,
    projects: Option<Vec<Binding>>,
) -> Reply {
    if let Some(id) = caelum_core::remote::native::checkout_id(&scope.project) {
        if !scope.project.starts_with("boat://") || !app.can_open_vm_session(id) {
            return error(409, "Use a ready machine checkout");
        }
        if let Err(e) = app.validate_projects(&scope, projects.as_deref().unwrap_or_default()) {
            return error(409, &e);
        }
    } else if !app.checkout_available(&scope.project)
        || !app
            .available_providers(Some(&scope.project))
            .contains(&scope.provider)
    {
        return error(409, "Unavailable worktree or provider");
    }
    let i = app.new_background_session(scope);
    if let Some(projects) = projects {
        if let Err(e) = app.set_session_projects(i, projects) {
            app.sessions.pop();
            return error(409, &e);
        }
    }
    if let Some(prompt) = prompt {
        if let Err(reason) = app.send_background(i, prompt) {
            app.sessions.pop();
            return error(409, &reason);
        }
    }
    (201, summary(app, &app.sessions[i]))
}

pub(super) fn summary(app: &Workspace, s: &Session) -> Value {
    let failure = s
        .error
        .as_deref()
        .or_else(|| s.conversation.failure.notice().map(|n| n.message.as_str()));
    let status = if s.archived() {
        "archived"
    } else if app.needs_input(s) {
        "needs_input"
    } else if failure.is_some() {
        "error"
    } else if s.disconnected {
        "disconnected"
    } else if s.working() {
        "working"
    } else if s.loading_transcript() {
        "loading"
    } else if s.queue_paused() {
        "paused"
    } else if !s.queue.is_empty() || !s.inbox.items.is_empty() {
        "queued"
    } else {
        "idle"
    };
    let machine = app.project_machine(&s.scope.project).ok().flatten();
    let members = s
        .projects
        .iter()
        .flatten()
        .map(|binding| {
            let path = &binding.worktree;
            let branch = app
                .services
                .checkouts
                .get(path)
                .and_then(|c| c.git.as_ref())
                .map(|g| g.branch.as_deref())
                .unwrap_or_else(|| app.native_checkout(path).and_then(|c| c.branch()));
            json!({"worktree":app.checkout_directory(path),"branch":branch,"access":binding.access})
        })
        .collect::<Vec<_>>();
    json!({"id":s.local_id.to_string(),"title":s.title,"provider":s.scope.provider.as_str(),
        "projects":app.physical_group(&s.scope.project,s.projects.as_deref().unwrap_or_default()).projects,
        "project_status":members,
        "machine":machine,"machine_name":machine.as_ref().and_then(|id|app.remote.saved.ssh_machines.get(id)).map(|m| &m.name).or_else(||app.native_checkout(&s.scope.project)?.machine().map(|m|&m.name)),
        "branch":app.session_branch(s),"model":s.options.model,"effort":s.options.effort,
        "worktree":app.checkout_directory(&s.scope.project),"status":status,"error":failure,
        "queued":s.queue.len()+s.inbox.items.len()})
}

fn messages(app: &mut Workspace, i: usize, page: Page) -> Reply {
    let s = &app.sessions[i];
    let entries = s.contiguous_history();
    let end = match &page {
        Page::Offset(offset) => entries.len().saturating_sub(*offset),
        Page::Cursor(cursor) => match s.history_before(cursor) {
            Some(older) => older.len(),
            None => return error(409, "Invalid or stale history cursor for this session"),
        },
    };
    if !s.loaded() || (end == 0 && s.next_cursor().is_some()) {
        if let Some(reason) = &s.error {
            return error(409, reason);
        }
        if !s.loading_transcript() {
            if s.loaded() {
                app.older(i);
            } else {
                app.refresh_session(i);
            }
        }
        return if app.sessions[i].loading_transcript() {
            let retry = match page {
                Page::Offset(offset) => json!({"status":"loading","offset":offset}),
                Page::Cursor(cursor) => json!({"status":"loading","cursor":cursor}),
            };
            (202, retry)
        } else {
            error(409, "History unavailable")
        };
    }
    let start = end.saturating_sub(50);
    let messages:Vec<_>=entries[start..end].iter().map(|e|{
        let kind=match e.kind() {
            EntryKind::User=>"user", EntryKind::Assistant=>"assistant",
            EntryKind::Tool=>"tool", EntryKind::Compaction=>"compaction",
            EntryKind::Status=>"status", EntryKind::Reasoning=>"reasoning",
        };
        json!({"id":s.transcript_id(e),"kind":kind,"text":e.text,"name":e.name,"output":e.output,"complete":e.complete()})
    }).collect();
    let more = start > 0 || s.next_cursor().is_some();
    let next_offset = more.then_some(entries.len() - start);
    let next_cursor = more.then(|| s.transcript_cursor(&entries[start]));
    let mut body = serde_json::Map::new();
    body.insert("messages".into(), Value::Array(messages));
    body.insert("next_offset".into(), json!(next_offset));
    body.insert("next_cursor".into(), json!(next_cursor));
    (200, Value::Object(body))
}

pub(super) fn spec() -> Value {
    let mut paths = json!({});
    for (method, path, name, code) in [
        ("get", "/api/info", "info", "200"),
        ("get", "/api/sessions", "sessions_list", "200"),
        ("get", "/api/groups", "groups_list", "200"),
        ("post", "/api/groups", "groups_save", "200"),
        ("post", "/api/groups/delete", "groups_delete", "200"),
        (
            "post",
            "/api/sessions/{id}/projects",
            "sessions_projects",
            "200",
        ),
        ("post", "/api/sessions", "sessions_create", "201"),
        ("get", "/api/sessions/{id}", "sessions_status", "200"),
        (
            "post",
            "/api/sessions/{id}/archive",
            "sessions_archive",
            "200",
        ),
        ("get", "/api/sessions/{id}/messages", "sessions_read", "200"),
        ("post", "/api/sessions/{id}/prompt", "sessions_send", "202"),
        ("get", "/api/worktrees", "worktrees_list", "200"),
        ("get", "/api/machines", "machines_list", "200"),
        ("post", "/api/ssh/worktrees", "ssh_worktrees_list", "200"),
        (
            "post",
            "/api/ssh/worktrees/create",
            "worktrees_create",
            "201",
        ),
        ("post", "/api/ssh/sessions", "ssh_sessions_create", "201"),
        ("get", "/api/events", "events", "200"),
    ] {
        let mut op = json!({"operationId":name,"responses":{(code):{"description":"Success"},
            "default":{"description":"Request failed"}}});
        if path.contains("{id}") {
            op["parameters"] = json!([{"name":"id","in":"path","required":true,"schema":{"type":"string","format":"uuid"}}]);
        }
        if name == "sessions_read" {
            op["description"] = json!("Pass next_cursor as cursor for older messages until null. Use either cursor or the legacy live-tail offset.");
            op["parameters"].as_array_mut().unwrap().push(
                json!({"name":"cursor","in":"query","schema":{"type":"string","minLength":1}}),
            );
            op["parameters"].as_array_mut().unwrap().push(
                json!({"name":"offset","in":"query","schema":{"type":"integer","minimum":0}}),
            );
            op["responses"]["202"] =
                json!({"description":"History loading; retry the same cursor or offset"});
            op["responses"]["409"] =
                json!({"description":"Invalid or stale history cursor, or history unavailable"});
        }
        if method == "post" {
            let mut schema = json!({"type":"object","required":["prompt"],"properties":{"prompt":{"type":"string","minLength":1}}});
            if path.starts_with("/api/ssh/") {
                schema = super::ssh_schema(name);
            } else if name == "groups_save" {
                schema = json!({"type":"object","required":["name","group"],"properties":{"name":{"type":"string"},"group":group_schema()}});
                schema["properties"]["machine"] = json!({"type":"string"});
            } else if name == "groups_delete" {
                schema = json!({"type":"object","required":["name"],"properties":{"name":{"type":"string"}}});
            } else if name == "sessions_projects" {
                schema = json!({"type":"object","required":["projects"],"properties":{"projects":group_schema()["properties"]["projects"]}});
            } else if name == "sessions_archive" {
                op["description"] =
                    json!("Archive an idle session or pass archived: false to restore it.");
                op["responses"]["200"] = json!({"description":"Updated session summary"});
                op["responses"]["404"] = json!({"description":"Unknown session"});
                op["responses"]["409"] =
                    json!({"description":"Session cannot be archived or restored"});
                schema = json!({"type":"object","additionalProperties":false,"properties":{"archived":{"type":"boolean","default":true}}});
            } else if name == "sessions_create" {
                schema["properties"]["projects"] = group_schema()["properties"]["projects"].clone();
                schema["properties"]["group"] = json!({"type":"string"});
                schema["required"] = json!(["worktree", "provider"]);
                schema["properties"]["worktree"] = json!({"type":"string"});
                schema["properties"]["provider"] =
                    json!({"type":"string","enum":Provider::ALL.map(Provider::as_str)});
            }
            op["requestBody"] = json!({"required":name != "sessions_archive","content":{"application/json":{"schema":schema}}});
        }
        paths[path][method] = op;
    }
    json!({"openapi":"3.1.0","info":{"title":"Caelum","version":env!("CARGO_PKG_VERSION")},
        "components":{"securitySchemes":{"token":{"type":"http","scheme":"bearer"}}},
        "security":[{"token":[]}],"paths":paths})
}

pub fn group_schema() -> Value {
    json!({"type":"object","additionalProperties":false,"required":["worktree","projects"],
    "properties":{"worktree":{"type":"string"},"projects":{"type":"array","items":{
        "type":"object","additionalProperties":false,"required":["worktree","access"],
        "properties":{"worktree":{"type":"string"},"access":{"type":"string","enum":["read","write"]}}
    }}}})
}
