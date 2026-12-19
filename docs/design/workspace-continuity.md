# Where Caelum loses your place

The [first audit](workspace-audit.md) found three immediate fixes. This pass follows one working session: **start a draft, check a second project, monitor its work, then bring a line of evidence back to the draft**. A selected tab, an active editor and a selected diff line each make a promise about what the next input will do. Three of those promises break in native replays.

## Priority

These are judgments about likely exposure, not usage statistics. In order of design value:

| Task | Exposure | Severity | Comprehension | Efficiency | Consistency gap | Confidence | Potential |
| --- | --- | --- | --- | --- | --- | --- | --- |
| Switch projects by pointer | Frequent | High | High | High | High | High | High |
| Return to an editor | Frequent | High | High | High | High | High | High |
| Review a selected line | Frequent in review | High | High | High | High | High | High |
| Start a project or draft | Every new task | Medium | Medium | High | Medium | High | High |
| Read while directing workers | Busy turns | Medium | Medium | Medium | Medium | High | Medium |

## A tab can close under a stationary pointer

![A fixed point in the website tab moves over a different tab after selection; Ctrl+Tab and Space disagree about the active thread](previews/continuity-input.png)

**63–65 · Observation.** `thread-tabs`, 1512 × 950. One tap at (694, 22) at 0.35 s selects website. Its left edge moves from 620 to 429 as the first tab trades a conversation title for a project name. A second tap at the same point at 0.55 s **closes website** and activates Workshop. At 0.90 s instead, it activates Workshop with website still open. These are separate runs. The markers locate the input, not a reconstruction of the moving close target. Of 13 sampled x positions from 638 to 705, all selected website on one tap; five closed it on two taps 200 ms apart. Both themes agreed. This removes a tab, not the underlying session.

**Why it matters.** The tab strip gives a precise title when selected and a useful project map at rest. The price of trading one for the other is that the same location can point to three actions. **Compare** fixed allocation across tabs with holding their actual widths only while the pointer works in the strip. **Pass:** the same taps stay on website, an intentional close still works, and leaving reveals the full active title. Preserve drag, grouping, pins and the seven-tab fit.

**66–67 · Observation.** `thread-tabs`, 800 × 620 and 1512 × 950. Press `t-local-4` at 0.25 s, Ctrl+Tab at 0.80 s. Caelum is selected but `t-local-4` retains focus. Space at 1.20 s **returns to website**. In a separate replay, append ` continued` after returning: the initial `My draft` survives but the new text is absent. After switching with an arrow, Ctrl+Tab can also leave a visible focus ring on the old tab.

**Why it matters.** A typist can lose their next words. Keyboard users should also be able to stay in the tab strip. **Compare** always sending shortcuts to the composer with preserving deliberate keyboard navigation. **Pass:** typing reaches the selected draft on the first keystroke, arrows still traverse tabs, and the focused tab never belongs to the previous project. Check independent selections, undo, switcher, questions and guarded surfaces.

## Review has two incompatible entry points

![Review from the transcript resets to the first file; Review all in the inspector keeps the second file and selected line](previews/continuity-review.png)

**68–73 · Observation.** `turn-summary`, 1280 × 1000. Open the file index at 0.20 s, the second row at 0.45 s and select the added line via the gutter (875, 216) at 0.95 s. Choose either action at 1.35 s. **Review** in the transcript starts again at `session.rs`, offering **Add patch** for the second file. **Review all** in the inspector stays on `composer.rs` and offers **Add selection**. The latter attaches just the recorded line. Both lead to the same three-file page.

**Why it matters.** Taking the wrong route can turn a line into a whole patch. At 800 pt, single-file review already takes over the window, so even moving to the next file means leaving the single-file view. The immutable patch, chronological preview and return to the originating row are valuable. **Compare** going straight to the full review at the chosen file with keeping an individual file at full width and moving between siblings there. **Pass:** one unambiguous route to widen the current review; the selected line, file, session and draft follow it. No penalty for a one-file turn.

## Starting and monitoring compete with the text

![The Home editor moves when suggestions disappear. Expanded tasks and messages leave little of the conversation visible.](previews/continuity-space.png)

