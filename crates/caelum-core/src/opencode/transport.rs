use std::{
    io::{self, BufRead},
    path::Path,
};

use caelum_protocol::OpenCodeEvent;
use reqwest::{StatusCode, Url};
use serde_json::Value;

use super::OpenCodeError;

pub(super) fn read_sse_frames(
    reader: &mut impl BufRead,
    mut active: impl FnMut() -> bool,
    mut on_data: impl FnMut(&str),
) -> io::Result<()> {
    // One unusually large tool result shouldn't pin both buffers until disconnect.
    const MAX_RETAINED: usize = 64 * 1024;
    let mut line = String::new();
    let mut data = String::new();
    while active() {
        line.clear();
        if line.capacity() > MAX_RETAINED {
            line = String::new();
        }
        let eof = reader.read_line(&mut line)? == 0;
        let line = line.trim_end_matches(['\r', '\n']);
        if line.is_empty() {
            // Each data field adds a newline, including an empty field. Only
            // the final newline is omitted when dispatching the frame.
            if data.pop().is_some() {
                on_data(&data);
                if data.capacity() > MAX_RETAINED {
                    data = String::new();
                } else {
                    data.clear();
                }
            }
            if eof {
                break;
            }
            continue;
        }
        let (field, value) = line.split_once(':').unwrap_or((line, ""));
        if field == "data" {
            data.push_str(value.strip_prefix(' ').unwrap_or(value));
            data.push('\n');
        }
    }
    Ok(())
}

pub(super) fn api_url(
    base_url: &str,
    path: &str,
    query: &[(&str, String)],
) -> Result<Url, OpenCodeError> {
    let mut url = Url::parse(base_url)
        .map_err(|error| OpenCodeError::Protocol(format!("invalid server URL: {error}")))?;
    url.set_path(path);
    if !query.is_empty() {
        let mut pairs = url.query_pairs_mut();
        for (name, value) in query {
            pairs.append_pair(name, value);
        }
    }
    Ok(url)
}

pub(super) fn decode_json_response(
    status: StatusCode,
    body: &[u8],
) -> Result<Value, OpenCodeError> {
    if status == StatusCode::UNAUTHORIZED {
        return Err(OpenCodeError::AuthenticationRequired);
    }
    if !status.is_success() {
        let error = serde_json::from_slice::<Value>(body).ok();
        let message = error
            .as_ref()
            .and_then(|value| {
                value
                    .get("message")
                    .or_else(|| value.get("error"))
                    .and_then(Value::as_str)
                    .map(str::to_owned)
            })
            .unwrap_or_else(|| String::from_utf8_lossy(body).trim().to_owned());
        if status == StatusCode::NOT_FOUND {
            let missing = match &error {
                Some(value) if value["_tag"] == "ShellNotFoundError" => value["id"].as_str(),
                Some(value) if !value["_tag"].is_null() => None,
                _ => message.strip_prefix("Shell command not found: "),
            };
            if let Some(id) = missing {
                return Err(OpenCodeError::ShellNotFound(id.into()));
            }
        }
        return Err(OpenCodeError::HttpStatus {
            status: status.as_u16(),
            message: message.chars().take(600).collect(),
        });
    }
    if body.is_empty() {
        return Ok(Value::Null);
    }
    serde_json::from_slice(body)
        .map_err(|error| OpenCodeError::Protocol(format!("invalid JSON response: {error}")))
}

pub(super) fn parse_event(
    payload: &str,
    project_path: &Path,
) -> Result<OpenCodeEvent, OpenCodeError> {
    let mut value = serde_json::from_str::<Value>(payload)
        .map_err(|error| OpenCodeError::Protocol(format!("invalid SSE event JSON: {error}")))?;
    let missing_type = || OpenCodeError::Protocol("SSE event has no type".to_owned());
    let fields = value.as_object_mut().ok_or_else(missing_type)?;
    let Some(Value::String(event_type)) = fields.remove("type") else {
        return Err(missing_type());
    };
    Ok(OpenCodeEvent {
        project_path: project_path.to_string_lossy().into_owned(),
        event_type,
        id: match fields.remove("id") {
            Some(Value::String(id)) => Some(id),
            _ => None,
        },
        created: fields.get("created").and_then(Value::as_u64),
        data: fields.remove("data").unwrap_or_default(),
        location: fields.remove("location"),
    })
}
