use super::{model_id, model_ref, sessions, OpenCodeError, OpenCodeProvider, OpenCodeServer};
use crate::application::{
    swarm::{assignment_id, FinalReport, Model, Role, Setup, Turn},
    SessionKey,
};
use caelum_protocol::OpenCodeSessionInfo;
use reqwest::Method;
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{atomic::Ordering, Arc, Mutex, Weak},
};
mod mail;

#[derive(Default)]
pub(super) struct Routes(Mutex<HashMap<PathBuf, Weak<OpenCodeServer>>>);

impl Routes {
    pub(super) fn insert(&self, path: &Path, server: &Arc<OpenCodeServer>) {
        let mut routes = self.0.lock().unwrap_or_else(|e| e.into_inner());
        routes.retain(|_, v| v.strong_count() > 0);
        routes.insert(path.into(), Arc::downgrade(server));
    }

    pub(super) fn resolve(
        &self,
        location: Option<&Value>,
        session: Option<&str>,
    ) -> Option<(PathBuf, Arc<OpenCodeServer>)> {
        let routes = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(dir) = location.and_then(|l| l["directory"].as_str()) {
            let (path, server) = routes.get_key_value(Path::new(dir))?;
            let server = server.upgrade()?;
            return server
                .alive
                .load(Ordering::Acquire)
                .then(|| (path.clone(), server));
        }
        let id = session?;
        routes.iter().find_map(|(path, server)| {
            let server = server.upgrade()?;
            (server.alive.load(Ordering::Acquire) && server.owns_session(id))
                .then(|| (path.clone(), server))
        })
    }

    pub(super) fn drain(&self) -> Vec<(PathBuf, Arc<OpenCodeServer>)> {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .drain()
            .filter_map(|(path, weak)| Some((path, weak.upgrade()?)))
            .collect()
    }
}

impl OpenCodeProvider {
    pub(crate) fn ensure_pool_parent(&self, key: &SessionKey) -> Result<(), OpenCodeError> {
        let project = self.project(&key.scope.project)?;
        if !project.is_remote() {
            return Err(OpenCodeError::SessionNotInProject);
        }
        let server = self.server(&project)?;
        let v=match server.request_json(Method::GET,&format!("/api/session/{}",key.id),&[],None){
            Ok(v)=>v,
            Err(OpenCodeError::HttpStatus{status:404,..})=>server.request_json(Method::POST,"/api/session",&[],Some(json!({"id":key.id,"location":{"directory":project.path()},"title":"Caelum runner · worker group"})))?,
            Err(e)=>return Err(e),
        };
        let v = &v["data"];
        if v["id"] != key.id
            || !v["parentID"].is_null()
            || !v["location"]["directory"]
                .as_str()
                .is_some_and(|d| project.matches(d))
            || sessions::session_info(v).is_none_or(|s| s.archived)
        {
            return Err(OpenCodeError::Protocol(
                "Runner did not confirm its session group.".into(),
            ));
        }
        Ok(())
    }

    pub(crate) fn route_handoff(
        &self,
        child: &SessionKey,
        parent: &str,
        role: Role,
        id: &str,
        text: &str,
        lookup: bool,
    ) -> Result<bool, OpenCodeError> {
        let server = self.verify_swarm_worker(child, parent, role)?;
        let session = format!("/api/session/{}", child.id);
        match server.request_json(Method::GET, &format!("{session}/message/{id}"), &[], None) {
            Ok(v) if v["data"]["id"] == id => return Ok(true),
            Err(OpenCodeError::HttpStatus { status: 404, .. }) => {}
            Ok(_) => {
                return Err(OpenCodeError::Protocol(
                    "Unexpected handoff message identity.".into(),
                ))
            }
            Err(e) => return Err(e),
        }
        let inbox = server.request_json(Method::GET, &format!("{session}/inbox"), &[], None)?;
        if inbox["data"]
            .as_array()
            .ok_or_else(|| OpenCodeError::Protocol("Invalid worker inbox".into()))?
            .iter()
            .any(|m| m["id"] == id)
        {
            return Ok(true);
        }
        if lookup {
            return Ok(false);
        }
        server.request_json(
            Method::POST,
            &format!("{session}/prompt"),
            &[],
            Some(json!({"text":text,"id":id,"delivery":"queue"})),
        )?;
        Ok(true)
    }
    pub(crate) fn send_swarm_assignment(
        &self,
        child: &SessionKey,
        parent: &str,
        role: Role,
        text: &str,
        attempt: u32,
    ) -> Result<(), OpenCodeError> {
        let server = self.verify_swarm_worker(child, parent, role)?;
        server.prompt(&child.id, text, Some(&assignment_id(&child.id, attempt)))
    }

