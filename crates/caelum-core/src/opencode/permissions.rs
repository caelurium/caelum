use super::events::publish_event;
use super::{valid_session_id, EventSubscribers, OpenCodeServer, APPROVAL_TIMEOUT, PROVIDER_NAME};
use crate::approvals::ApprovalBroker;
use caelum_protocol::{ApprovalDecision, OpenCodeEvent, PermissionRequest};
use reqwest::Method;
use serde_json::{json, Value};
use std::{
    collections::HashSet,
    path::Path,
    sync::{atomic::Ordering, Arc},
    thread,
};

impl super::OpenCodeProvider {
    pub(super) fn recover_permissions(
        &self,
        server: &Arc<OpenCodeServer>,
        project: &crate::projects::Project,
        session: Option<&str>,
    ) -> Result<(), super::OpenCodeError> {
        use super::OpenCodeError;
        let directory = project.path().to_string_lossy().into_owned();
        let revision = *server.permission_revision.lock().unwrap();
        let result = server.request_json(
            Method::GET,
            "/api/permission/request",
            &[("location[directory]", directory.clone())],
            None,
        )?;
        if result["location"]["directory"] != directory {
            return Err(OpenCodeError::SessionNotInProject);
        }
        // Do not resurrect a decision made by another client during the GET.
        let current = server.permission_revision.lock().unwrap();
        if *current != revision || !server.alive.load(Ordering::Acquire) {
            return Err(OpenCodeError::Protocol(
                "Pending permissions changed. Refresh to interact.".into(),
            ));
        }
        let pending = result["data"]
            .as_array()
            .ok_or_else(|| OpenCodeError::Protocol("Invalid pending permissions.".into()))?;
        if let Some(session) = session {
            // The original client may have answered while we were detached.
            for p in self.inner.approvals.pending().into_iter().filter(|p| {
                p.provider == PROVIDER_NAME
                    && p.project_path == directory
                    && p.session_id.as_deref() == Some(session)
            }) {
                let Some((_, request)) = p.request_id.split_once(':') else {
                    continue;
                };
                if !pending
                    .iter()
                    .any(|v| v["sessionID"] == session && v["id"] == request)
                {
                    self.inner
                        .approvals
                        .dismiss(PROVIDER_NAME, &directory, &p.request_id);
                }
            }
        }
        for prompt in pending
            .iter()
            .filter(|p| session.is_none_or(|id| p["sessionID"] == id))
        {
            request_permission(
                server,
                &self.inner.approvals,
                project.path(),
                &self.inner.subscribers,
                prompt,
            );
        }
        Ok(())
    }
}

pub(super) fn request_permission(
    server: &Arc<OpenCodeServer>,
    approvals: &ApprovalBroker,
    project_path: &Path,
    subscribers: &EventSubscribers,
    data: &Value,
) {
    let Some(session_id) = data.get("sessionID").and_then(Value::as_str) else {
        return;
    };
    let Some(permission_id) = data.get("id").and_then(Value::as_str) else {
        return;
    };
    if !valid_session_id(session_id) || !valid_permission_id(permission_id) {
        return;
    }
    let action = data
        .get("action")
        .and_then(Value::as_str)
        .unwrap_or("tool action");
    let resources = data
        .get("resources")
        .and_then(Value::as_array)
        .map(|values| {
            values
                .iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(", ")
        })
        .unwrap_or_default();
    let message = data
        .get("message")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let description = [message, resources.as_str()]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("\n");
    let request_id = format!("{session_id}:{permission_id}");
    let request = PermissionRequest {
        provider: PROVIDER_NAME.to_owned(),
        project_path: project_path.to_string_lossy().into_owned(),
        session_id: Some(session_id.to_owned()),
        request_id,
        summary: format!("OpenCode requests permission for {action}"),
        description: if description.is_empty() {
            "OpenCode requested permission to continue.".to_owned()
        } else {
            description
        },
        provider_details: json!({
            "sessionId": session_id,
            "permissionId": permission_id,
            "projectPath": project_path.to_string_lossy(),
            "request": data,
        }),
    };
    let Ok(waiter) = approvals.request(request) else {
        return;
    };

    server
        .pending_permission_ids
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .insert(format!("{session_id}:{permission_id}"));
    let server = Arc::clone(server);
    let approvals = approvals.clone();
    let subscribers = Arc::clone(subscribers);
    let project_path = project_path.to_path_buf();
    let session_id = session_id.to_owned();
    let permission_id = permission_id.to_owned();
    let request_id = format!("{session_id}:{permission_id}");
    thread::spawn(move || {
        // A shared service owns its wait. Timeout, dismissal and shutdown
        // must never manufacture a reject on behalf of another client.
        let decision = waiter.decision(APPROVAL_TIMEOUT);
        {
            let mut revision = server.permission_revision.lock().unwrap();
            if decision.is_some() {
                *revision += 1;
            }
            if !approvals.pending().iter().any(|p| {
                p.provider == PROVIDER_NAME
                    && p.project_path == project_path.to_string_lossy()
                    && p.request_id == request_id
            }) {
                server
                    .pending_permission_ids
                    .lock()
                    .unwrap()
                    .remove(&request_id);
            }
        }
        let Some(decision) = decision else { return };
        if !server.alive.load(Ordering::Acquire) {
            return;
        }
        let decision = permission_reply(decision);
        let path = format!("/api/session/{session_id}/permission/{permission_id}/reply");
        let result = server.request_json(
            Method::POST,
            &path,
            &[],
            Some(json!({ "decision": decision })),
        );
        if let Err(error) = result {
            publish_event(
                &subscribers,
                OpenCodeEvent {
                    project_path: project_path.to_string_lossy().into_owned(),
                    event_type: "permission.reply.failed".to_owned(),
                    id: None,
                    created: None,
                    data: json!({ "sessionID": session_id, "message": error.to_string() }),
                    location: Some(json!({ "directory": project_path.to_string_lossy() })),
                },
            );
        }
    });
}

pub(super) fn permission_reply(decision: ApprovalDecision) -> &'static str {
    match decision {
        ApprovalDecision::AllowOnce => "once",
        ApprovalDecision::Deny | ApprovalDecision::AllowAlways => "reject",
    }
}

pub(super) fn deny_pending_approvals(
    approvals: &ApprovalBroker,
    project_path: Option<&str>,
    request_ids: Option<&HashSet<String>>,
) {
    for request in approvals.pending().into_iter().filter(|request| {
        if request.provider != PROVIDER_NAME {
            return false;
        }
        project_path.is_none_or(|path| request.project_path == path)
            && request_ids.is_none_or(|request_ids| request_ids.contains(&request.request_id))
    }) {
        let _ = approvals.resolve(
            PROVIDER_NAME,
            &request.project_path,
            &request.request_id,
            ApprovalDecision::Deny,
        );
    }
}

fn valid_permission_id(value: &str) -> bool {
    value.starts_with("per")
        && value.len() > 3
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
}
