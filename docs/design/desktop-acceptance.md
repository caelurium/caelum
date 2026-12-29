# Desktop acceptance

Record one result per platform, provider and scenario. Include the build SHA,
OS, CLI or screen-reader version, target, expected and observed outcome and
any issue link. Use synthetic projects and identifiers; omit credentials,
paths, message contents and provider logs.

## Recovery and concurrency (#690)

For the local server checks, put OpenCode v2 on PATH and run:

```sh
nix develop -c bash scripts/dev/smoke_opencode.sh
```

The runner gives the test process a disposable home and an empty environment
apart from HOME, PATH and TMPDIR. It starts real servers without model calls.
Two concurrent creates in the same project must return distinct IDs. After
shutdown, a fresh provider must resume both IDs concurrently. The other smoke
checks background command output and cancellation. The runner selects only
these two tests. The registered-service test that sends a model prompt is
separately opt-in.

| Target | Setup | Evidence or remaining work |
| --- | --- | --- |
| Local OpenCode | v2 CLI; sign in separately for model turns | macOS arm64, v2.5.1: both server checks passed. Authenticated turns pending. |
| Local Codex | Codex CLI with a test login | Process loss covered by workspace events; real app-server turns pending. |
| Local Antigravity | Signed-in `agy` | Live turn and process loss pending. |
| SSH and Boat | [Disposable checkout](../remote-machines.md) with Codex or OpenCode on the host | Live transport interruption and VM resume pending. |
| Boat-managed Pi | Disposable Boat checkout with Pi | Pending delivery and cancellation checks via Boat, not local process termination. |

For each authenticated target, use two independent checkouts A and B. Keep B
on an independent provider connection for the fault cases. Start a new pair
for each case. Use the normal permission policy and a harmless command that
requires approval in the test environment.

1. Start overlapping replies. Queue two distinguishable follow-ups in A and
   leave different unsent drafts in both editors. Switch panes during streaming.
   Check that output, drafts and the ordered queue remain with their owners.
2. Leave A at a question or approval. Answer in one pane and cancel the other
   turn. Only the targeted request should resolve. Repeat with the panes swapped.
3. Interrupt A after submit but before acknowledgement: stop its disposable
   server or disconnect its test transport. B must continue receiving output.
   Reconnect and inspect provider history before any manual retry. Check that
   an unconfirmed send is recoverable and was not automatically sent twice.
4. Quit with a pending request, a draft and queued work. Relaunch against the
   same state. Verify draft contents, queue order and paused delivery, then
   resume explicitly. Only requests still pending upstream should reappear.

`make check` exercises `disconnect_preserves_queues_and_drafts_while_another_checkout_streams`
with colliding remote IDs, plus bounded reconnect, stale history and restart
tests. These exercise application state rather than authenticated transports.

## Keyboard and assistive technology (#692)

Run the following sequence at 800 and 1280 points, in light and dark appearance.
Repeat with reduced motion enabled. Use Tab and Shift+Tab for traversal, arrows
inside groups, Space for buttons and Escape to leave overlays. At each step
check that focus is visible, in view and can move in both directions.

| Exercise | Expected result |
| --- | --- |
| Open a folder with the [platform shortcut](../desktop.md#shortcuts), start a chat and type a draft | The editor announces its purpose and retains the draft when changing views. |
| Open enough threads to overflow. Focus **Open threads**, press Enter, End, Escape, then Space, Home, Enter | Escape returns focus without changing selection. The first thread opens with its full accessible name, selected state and expanded project. |
| Open a split via the palette; switch panes and answer a question or approval | The active pane and choices are identifiable. A background reply cannot take focus or repeatedly announce each token. |
| Open Changes, move between files, inspect a diff, dismiss it and return to the editor | File and line actions are named. Escape dismisses the top surface first. Draft text and caret survive. |
| Traverse a long sidebar and transcript, then open and dismiss a modal | Newly visible rows have stable names; focus stays inside the modal until dismissal, then returns to its trigger. |

The Rune regression `keyboard_switcher_restores_focus_and_exposes_grouped_titles`
starts with focus on the switcher. It covers activation, cancellation, focus
return, selection and tab semantics in both sizes and themes with reduced
motion. It does not exercise OS traversal to the trigger or spoken output.

| Platform | Manual status |
| --- | --- |
| macOS with Keyboard Navigation and VoiceOver | Pending physical keyboard, spoken focus, live announcements and contrast checks. |
| Linux with Orca and AT-SPI | Pending physical keyboard, spoken focus, live announcements and contrast checks. |