    pub(crate) fn steer_explorer(
        &self,
        child: &SessionKey,
        parent: &str,
        attempt: u32,
        revision: u64,
        text: &str,
    ) -> Result<(), OpenCodeError> {
        let server = self.verify_swarm_worker(child, parent, Role::Explore)?;
        let id = format!("msg_{}_notebook{attempt}v{revision}", child.id);
        let response = server.request_json(
            Method::POST,
            &format!("/api/session/{}/synthetic", child.id),
            &[],
            Some(json!({"id":id, "description":"Explorer notebook update", "text":text, "delivery":"steer", "resume":false})),
        )?;
        if response["data"]["id"] != id || response["data"]["sessionID"] != child.id {
            return Err(OpenCodeError::Protocol(
                "Unexpected notebook delivery receipt.".into(),
            ));
        }
        Ok(())
    }

    pub(crate) fn explorer_group_report(
        &self,
        child: &SessionKey,
        parent: &str,
        prompt: &str,
    ) -> Result<String, OpenCodeError> {
        self.verify_swarm_worker(child, parent, Role::Explore)?;
        self.generate_from_context(&child.scope.project, &child.id, prompt)
    }

    pub(crate) fn worker_context_reply(
        &self,
        child: &SessionKey,
        parent: &str,
        role: Role,
        prompt: &str,
    ) -> Result<String, OpenCodeError> {
        self.verify_swarm_worker(child, parent, role)?;
        self.generate_from_context(&child.scope.project, &child.id, prompt)
    }

    fn verify_swarm_worker(
        &self,
        child: &SessionKey,
        parent: &str,
        role: Role,
    ) -> Result<Arc<OpenCodeServer>, OpenCodeError> {
        let project = self.project(&child.scope.project)?;
        let server = self.server(&project)?;
        if !super::valid_session_id(&child.id) {
            return Err(OpenCodeError::InvalidSessionId);
        }
        let v = server.request_json(
            Method::GET,
            &format!("/api/session/{}", child.id),
            &[],
            None,
        )?;
        let v = &v["data"];
        if v["id"] != child.id
            || v["parentID"] != parent
            || v["agent"] != role.agent()
            || v["permissions"] != permissions(role)
            || !v["location"]["directory"]
                .as_str()
                .is_some_and(|p| project.matches(p))
        {
            return Err(OpenCodeError::Protocol(
                "Worker no longer matches its recorded lead, role, permissions and checkout."
                    .into(),
            ));
        }
        server.remember_session(&child.id);
        Ok(server)
    }
    pub(crate) fn swarm_models(
        &self,
        lead: &SessionKey,
        setup: &Setup,
    ) -> Result<(Model, Model), OpenCodeError> {
        let source = self.project(&lead.scope.project)?;
        let server = self.server(&source)?;
        let parent = self.session_metadata(&server, &source, &lead.id)?;
        let query = [(
            "location[directory]",
            source.path().to_string_lossy().into_owned(),
        )];
        let profiles = server.request_json(Method::GET, "/api/agent", &query, None)?;
        let resolve = |role: Role| -> Result<Model, OpenCodeError> {
            let selection = setup.model(role);
            if selection.id.is_some()
                || (role == Role::Explore && setup.workers == setup.writers)
                || (role == Role::Write && setup.writers == 0)
            {
                return Ok(selection.clone());
            }
            let agent = role.agent();
            let profile = profiles["data"]
                .as_array()
                .and_then(|a| a.iter().find(|p| p["id"] == agent))
                .ok_or_else(|| {
                    OpenCodeError::Protocol(format!("OpenCode agent {agent} is unavailable"))
                })?;
            let configured = &profile["model"];
            Ok(if let Some(id) = model_id(configured) {
                Model {
                    id: Some(id),
                    effort: configured["variant"].as_str().map(str::to_owned),
                }
            } else {
                Model {
                    id: parent.model.clone(),
                    effort: parent.effort.clone().filter(|e| !e.is_empty()),
                }
            })
        };
        Ok((resolve(Role::Explore)?, resolve(Role::Write)?))
    }

