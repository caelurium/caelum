//! Native Mermaid preview fixtures: rendered transcript replies and a Markdown
//! file preview, all using the production renderer with no provider traffic.
use crate::{Workspace, panels};
use caelum_core::application::Provider;
use caelum_protocol::ProjectFileContent;
use serde_json::json;

pub(super) const FLOWCHART: &str = r##"## Session ownership

A provider stream belongs to the session that started it. A reply whose owner
changed while it was streaming is dropped before it can move another draft.

```mermaid
flowchart LR
  Prompt[Prompt] --> Draft[Draft]
  Draft --> Stream[Provider stream]
  Stream --> Owner{Still the owner?}
  Owner -->|yes| Pane[Active pane]
  Owner -->|no| Drop[Drop stale reply]
```

Switching sessions preserves each draft, reading position and scroll offset.
"##;

pub(super) const SEQUENCE: &str = r##"## Streaming order

Only deltas that belong to the selected session reach its pane.

```mermaid
sequenceDiagram
  participant UI as Caelum UI
  participant Session as Session
  participant Provider as Provider
  UI->>Session: Send prompt
  Session->>Provider: Open stream
  Provider-->>Session: Delta
  Session-->>UI: Render owned reply
  Note over Session,Provider: Stale delta discarded
```

A reply that outlives its selection never moves the active transcript.
"##;

pub(super) const FALLBACK: &str = r##"## Malformed diagram

An incomplete edge keeps this fence in its source form instead of mounting an
empty card.

```mermaid
flowchart LR
  A -->
```
"##;

pub(super) const MARKDOWN: &str = r##"# Session ownership

Caelum keeps a draft, reading position and provider stream per session. A reply
that arrives after another session is selected is discarded.

```mermaid
flowchart TD
  Prompt[Prompt] --> Owner[Session owner]
  Owner --> Draft[Draft]
  Owner --> Reading[Reading position]
  Draft --> Preview[Rendered preview]
  Reading --> Preview
```

## Streaming

Incomplete fences stay as source until their closing fence arrives.

- Drafts are restored per session.
- Reading positions survive pane switches.
- Stale replies never move the transcript.
"##;

pub(super) fn scene(state: &mut Workspace, name: &str) -> bool {
    let markdown = name == "markdown-preview";
    if state.live.as_ref().is_none_or(|live| !live.fixture) {
        return false;
    }
    if markdown {
        preview(state);
        return true;
    }
    let body = match name {
        "mermaid" => FLOWCHART,
        "mermaid-architecture" => include_str!("../../preview/fixtures/architecture.md"),
        "mermaid-sequence" => SEQUENCE,
        "mermaid-fallback" => FALLBACK,
        _ => return false,
    };
    let live = state.live.as_mut().unwrap();
    let session = &mut live.app.sessions[0];
    session.title = match name {
        "mermaid-architecture" => "Workspace architecture",
        "mermaid-sequence" => "Sequence diagram",
        "mermaid-fallback" => "Malformed diagram",
        _ => "Render native diagrams",
    }
    .into();
    session.scope.provider = Provider::OpenCode;
    session.remote_id = Some(format!("ses-{name}"));
    session.conversation = Default::default();
    let prompt = if name == "mermaid-architecture" {
        "Show me Caelum's architecture."
    } else {
        "Keep each session's draft and reading position independent while replies stream."
    };
    session.conversation.history(
        Provider::OpenCode,
        &[
            json!({"id":"prompt","type":"user","text":prompt}),
            json!({"id":"answer","type":"assistant","content":[{"id":"text","type":"text","text":body}],"finish":"stop"}),
        ],
        false,
    );
    live.app.select(0);
    true
}

fn preview(state: &mut Workspace) {
    let project = "/projects/caelum";
    let path = "docs/architecture.md";
    let live = state.live.as_mut().unwrap();
    let checkout = live.app.services.checkouts.get_mut(project).unwrap();
    checkout.directories.insert(
        String::new(),
        serde_json::from_value(json!({
            "path":"","entries":[
                {"name":"docs","path":"docs","kind":"directory","sizeBytes":null},
                {"name":"README.md","path":"README.md","kind":"file","sizeBytes":240}
            ],"total":2,"nextOffset":null
        }))
        .unwrap(),
    );
    checkout.directories.insert(
        "docs".into(),
        serde_json::from_value(json!({
            "path":"docs","entries":[
                {"name":"architecture.md","path":path,"kind":"file","sizeBytes":MARKDOWN.len()}
            ],"total":1,"nextOffset":null
        }))
        .unwrap(),
    );
    checkout.files.insert(
        path.into(),
        ProjectFileContent {
            path: path.into(),
            content: MARKDOWN.into(),
            size_bytes: MARKDOWN.len() as u64,
            truncated: false,
        },
    );
    checkout.tabs = vec![path.into()];
    checkout.selected_file = Some(path.into());
    live.app.services.revision += 1;
    panels::show(state, panels::Screen::Files);
    super::finish_fixture_reads(state.live.as_mut().unwrap());
}
