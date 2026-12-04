Here’s a high-level view of Caelum’s architecture:

```mermaid
flowchart LR
  subgraph Interfaces["Interfaces"]
    Desktop["Desktop app<br/>Rune UI · native editors"]
    CLI["CLI<br/>Terminal workflows"]
  end

  subgraph Shared["Shared application core"]
    Core["caelum-core<br/>Workspace · Runtime"]
    State["Workspace state<br/>Sessions · drafts · queues"]
    Runtime["Bounded async runtime<br/>Commands · events · stale-result guards"]
    Protocol["caelum-protocol<br/>Serializable contracts"]
    Core --- State
    Core --- Runtime
  end

  subgraph Adapters["Provider adapters"]
    Codex["Codex"]
    OpenCode["OpenCode"]
    Boat["Boat"]
  end

  subgraph Services["Workspace services"]
    Files["Project files<br/>Search · read-only previews"]
    Changes["Git and GitHub<br/>Worktrees · pull requests"]
    Store["Local persistence<br/>Drafts · preferences · session history"]
  end

  subgraph Hosts["Execution hosts"]
    Local["Local machine<br/>Provider process and checked-out repository"]
    Remote["Remote machine<br/>Isolated VM checkout"]
  end

  Desktop --> Core
  CLI --> Core
  Runtime --> Protocol
  Protocol --> Codex
  Protocol --> OpenCode
  Protocol --> Boat
  State --> Store
  Runtime --> Files
  Runtime --> Changes
  Codex --> Local
  OpenCode --> Local
  Files --> Local
  Changes --> Local
  Boat --> Remote
```