    pub(crate) fn create_swarm_child(
        &self,
        lead: &SessionKey,
        path: &str,
        id: &str,
        role: Role,
        choice: &Model,
    ) -> Result<(OpenCodeSessionInfo, bool), OpenCodeError> {
        let source = self.project(&lead.scope.project)?;
        let server = self.server(&source)?;
        let parent = self.session_metadata(&server, &source, &lead.id)?;
        if parent.id != lead.id || parent.archived {
            return Err(OpenCodeError::Protocol(
                "Swarm lead is no longer available.".into(),
            ));
        }
        let project = self.project(path)?;
        let directory = project.path().to_string_lossy();
        let agent = role.agent();
        let model = choice
            .id
            .as_deref()
            .map(|id| model_ref(id, choice.effort.as_deref()))
            .transpose()?;
        let server = self.swarm_connection(&server, &project)?;
        let permissions = permissions(role);
        let route = format!("/api/session/{id}");
        let (mut reply, created) = match server.request_json(Method::GET, &route, &[], None) {
            Ok(existing) => (existing, false),
            Err(OpenCodeError::HttpStatus { status: 404, .. }) => {
                let body = json!({
                    "id": id, "parentID": lead.id, "location": {"directory": directory},
                    "agent": agent, "model": model, "permissions": permissions
                });
                (
                    server.request_json(Method::POST, "/api/session", &[], Some(body))?,
                    true,
                )
            }
            Err(e) => return Err(e),
        };
        let v = &reply["data"];
        let valid = |v: &Value| {
            v["id"] == id
                && v["parentID"] == lead.id
                && v["agent"] == agent
                && v["permissions"] == permissions
                && model.as_ref().is_none_or(|m| {
                    model_id(m) == model_id(&v["model"])
                        && m.get("variant")
                            .and_then(Value::as_str)
                            .is_none_or(|variant| v["model"]["variant"] == variant)
                })
        };
        if !valid(v) {
            return Err(OpenCodeError::Protocol(
                "OpenCode did not confirm the worker’s identity, checkout, model and permissions."
                    .into(),
            ));
        }
        let fresh = created
            || (!server.active_sessions()?.contains(id)
                && assignment_absent(&server, &route, &latest_messages(&server, &route)?)?);
        let at_target = |v: &Value| {
            v["location"]["directory"]
                .as_str()
                .is_some_and(|p| project.matches(p))
        };
        if !at_target(v)
            && fresh
            && v["location"]["directory"]
                .as_str()
                .is_some_and(|p| source.matches(p))
        {
            // OpenCode 2.4 inherits a child's initial location from its parent; moves settle asynchronously.
            let events = self.subscribe();
            server.request_json(
                Method::POST,
                &format!("{route}/move"),
                &[],
                Some(json!({"directory":directory})),
            )?;
            reply = server.request_json(Method::GET, &route, &[], None)?;
            if !at_target(&reply["data"]) {
                let deadline = std::time::Instant::now() + super::SERVER_START_TIMEOUT;
                while let Ok(e) = events
                    .recv_timeout(deadline.saturating_duration_since(std::time::Instant::now()))
                {
                    if e.event_type == "session.moved" && e.data["sessionID"] == id
                        || std::time::Instant::now() >= deadline
                    {
                        break;
                    }
                }
                reply = server.request_json(Method::GET, &route, &[], None)?;
            }
        }
        let v = &reply["data"];
        if !valid(v) || !at_target(v) {
            return Err(OpenCodeError::Protocol(
                "Worker did not move into its assigned checkout. No prompt was sent.".into(),
            ));
        }
        let session = sessions::session_info(v)
            .ok_or_else(|| OpenCodeError::Protocol("Missing worker identity".into()))?;
        server.remember_session(id);
        Ok((
            OpenCodeSessionInfo {
                project: project.info(),
                session,
            },
            fresh,
        ))
    }