**74–75 · Observation.** The [empty destination picker](workspace-audit.md#4-the-first-project-is-hidden-behind-an-empty-search) makes opening a folder a three-press detour. With a project selected, typing one line in `home` removes the starter. The editor moves down 21 pt at 800 × 620 and 23 pt at 1280 × 1000. Deleting the line reverses the movement. Nothing wrapped. A useful suggestion has become part of the centring calculation.

**Why it matters.** A first-time user needs a way in; a returning user needs a steady place to type. **Compare** putting Open folder in the first picker with making it the first Home action. Centre the draft independently of transient actions. **Pass:** at most two presses to the system chooser, cancellation preserves the draft, sending without a folder stays possible, and entering or deleting a short line leaves the caret baseline and Send fixed.

**76–77 · Observation.** In `thread-subagents`, open tasks, then queued messages. The 325 pt composer grows to 391 pt. Between the 48 pt titlebar and the composer only 163 pt remain. The two scrollers work independently, the request comes first and Stop stays fixed. The generic **Working…** line contributes little alongside the more specific counts.

**Compare** showing three tasks instead of four with sharing a heading between tasks and queue when space permits. **Pass:** gain a line of reading space without losing the waiting task, the queue, specific foreground progress or a direct action. Test opening and escaping each list separately.

## Method

Control: [5414af37](https://github.com/caelurium/caelum/commit/5414af37) from [#716](https://github.com/caelurium/caelum/pull/716). The plates use crops of 2× native macOS fixtures. The observations above come from 188 state captures and 156 tab hit tests with fresh fixture state, including dark and light appearances. Each `tap` is a point input, each keyed press uses the element's centre. Use the [same capture procedure](workspace-audit.md#reproduce) with `--at 2.4`. Wide tab samples: x = 638, 653, 662, 665, 670, 675, 681, 688, 692, 694, 698, 702, 705; y = 22. The gesture timings are simulated, not measured latency. Replays establish reachability and state transitions; how often a person encounters them is unknown.

## Competing layouts

Two experimental native builds, matched by fixture, window, appearance and task. The comparisons below show the trade-offs **before** choosing an implementation. Each comparison uses the corresponding control above. The crops preserve the same point scale. The letter is local to each experiment.

### Project switching

![Seven equal slots versus holding measured slots while the pointer is in the strip. Two keyboard return policies.](previews/continuity-targets.png)

**78–83 · Same seven threads, same keyed click, then move to (700, 409).** A gives each tab 146 pt at 1512. Stable, but the active title gets only 88 pt and the website task stays “Ship the…” even after leaving. B keeps the tab at x=620 for as long as the pointer is in the strip. The short “Ship…” and the gap left by the previous title are the costs. Leaving restores the full title. Repeating the control's coordinates in B, all 13 wide samples kept website selected at both 200 and 550 ms in both themes. At 800 the twelve points inside the tab body still select it; x=530 is inside Close before the very first click.

**84–87 · Two kinds of return.** Click website, Left, Ctrl+Tab. Both select website. A moves focus into the composer. B keeps the focus ring on the active tab so another arrow still works. In a separate trial, start a draft, click website, Ctrl+Tab, paste ` continued`. Both append it in the original editor. The focus results come from the element trees; the keyboard row also varies tab sizing.

### Starting a project

![Open folder inside the empty chooser or directly below the Home editor. Starting a draft without moving the editor.](previews/continuity-drafts.png)

**88–91 · New user, no folders.** A puts the action in the picker, two presses to the system chooser. B puts it in the space normally used for checkout suggestions, one press. The second row opens **No project** in both. A makes that picker useful even without recent destinations. B exposes the folder action before a user discovers the picker. **92–93 · Returning user.** Reserving the starter space in B holds the first line at y=308 and Send at y=358 throughout type, select all and delete at 800. No invisible button remains.

### Reading while agents run

![A smaller task list compared with a shared header, before and after opening queued messages](previews/continuity-tasks.png)

**94–97 · Same eight tasks and two queued messages.** A caps the list at three rows. It saves 28 pt even with both lists open but hides the fourth task. B shares the heading, saves 30 pt even with tasks folded and shows four rows when open. At 800 the completed count moves to the tooltip. B has a serious interaction cost: opening the queue relocates the toggle. Focus lands on **Inspect all**, and Escape then closes the task list instead of the queue. The static screenshot alone misses that failure.

### Reading the next recorded change

![Always showing all files versus paging through recorded changes in a full-width diff](previews/continuity-siblings.png)

**98–100 · Open the second file at 800.** A highlights it in the full review. Every path is one click away, with 532 pt left for code. B steps through the captured files within the single-file view, keeping 776 pt for code and one attachment target. One press reaches `theme.rs`. For a file many places away, B still requires **Review all**. Neither experiment by itself resolves the contradictory review actions on wide windows.

## Implementation comparisons

These compare [the control](https://github.com/caelurium/caelum/commit/5414af37) with [the chosen build](https://github.com/caelurium/caelum/commit/f18a347b). Each before/after pair uses the same fixture, window, theme and input. Live elapsed times can vary. Measurements are in window points. The images are native crops; markers and captions are outside the app.

### Keep the target under the pointer

![Two taps on website, followed by pointer exit. Returning to a draft by shortcut and choosing a working thread from the menu.](previews/continuity-result-tabs.png)

**101–103.** Keep the actual project label and its allotted space while the pointer works in the strip. Highlight the selection immediately. On exit, give the active title the space back. This avoids both the equal-width prototype's short titles and the held-width prototype's gap. At 1512 pt, website keeps x=620 and width 111 during the two taps, then shows **Ship the refreshed landing page** at width 258. The cost is that the old tab still shows its longer title until exit. All seven tabs fit.

| Wide window · 13 starting points per appearance | Website selected | Website closed | Workshop selected instead |
| --- | ---: | ---: | ---: |
| Before · 200 ms between taps | 8 | 5 | 0 |
| Before · 550 ms | 4 | 4 | 5 |
| Now · either interval | 13 | 0 | 0 |

The light and dark results agreed. In the compact window, all 12 body points stayed on website at both intervals (x = 470, 494, 505, 510, 512, 514, 516, 518, 520, 523, 525, 527). The thirteenth point, x=530, was on Close from the outset. A separate press on Close after selecting the body still closes the intended tab.

**104–107.** Ctrl+Tab after a pointer selection now returns to the selected thread's editor. The pasted suffix lands after `My draft`; Space enters a space. Choosing website from **Open threads** with Enter or a click accepts `Returned` immediately. Escape still goes to the menu button. If the user was already navigating tabs with arrows, the visible focus ring follows the selection and the next arrow still works. A choice-only question takes focus on its first answer. Selection replacement and Undo affect the original draft.

### Keep the first draft steady

![Empty Home before and after, then a project starter disappearing without moving the editor or Send.](previews/continuity-result-home.png)

**108–111.** When no project folders are available, **Open folder…** takes one press to reach the system chooser, down from three. It uses the starter position and stays available after typing. Sending a general chat still works. With a checkout, the suggestion disappears on typing, leaving a 28 pt row with no hidden action. That small amount of empty space keeps the editor and Send fixed through type, select all and delete. The measured y positions are 308 and 358 at 800 × 620; 502.25 and 552.25 at 1280 × 1000. Longer drafts can still grow.

### Protect the waiting task and the reading area

![Before and after with two queued messages and eight tasks, then with the queue cleared.](previews/continuity-result-tasks.png)

**112–115.** Keep two independent disclosures. At 800 × 620 the expanded task list shows three rows, with the waiting request first. The fourth row now needs scrolling. The composer shrinks from 325 to 297 pt, or 391 to 363 pt with the queue open too. The editor, Stop and submit controls stay put. Taller panes keep four rows. Opening either disclosure last and pressing Escape closes just that disclosure.

With the queue cleared, specific task counts replace the separate generic **Working…** line, recovering 30 pt even with tasks folded. A pending submission, foreground activity, retry or stop keeps its own status. When a queue exists its heading still carries progress.

### Follow the selected change

![One expansion action for the turn. Move from composer.rs to theme.rs, select a line, expand the review and attach it to the draft.](previews/continuity-result-review.png)

**116–117.** While inspecting this turn, **Review all** is the only route to the full review. Closing the inspector restores inline **Review**. The transcript still shows the chronological patch and its file index. Other turns keep their own actions.

**118–121.** At 800 pt, Previous and Next sit beside the layout selector so changing **Add patch** to **Add selection** cannot move them. Reading the next file takes one press and keeps all 776 pt for code. A single recorded file needs no paging controls. With the diff focused, `[` and `]` work in both layouts. Rows without a patch are skipped; a capture containing several diffs is one transcript row, and the keys visit its individual diffs first.

Changing files clears the previous line. Expanding the same file preserves the selection, including which diff within a capture it belongs to. The third file remains selected through **Review all**, and **Add selection** returns to the original draft with `src/theme.rs`. Back without attaching returns focus to the second row where the inspection began.

### Check the edge of the strip

![A partly visible tab at the edge of a compact window and the position of New thread when opening Workshop from Home.](previews/continuity-result-edge.png)

**122–127.** Holding the label alone still let automatic scrolling bring Close under the pointer. At 800 × 620, tap (588, 22) at 0.35 and 0.90 s. The control closes Workshop and selects rune. The revised strip keeps Workshop at x=556 during both taps and reveals it at x=480 when the pointer moves to (540, 200).

**128–131.** The markers here locate the final centre of **New thread**. From Home, opening Workshop brings in Timeline, Peaceful mode and Attach to project. The plus used to move left 84 pt. In a separate control replay, clicking rune at (659, 22) at 0.72 and 1.30 s actually **created a new draft**. Reserving the standard actions across the open threads keeps the plus at x=627 on both surfaces. The trade-off is less of the next tab visible on compact Home.

### Drop a tab without pausing

![Dragging website to the last slot with and without a pause before release. The last two rows isolate the drag fix.](previews/continuity-result-drag.png)

**132–134.** Drag the second tab, website, to the end of the strip at 1512 × 950. Press at (675.5, 22) at 0.40 s, move to x=695.5 at 0.60 s and x=1284 at 0.80 s. The markers show the drop point over glance. In the control, releasing at 1.00 s lands website seventh. Releasing at 0.80 s leaves it second. Both select the correct conversation, so the mistake is easy to miss until you try to find the tab again.

**135–136.** Same geometry, same input, just the [drag fix](https://github.com/caelurium/caelum/commit/24af4b4c). When the final movement and release arrive together, the app now uses the measured tab under the last move instead of the previous frame's preview. The tab lands seventh at both timings. After closing singularity, dragging to the new last tab also puts website last, including after restoring the saved order.

These results describe simulated native input. They do not estimate accidental-click rates, reading speed or system dialog behaviour on a person's machine.
