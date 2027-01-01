# CLI

Use `caelum` to chat, send a single prompt or list sessions from a terminal.
These commands work without the desktop app.

## Install

- **Apple Silicon Mac:** download the `caelum-cli` archive ending in
  `aarch64-apple-darwin.tar.gz` from the [latest release](https://github.com/caelurium/caelum/releases/latest).
  Extract it and put the `caelum` executable in a directory on your `PATH`.
- **Linux:** the AppImage is the desktop app. To build the CLI, follow the
  [development prerequisites](development.md#prerequisites), run `make cli`
  from the repository root, and put `target/debug/caelum` on your `PATH`.

Run `caelum --help` to check the installation. You also need a configured
agent: [Codex](codex.md#setup) (the default), [OpenCode](opencode.md#setup)
or Antigravity (`agy`).

## Work in the current folder

Run these examples from a project directory. Choose the command you need:

```sh
caelum chat
caelum run "How do I run the tests here?" --project .
caelum chat . --provider opencode
caelum sessions . --provider opencode
caelum chat . --provider antigravity
```

Replace `.` with a directory path to work elsewhere. `chat` and `sessions`
take the folder as a positional argument; `run` uses `--project`.
Type `/quit` or `/exit` to leave a chat. When prompted to allow an action,
`y` approves it once and **Enter** denies it. If Antigravity offers `always`,
type `always` to let it remember the decision.

To resume a conversation, copy its ID from `caelum sessions` and pass it to
`chat` or `run` with the same provider and project. For example, replace
`SESSION_ID` with an ID from the OpenCode listing above:

```sh
caelum chat . --provider opencode --session SESSION_ID
```

## Control running desktop sessions

`caelum mcp` serves session tools on standard input and output. `caelum chat`
and `caelum run` automatically offer [these tools](api.md#mcp-in-local-sessions)
when the desktop API is reachable. See [OpenCode registration](opencode.md#cross-session-tools)
for persistent access from OpenCode.

## Open the desktop app (macOS only)

Run `caelum .` to open the current folder in the installed Caelum app.
Omitting the subcommand launches the desktop app, even if it’s already
running with its window closed. On Linux, open the app and press **Ctrl+O**.
