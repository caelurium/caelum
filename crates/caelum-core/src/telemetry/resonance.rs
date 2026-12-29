//! Optional, bounded delivery of newly recorded usage. Never send a Record
//! directly: only allowlisted attributes and execution timings leave the process.
use super::Record;
use crate::hex;
use opentelemetry_proto::tonic::{
    collector::trace::v1::ExportTraceServiceRequest,
    common::v1::{any_value::Value, AnyValue, KeyValue},
    resource::v1::Resource,
    trace::v1::{ResourceSpans, ScopeSpans, Span},
};
use prost::Message;
use reqwest::{header::HeaderValue, Client};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    path::Path,
    sync::{Arc, OnceLock},
    time::{Duration, Instant},
};
use tokio::sync::mpsc;
use zeroize::Zeroizing;

pub(super) mod execution;
mod health;
use health::{Observations, Window};
const SERVICE: &str = "ingest.caelurium.dev";
const ENDPOINT: &str = "https://ingest.caelurium.dev/v1/traces";
const MIME: &str = "application/x-protobuf";

type Projects = BTreeMap<String, String>;

// Loaded once on the usage writer. The foreground can consult the snapshot
// without waiting for initialization, reading files or resolving Git paths.
static CONFIG: OnceLock<Option<Config>> = OnceLock::new();

struct Config {
    projects: Projects,
    execution_project: Option<String>,
}

impl Config {
    fn parse(bytes: &[u8]) -> Option<Self> {
        let mut map: serde_json::Map<String, serde_json::Value> =
            serde_json::from_slice(bytes).ok()?;
        let pilot = map.remove("execution_project");
        let projects: Projects = serde_json::from_value(map.into()).ok()?;
        let execution_project = pilot
            .as_ref()
            .and_then(|value| value.as_str())
            .filter(|name| valid_alias(name) && projects.values().any(|v| v == *name))
            .map(str::to_owned);
        (!projects.is_empty()).then_some(Self {
            projects,
            execution_project,
        })
    }

    fn collect(&self, path: &str, root: Option<&str>) -> bool {
        self.execution_project.as_ref().is_some_and(|pilot| {
            self.projects.get(path).or_else(|| self.projects.get(root?)) == Some(pilot)
        })
    }
}

pub(crate) fn execution_enabled(path: &str, root: Option<&str>) -> bool {
    CONFIG
        .get()
        .and_then(Option::as_ref)
        .is_some_and(|config| config.collect(path, root))
}

pub(super) struct Exporter {
    tx: mpsc::Sender<Record>,
    projects: Arc<Projects>,
    observations: Arc<Observations>,
}

impl Exporter {
    pub(super) fn configured() -> Option<Self> {
        // Never trust a workspace, provider, or checked-in project setting to
        // enable export, choose a destination or supply a credential.
        let config = CONFIG
            .get_or_init(|| {
                let path = std::env::home_dir()?.join(".caelum/resonance.json");
                Config::parse(&std::fs::read(path).ok()?)
            })
            .as_ref()?;
        let (exporter, mut rx) = Self::queue(config.projects.clone());
        let projects = exporter.projects.clone();
        let observations = exporter.observations.clone();
        let mut window = Window::new();
        std::thread::Builder::new()
            .name("caelum-resonance".into())
            .spawn(move || {
                let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                else {
                    return;
                };
                let Ok(client) = Client::builder()
                    .redirect(reqwest::redirect::Policy::none())
                    .timeout(Duration::from_secs(5))
                    .build()
                else {
                    return;
                };
                while let Some(mut row) = rx.blocking_recv() {
                    let Some(project) = alias(&projects, &row.project) else {
                        continue;
                    };
                    // Turn completion also triggers asynchronous PR discovery.
                    // The PR created during this turn may not be in the UI cache yet.
                    if row.pr.is_none() && Path::new(&row.project).is_absolute() {
                        if let Some(branch) = &row.pr_branch {
                            row.pr = crate::github::turn_pull_request(
                                Path::new(&row.project),
                                branch,
                                row.timestamp,
                                row.duration,
                            );
                        }
                    }
                    let Some(body) = encode(&row, project, config.execution_project.as_deref())
                    else {
                        continue;
                    };
                    runtime.block_on(async {
                        let Ok(Some(secret)) =
                            tokio::time::timeout(Duration::from_secs(10), credential()).await
                        else {
                            window.failed(true);
                            return;
                        };
                        for retry in [false, true] {
                            window.collect(&observations, &projects);
                            let header = window.header(rx.len(), body.len());
                            if upload(&client, ENDPOINT, &secret, &body, &header).await {
                                window.acknowledged();
                                break;
                            }
                            window.failed(retry);
                            if !retry {
                                tokio::time::sleep(Duration::from_secs(2)).await;
                            }
                        }
                    });
                }
            })
            .ok()?;
        Some(exporter)
    }

    fn queue(projects: Projects) -> (Self, mpsc::Receiver<Record>) {
        let (tx, rx) = mpsc::channel(64);
        (
            Self {
                tx,
                projects: Arc::new(projects),
                observations: Arc::default(),
            },
            rx,
        )
    }

    pub(super) fn submit(&self, row: Record) {
        if row.estimated || row.outcome.is_none() {
            return;
        }
        let start = Instant::now();
        let exact = self.projects.get(&row.project);
        if exact.is_some_and(|name| !valid_alias(name))
            || (exact.is_none() && !Path::new(&row.project).is_absolute())
        {
            return;
        }
        if let Err(err) = self.tx.try_send(row) {
            self.observations
                .rejected(err.into_inner().project, exact.is_some());
        }
        self.observations.observe(start.elapsed());
    }
}

