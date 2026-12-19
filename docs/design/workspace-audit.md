# Caelum workspace audit · v0.1.308

**The workspace is clearest when it tells you what changed and lets you keep your place. It is weakest when the same position silently acquires a different meaning.** A second click can act on a different command. A permission can squeeze the active conversation out of view. A failed check and a clean run can look identical when folded.

Start with those three cases. Keep the reading column, the direct session list, and the restrained Vercel palette as controls. [See the implementation comparisons](#implementation-comparisons).

## Evidence and priorities

Baseline: [macOS arm64 release v0.1.308](https://github.com/caelurium/caelum/releases/tag/v0.1.308), also `main` at `38cfb41c`, December 19, 2026. The annotated plates below are crops of **native Rune renders**. No app content was redrawn. The release executable rendered 38 fixture labels in both appearances and sizes (152 states), plus targeted input replays. Standard windows were 1280 × 1000, 1512 × 950 or 1512 × 982 pt; compact was 800 × 620. Geometry comes from the element trees, in points; images were captured at 2×. A short window and Compact *density* are different tests. These captures use the fixture density.

**Observed** means visible pixels, tree values or replay results. **Interpretations** below are design judgments. Frequency estimates describe opportunities per workflow, not usage telemetry. Ratings are ordinal, not a computed score. Consistency covers both visual and interaction mismatches. Confidence is in the diagnosis, not the proposed remedy.

| Order | Task | Exposure | Severity | Comprehension | Efficiency | Consistency gap | Confidence | Potential gain |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 1 · Now | Decide one request | Occasional, concurrent work | Critical | High | Medium | High | High | Very high |
| 2 · Now | Navigate a short window | Frequent on laptops | High | High | High | High | High | High |
| 3 · Now | Verify the agent's work | Frequent with tools | High | High | Medium | High | High | High |
| 4 · Next | Open the first folder | Once per new setup | High | High | High | Medium | High | High |
| 5 · Investigate | Return by keyboard | Frequent | Medium | Medium | High | Medium | Medium | High |
| 6 · Test | Compose while monitoring | Occasional, busy turns | Medium | Medium | Medium | Medium | Medium | Medium |
| 7 · Test | Inspect a recorded change | Frequent in review | Low | Medium | Low | Medium | Medium | Medium |
| 8 · Keep | Follow live tools | Frequent | Low | Low | Low | Low | High | Low |

## 1. One gesture should decide one request

![Two requests in the same session, after one tap, and after two taps at the same point](previews/audit-decision.png)
![The foreground card and Overview both name the scope of the decision](previews/audit-scope.png)

**Task.** Allow the test command in another project while staying in the current draft.

**Observed · 01–03.** In `approval-floating` at 800 × 620, tap (263, 542) at 0.45 s. `cargo test` gives way to `cargo clippy`; the new button occupies the same rectangle. Replay from the start with a second tap at 0.56 s. The first request returns with “Waiting for the current decision” and both actions disabled. This occurred in both appearances. The [candidate selection](../../apps/desktop/src/live/approval_rules.rs) chooses the first unblocked request and falls back to the first when all are blocked. This is evidence about pending decisions in the fixture; it does not establish execution by a provider.

**Observed · 04–05.** The foreground offers **Allow once**, **Allow similar in session** and **Deny**. Overview uses **Allow once**. The background **Approve** dispatches the same one-time decision. The project, thread, command and queue position are useful; the card also keeps the unrelated draft available.

**Impact.** A double-click can decide a command the user had no time to read. The least contextual surface is also the least explicit about scope. This outranks all aesthetic changes.

**Experiment.** A: accept the first press of a native multi-click sequence for either decision, label the one-time action consistently and keep immediate advance. B: retain the first request until acknowledged. Prefer A: B would block independent work during network latency. **Pass:** the two-tap replay issues one decision, the next request remains actionable, a deliberate subsequent action works, and keyboard activation, denial and unrelated drafts stay independent. Check the actual request IDs, not just the button colour.

## 2. Recover browsing space before increasing project weight

![Normal compact project feed, an approval with the default sidebar, then the same approval after resizing](previews/audit-capacity.png)

**Task.** Find another project while a background request waits. **Observed · 06–08.** The six destinations consume 198 pt. At 620 pt high the list starts at y = 291 and has 274 pt, enough for three complete rows in three groups. In `approval-floating` it gets 96 pt: one complete row. The current session starts at y = 413, below the clip at 387. Drag the sidebar grip left 120 pt to its 200 pt minimum: the command wraps, the list gets 80 pt, and Settings and provider controls span y = 602–632. The bottom 12 pt are outside the window. This is a layout defect, not a preference for density.

**What works.** In the populated feed, project names and session titles share x = 42. The badge, guide, 32 pt heading, current-project check and selected fill separate the levels. The selected and unread titles use Inter 600 against 500 for ordinary rows. Ages sit on the secondary line. Hovering `Ship the refreshed landing page` replaces its age with actions while its title stays at (42, 419), 250 × 20. Folded groups keep their highest-priority mark. These choices make sense.

**Impact.** A bolder project heading cannot reveal an absent destination. Enlarging titles or reducing all 54 pt session pitches would trade reading clarity for an avoidable space problem.

**Experiment.** A: pair navigation destinations in short windows, keeping 30 pt targets and every label where they fit. On very narrow sidebars compare a compact icon row for the four global destinations with labelled Chats and Projects. B: keep the vertical list and move the permission to the existing bottom strip. Prefer A if it recovers a second project without borrowing from the transcript. Base the switch on available space, not incoming requests. **Pass:** two complete project/session pairs in the default pending fixture, entire footer and decision actions inside the resized sidebar, no extra clicks, no jump in navigation as permissions arrive. Check keyboard order, session search, folding and the wide layout.

## 3. Preserve evidence when folding steps

![Same retry history closed and open: no outcome at rest, then a failed search, exit 101 and successful retry](previews/audit-outcome.png)

**Task.** Decide whether a claim that tests passed warrants inspection. **Observed · 09–11.** The 28 pt disclosure says “1 thought · 1 read · 3 tool calls” and “59.0s”. Opening it shows a failed search, a failed `cargo test retry` (101) and a later successful test. Separately, `work-fold-exit` contains a completed command with exit 1 under a normal-looking disclosure. The explanatory reply in that fixture claims a pass. The [fixture](../../apps/desktop/src/evaluation/work.rs) is a deliberate stress case, not a measure of agent accuracy.

**Impact.** Counts describe effort, not outcomes. A reader must either open every group or trust prose. Expanding every failure automatically would make routine retries dominate the reply. A failed attempt is evidence; it does not by itself mean the session needs intervention.

**Experiment.** A: show a quiet failed-step count inside the existing collapsed row; retain the latest live action and disclose details on expansion. B: show only the last failure, risking a false impression of finality. Prefer A. **Pass:** distinguish zero, one and two failed steps without expanding, including non-zero exits and VM work. No “session failed” implication, duplicate warning on expansion, diagnostic dump, extra row, or loss of elapsed time. Ask readers to identify the successful retry separately from the failed attempts.

## 4. The first project is hidden behind an empty search

![Empty Home, the destination chooser with only No project, and the management menu revealing Open folder](previews/audit-first.png)

**Task.** Start work in a local repository on a new installation. **Observed · 13–15.** On `home-empty`, opening **No project** focuses a search field above one already-selected result, **No project**. **Open folder…** appears after opening the 24 pt management ellipsis. ⌘O already skips this path.

**Impact.** Search implies that typing a folder can find it. A new user can plausibly conclude that projects are unavailable. The centred destination and draft are otherwise a strong introduction, with a distinctive background that disappears once reading begins.

**Experiment.** Move **Open folder…** from management into the empty picker's results, only when there are no project destinations. Keep projectless chat and the keyboard shortcut. Compare with changing the empty trigger itself to **Choose project…**, which may obscure the current target. **Pass:** a first-time user reaches the system picker in two clicks from Home, can back out with the draft intact, and can still intentionally send without a project.

## 5. Keyboard return and visual selection can diverge

![Compact tab before and after navigating to website and returning via Control Tab](previews/audit-focus.png)

**Task.** Check another project and continue typing. **Observed · 16–18.** With seven tabs, the active tab goes from 299 pt at 1512 to 132 pt at 800. Its 224 pt title gets 74 pt. The sidebar still fits the full 246 pt title in 250 pt, and the switcher retains full names. In `thread-tabs`, click `t-local-4`, press Ctrl+Tab, then type `check`. The tree has `live-draft-0` back, `t-local-4` still focused and no typed text in the editor. A draft entered before a sidebar round trip to Rune and back survives exactly. These are separate tests.

**Impact.** Returning restores content but may leave a typist addressing an inactive tab. A tab-strip user may *want* focus to stay in navigation. Neither typing intent nor OS focus transfer can be inferred from a selected fill.

**Experiment.** Compare restoring focus by role (editor to editor, tab to selected tab) with always focusing the editor. Protect open popovers, review, Terminal and keyboard tab traversal. **Pass:** verify in a real window that the first keystroke reaches the intended surface, the caret and unsent selection survive, and keyboard focus never points at a different conversation after a shortcut. Keep ⌘L as an explicit route.

## 6. Compete for less space above the draft

![Compact expanded subagents and long attached draft](previews/audit-dock.png)

**Task.** Queue a follow-up while monitoring an agent. **Observed · 19–21.** Eight subagents and two queued prompts produce a 325 pt dock. “Working…” sits above the more specific “1 waiting · 6 running · 1 completed”. The waiting task is first. A long draft with two attachments occupies 370.4 pt, leaving about 183 pt between the top rule and the dock. In a stacked split, a shared 148 pt composer repeats shortened pane titles beside the draft.

**Impact.** The generic line costs reading space when expanded. The nearby split target, however, answers a consequential question: which agent will receive this message? Removing all repeated context here would be a mistake.

**Experiment.** Compare merging the queue count into the expanded task heading when it fits with keeping separate rows and reducing the task viewport by one item. Do not move Stop or hide a waiting task. **Pass:** show one extra 24 pt prose line at 800 × 620, retain task order and queue access, and preserve send target, caret, selection and undo on pane switch. Reject if users send to the wrong pane or need an extra expansion.

## 7. Separate patch history from review actions

![Inline patch, expanded file index and recorded inspector for the same turn](previews/audit-review.png)

**Task.** Verify one file, inspect its siblings, then attach a recorded line. **Observed · 22–24.** The first hunk appears inline and in the inspector. The 476 pt summary has **Review** while the 436 pt recorded diff has **Review all**. The selected file stays highlighted in the three-file index. At 800 pt the single-file view becomes a page. Escape in both layouts returns focus to `turn-summary-file-0-reply-0` and restores the draft.

**Impact.** The two actions compete more than the two hunks. The transcript is a chronological record; the summary is navigation; the inspector is a recorded snapshot, distinct from the current checkout in Changes. Hiding the inline patch could shift reading position and lose intermediate edits.

**Experiment.** Compare keeping only the inspector's full-review action while it owns this exact turn with giving both actions distinct scope if their selection behaviour differs. First check selection carry-over. **Pass:** navigate all three files, attach selected lines from the snapshot after a later checkout edit, and return without losing focus or scroll position. Keep inline Review when the inspector closes, displays another turn, or becomes a page.

## 8. Keep the live command when its step goes offscreen

![The compact tool header is above the fold; scrolling reveals the command and moves the header offscreen](previews/audit-activity.png)

**Task.** Tell which test is running while reading earlier steps. **Observed · 25–28.** At 1280 × 1000 the group and expanded step both name `cargo test --workspace`. At 800 × 620 the dock starts at y = 462 while the detailed command starts at 505. A 210 pt scroll puts the step at 332 and the header text at −9. Removing the command whenever a group is open would erase the only visible command in the first compact frame.

**Judgment.** The ring finds a busy tab; the sidebar locates background activity; the transcript names the work; the dock signals Queue and Stop. Those are different jobs. Keep them. **Experiment only if repetition still distracts:** suppress the *header copy* while the corresponding detailed step is fully visible. **Pass:** whenever either row is on screen a reader can name the command; no flicker, header reflow or scroll movement. A static repeat is preferable to a jumping target.

## What to protect

| Mode | Foreground | Evidence and boundary |
| --- | --- | --- |
| Reading | Reply and reading position | `vercel-solo`: prose, code, summary and draft share x = 312 and 656 pt width. Inter 15/24, 12 pt paragraph gaps, 16/24 semibold subheading, 14/23 editor and OpenMono 12/16 metadata express separate roles. At 1512 pt the catch-up column is still 656 pt. Preserve “New since”; white space below a short reply is useful growth room. |
| Directing | Destination, editor, send mode | Home's stepped wordmark, the related activity matrix and project badges carry identity without taxing every line. The SSH target exposes `build-box` at rest and `/srv/caelum` in the menu. Keep branch and host distinct. Worktrees separates active work from merge/idle history. |
| Monitoring | Decisions, then live work | Overview groups two waiting, two running and four settled sessions, folding settled work. The question takes over the composer; a background approval stays with its owner. The optional Workspace monitor repeats counts on Overview but also shows machine health. Automations has a separate results inbox: Overview is a session triage surface, not a universal inbox. |
| Reviewing | Diff and selection | At 800 pt the Files pane is 400 pt; selected `main.rs` and modified `workspace.rs` remain distinguishable. PR review keeps the destination next to **Address 1 selected comment**. The compact terminal and composer both end at y = 529 above the permission strip; at 1280 both end at 982. The surfaces belong together without extra borders. |
| Comparing | Aligned values | Statistics fits four metrics, a 30-day chart, token mix and model costs at 800 pt. OpenMono figures align on the right. The chart is capped at 60 days; filter totals can be longer. Settings retains 232 pt theme controls. Keep the linear comparison scales. |

In light and dark, selection uses fill plus weight, requests use text plus amber, and changes use signed counts as well as colour. The lighter, finely patterned Home background is less distinctive to my eye; that is a preference, not a reason to alter contrast throughout the product. The measured type scale and zero tracking do not establish a problem with optical sizing. If comprehension tests identify one, compare Inter with Geist, Plex Sans or SF Pro at matched metrics, keeping the theme, wraps, content and pane geometry fixed. Test moving numerals for jitter before introducing more monospaced type.

## Interaction evidence and limits

- Native `--design-fixture --script` replays exercised the sidebar grip, hover, project switching, tab pinning, tool expansion, scrolling, permission decisions and review return. Dragging the second tab 210 pt at 1512 pt moved it to fourth and selected it. The titlebar switcher and project pin solve different problems.
- The separate `--fixtures` interaction script showed the second draft at 8 s and a streaming first session at 9 s after sending. That harness has older chrome; it is evidence for the simulated sequence only. Some project-switch replays reported unkeyed sibling shifts. These warnings alone do not establish visible instability.
- In headless Statistics, Tab → End → Left after Refresh put focus on Oct 29 (9 steps), while the visible readout stayed at 393 steps. The [runtime](../../apps/desktop/src/live.rs) and [test helper](../../apps/desktop/src/tests.rs) mirror presented focus into app state. Verify with the running app before treating the capture as a defect.
- Live checks still needed: OS focus and accessibility announcements, text input methods, trackpad resizing, held-key repeat, interruption during a real stream, network latency, and reduced-motion transitions. A virtual clock is not an input-to-display measurement.

### Reproduce

Use the release binary at the baseline commit with [the capture harness](../../apps/desktop/preview/capture.py). Its standard scale is 1; for the audit, set the generated `--scale` argument to `2`. Read `rect` in logical points. Use the same fixture, time, size, theme, density and interaction sequence for each comparison.

```sh
make previews PREVIEW_ARGS="target/baseline --binary /path/to/caelum-desktop --only approval-floating --only session-feed --only work-fold-failed --only work-fold-live-hover --only turn-summary-diff"
```

Additional compact replays use `--design-fixture --size 800x620 --scale 2 --at 1.65 --scene NAME --script events.json --tree tree.json --snap view.png`. Start each from a fresh fixture:

| Scene | Input in seconds |
| --- | --- |
| `approval-floating` | `tap` x 263, y 542 at .45; repeat at .56 for the two-tap case |
| `approval-floating` | `drag` `sidebar-grip` at .20, dx −120, duration .40 |
| `work-fold-failed` | Press `live-work-fold-opencode-tool-search` at .25 |
| `home-empty` | Press `home-destination-trigger` at .20, then `picker-manage` at .50 |
| `thread-tabs` | Press `t-local-4` at .25, Ctrl+Tab at .80, type `check` at 1.30 |
| `work-fold-live` | Open `live-work-fold-opencode-work-reasoning-0` at .15; scroll `live-transcript-0` by −210 at .70 |
| `turn-summary` | Expand `turn-summary-toggle-0-reply` at .25, open `turn-summary-file-0-reply-0` at .50, Escape at .94 |

## Implementation comparisons

These follow the [original audit](https://github.com/caelurium/caelum/blob/342ed979/docs/design/workspace-audit.md). Each comparison uses the same native fixture, 800 × 620 pt window, appearance and input up to the indicated step. The numbers below are measurements from the element trees. The choices are design judgments.

### One decision per gesture

![After two taps on the release and the chosen design, then after a deliberate third tap](previews/audit-result-decision.png)

**51–53.** Two taps 110 ms apart used to leave both decisions pending. Now the lint command is still available, with the one-time scope explicit. A new press at 1.25 s decides it. Repeating **Deny** also advances once. Keeping the queue moving lets someone decide a second request before the first acknowledgement arrives. The [regression tests](../../apps/desktop/src/tests/approval_rules.rs) check the outgoing request IDs and held Space separately.

### Keep the composer in place

![Bottom strip and paired navigation, with the same request, draft and session selection](previews/audit-result-layout.png)

**54–55.** Both approaches restore the selected conversation below the waiting one. The bottom strip takes 89 pt from the conversation. Pairing destinations saves 96 pt in the sidebar alone; correcting the approval's scroll area recovers a further 4 pt here. The composer stays at y = 492.

| Session viewport | Release | Bottom strip | Paired navigation |
| --- | ---: | ---: | ---: |
| Feed, 312 pt sidebar | 274 pt · 3 full rows | 274 pt · 3 | 370 pt · 5 |
| Request, 312 pt | 96 pt · 1 | 185 pt · 2 | 196 pt · 2 |
| Request, 200 pt | 80 pt · 0 | 185 pt · 2 | 160 pt · 1 |

![The narrow release, an icon shortcut experiment, paired labels and the next request](previews/audit-result-narrow.png)

**56–59.** At 200 pt the bottom strip fits one more complete row, but the paired design retains the current title and more reading space. Four icon shortcuts above Chats and Projects needed the same three rows as six names. Keep the names. The footer now ends at y = 612 instead of 632. Both decisions stay at y = 527 through the queue, including with search open. Long commands scroll independently.

The layout responds to the sidebar body, including when it floats over an inspector. Taller sidebars keep the single column. In the paired layout, ↑ from Projects lands on Automations, ← on Pull requests, ↓ on Chats. Selection stays in the original conversation until activation. The search replay found Rune, and the unsent draft survived switching projects and back.

### Describe attempts, retain the breakdown

![The same five steps in light and dark: release, condensed count, and chosen detailed count with failures](previews/audit-result-work.png)

**60–62.** The condensed total is shorter but loses the difference between reading and running tools. The full breakdown, two failed attempts and 59.0 s fit the same 28 pt row. The accessible description includes the count. Opening the group replaces that count with step outcomes, including the successful retry. The separate exit-1 example shows **1 failed**. A clean group gains no status text. Whether people interpret the count as earlier attempts still needs a reader study.