    pub(crate) fn reconnect_swarm_child(
        &self,
        lead: &SessionKey,
        child: &SessionKey,
        role: Role,
        slot: usize,
        attempt: u32,
    ) -> Result<(Turn, Option<FinalReport>), OpenCodeError> {
        let source = self.project(&lead.scope.project)?;
        let server = self.server(&source)?;
        self.session_metadata(&server, &source, &lead.id)?;
        let project = self.project(&child.scope.project)?;
        self.swarm_connection(&server, &project)?;
        let server = self.verify_swarm_worker(child, &lead.id, role)?;
        let route = format!("/api/session/{}", child.id);
        if attempt > 1 {
            let id = assignment_id(&child.id, attempt);
            match server.request_json(Method::GET, &format!("{route}/message/{id}"), &[], None) {
                Ok(v) if v["data"]["id"] == id && v["data"]["type"] == "user" => {}
                Err(OpenCodeError::HttpStatus { status: 404, .. }) => {
                    let inbox =
                        server.request_json(Method::GET, &format!("{route}/inbox"), &[], None)?;
                    let items = inbox["data"]
                        .as_array()
                        .ok_or_else(|| OpenCodeError::Protocol("Invalid worker inbox".into()))?;
                    return Ok((
                        if items.iter().any(|m| m["id"] == id) {
                            Turn::Unconfirmed
                        } else {
                            Turn::Undelivered
                        },
                        None,
                    ));
                }
                Ok(_) => {
                    return Err(OpenCodeError::Protocol(
                        "Unexpected retry message identity.".into(),
                    ))
                }
                Err(e) => return Err(e),
            }
        }
        if server.active_sessions()?.contains(&child.id) {
            return Ok((Turn::Running, None));
        }
        let page = latest_messages(&server, &route)?;
        if assignment_absent(&server, &route, &page)? {
            return Ok((Turn::Undelivered, None));
        }
        let messages = page["data"]
            .as_array()
            .ok_or_else(|| OpenCodeError::Protocol("No worker history page".into()))?;
        let latest = &messages[..messages
            .iter()
            .position(|m| m["type"] == "user")
            .unwrap_or(messages.len())];
        let assistant = latest.iter().find(|m| m["type"] == "assistant");
        let idle = latest.iter().find(|m| m["type"] == "idle");
        let turn = match idle.and_then(|m| m["outcome"].as_str()) {
            Some("succeeded") => Turn::Complete,
            Some("interrupted") => Turn::Interrupted,
            Some("failed") => Turn::Failed("OpenCode reported a failed execution".into()),
            _ if assistant.is_some_and(|m| m["finish"] == "stop") => Turn::Complete,
            _ => Turn::Unconfirmed,
        };
        let report = assistant
            .and_then(|m| m["content"].as_array())
            .map(|parts| {
                FinalReport::read_parts(
                    slot,
                    attempt,
                    parts
                        .iter()
                        .filter(|p| p["type"] == "text")
                        .filter_map(|p| p["text"].as_str()),
                )
            })
            .filter(|r| !r.excerpt.is_empty());
        Ok((turn, report))
    }
}

fn permissions(role: Role) -> Value {
    match role {
        Role::Explore => json!([
            {"action":"edit","resource":"*","effect":"deny"},
            {"action":"shell","resource":"*","effect":"deny"},
            {"action":"subagent","resource":"*","effect":"deny"}
        ]),
        Role::Write => json!([{"action":"subagent","resource":"*","effect":"deny"}]),
    }
}

fn latest_messages(server: &OpenCodeServer, route: &str) -> Result<Value, OpenCodeError> {
    server.request_json(
        Method::GET,
        &format!("{route}/message"),
        &[("limit", "12".into()), ("order", "desc".into())],
        None,
    )
}

fn assignment_absent(
    server: &OpenCodeServer,
    route: &str,
    page: &Value,
) -> Result<bool, OpenCodeError> {
    // A new child can already contain location and option changes before its first prompt.
    let empty = page["data"].as_array().is_some_and(|items| {
        items.len() < 12
            && items.iter().all(|m| {
                m["type"] == "idle" && m["outcome"] == "succeeded"
                    || matches!(
                        m["type"].as_str(),
                        Some("location-switched" | "model-switched" | "agent-switched")
                    )
            })
    });
    if !empty || !page["cursor"]["next"].is_null() {
        return Ok(false);
    }
    let inbox = server.request_json(Method::GET, &format!("{route}/inbox"), &[], None)?;
    Ok(inbox["data"].as_array().is_some_and(Vec::is_empty))
}