fn alias<'a>(projects: &'a Projects, project: &str) -> Option<&'a str> {
    let value = projects.get(project).or_else(|| {
        let path = Path::new(project);
        if !path.is_absolute() {
            return None;
        }
        let (_, common) = crate::worktrees::repo_dirs(path).ok()??;
        if common.file_name()? != ".git" {
            return None;
        }
        projects.get(common.parent()?.to_str()?)
    })?;
    valid_alias(value).then_some(value)
}

fn valid_alias(value: &str) -> bool {
    let valid = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit();
    value.len() <= 64
        && value.bytes().next().is_some_and(valid)
        && value.bytes().all(|b| valid(b) || matches!(b, b'_' | b'-'))
}

#[cfg(target_os = "macos")]
async fn credential() -> Option<Zeroizing<Vec<u8>>> {
    security_framework::passwords::get_generic_password(SERVICE, "caelum")
        .ok()
        .map(Zeroizing::new)
}

#[cfg(target_os = "linux")]
async fn credential() -> Option<Zeroizing<Vec<u8>>> {
    use secret_service::{EncryptionType, SecretService};
    let service = SecretService::connect(EncryptionType::Dh).await.ok()?;
    let items = service
        .search_items([("service", SERVICE), ("account", "caelum")].into())
        .await
        .ok()?;
    items
        .unlocked
        .first()?
        .get_secret()
        .await
        .ok()
        .map(Zeroizing::new)
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
async fn credential() -> Option<Zeroizing<Vec<u8>>> {
    None
}

async fn upload(client: &Client, url: &str, secret: &[u8], body: &[u8], health: &str) -> bool {
    let Some((id, key)) = std::str::from_utf8(secret)
        .ok()
        .and_then(|s| s.trim().split_once(':'))
    else {
        return false;
    };
    if id.is_empty() || key.is_empty() {
        return false;
    }
    let (Ok(mut id), Ok(mut key)) = (HeaderValue::from_str(id), HeaderValue::from_str(key)) else {
        return false;
    };
    id.set_sensitive(true);
    key.set_sensitive(true);
    let Ok(response) = client
        .post(url)
        .header("CF-Access-Client-Id", id)
        .header("CF-Access-Client-Secret", key)
        .header("Content-Type", MIME)
        .header("X-Resonance-Health", health)
        .body(body.to_vec())
        .send()
        .await
    else {
        return false;
    };
    response.status() == 200
        && response
            .headers()
            .get("content-type")
            .is_some_and(|v| v == MIME)
}

fn attr(key: &str, value: Value) -> KeyValue {
    KeyValue {
        key: key.into(),
        value: Some(AnyValue { value: Some(value) }),
        ..Default::default()
    }
}

fn encode(row: &Record, project: &str, execution_project: Option<&str>) -> Option<Vec<u8>> {
    use Value::{IntValue, StringValue};
    if row.estimated {
        return None;
    }
    let outcome = row.outcome?;
    let end = row.timestamp.checked_mul(1_000_000)?;
    let start = end.checked_sub(row.duration.checked_mul(1_000_000)?)?;
    if start == 0 || end > i64::MAX as u64 {
        return None;
    }
    // Match Resonance's history importer so a replay cannot double count a turn.
    let session = serde_json::json!(row.session);
    let provider = row.provider.name();
    let key = Sha256::digest(format!(
        r#"["caelum", "{project}", ["{provider}", {session}]]"#
    ));
    let turn = serde_json::json!(row.turn);
    let id = hex(&key);
    let span = Sha256::digest(format!(r#"["{id}", {turn}]"#));
    let m = &row.meter;
    let input = m.input.checked_add(m.read)?.checked_add(m.write)?;
    let output = m.output.checked_add(m.reasoning)?;
    let mut attributes = vec![
        attr("resonance.project", StringValue(project.into())),
        attr("resonance.session", StringValue(id[..32].into())),
        attr("resonance.task", StringValue(id[32..].into())),
        attr("resonance.outcome", StringValue(outcome.into())),
        attr("resonance.input_tokens", IntValue(input.try_into().ok()?)),
        attr("resonance.output_tokens", IntValue(output.try_into().ok()?)),
    ];
    if let Some(pr) = row
        .pr
        .and_then(|n| i64::try_from(n).ok())
        .filter(|n| *n > 0)
    {
        attributes.push(attr("resonance.pr", IntValue(pr)));
    }
    if let Some(cost) = m
        .cost
        .filter(|_| !m.estimated_cost && m.unpriced_steps == 0)
    {
        let micros = (cost * 1_000_000.).round_ties_even();
        if (0.0..i64::MAX as f64).contains(&micros) {
            attributes.push(attr("resonance.cost_usd_micros", IntValue(micros as i64)));
        }
    }
    let mut model = Span {
        trace_id: key[..16].to_vec(),
        span_id: span[..8].to_vec(),
        name: "model".into(),
        start_time_unix_nano: start,
        end_time_unix_nano: end,
        attributes,
        ..Default::default()
    };
    // The worker's resolved alias is authoritative, even if the workspace
    // cached a different root at turn start.
    let pilot = execution_project == Some(project);
    if pilot {
        execution::append(row, &mut model);
    }
    let resource = Resource {
        attributes: vec![
            attr("service.name", StringValue("caelum".into())),
            attr("resonance.version", IntValue(if pilot { 3 } else { 1 })),
        ],
        ..Default::default()
    };
    Some(
        ExportTraceServiceRequest {
            resource_spans: vec![ResourceSpans {
                resource: Some(resource),
                scope_spans: vec![ScopeSpans {
                    spans: vec![model],
                    ..Default::default()
                }],
                ..Default::default()
            }],
        }
        .encode_to_vec(),
    )
}

#[cfg(test)]
mod tests;
