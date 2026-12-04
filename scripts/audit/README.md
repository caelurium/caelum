# Repository instruction audit

This is an audit record, not a set of instructions. All file sizes and claim
locations refer to `ce9b3f45a59de51bab4cc6c4b17c2c2aadf0a7be`, **before** the
edits. For example, `git show ce9b3f45:AGENTS.md | cat -n` recovers the text
even for a claim that no longer exists on the branch.

`files.tsv` inventories 39 tracked files (306,581 bytes). Only `AGENTS.md`
(5,377 bytes) was injected as project guidance in the audit session. The
remaining 301,204 bytes were available on demand, not a 301-kB prompt. There
were no tracked skills, Cursor rules, or nested agent instruction files. Host
skills, global instructions and ignored dependency trees are outside this
inventory. Provider prompts shipped *by* Caelum are product behavior, not
instructions for working *on* Caelum.

In particular, `crates/caelum-core/src/opencode/config.rs` installs an
orchestrator prompt in the user's OpenCode configuration. Title prompts
(`codex/titles.rs`, `antigravity/titles.rs`), side questions, VM continuation,
task steering and review-feedback drafts also send text at runtime. Removing
those would change the shipped product; none is an arm in the developer-context
experiment. The JSON performance records and preview images in `docs/` are
evidence, not additional instruction files.

The claim inventories distinguish restatements (R), mechanically enforceable
contracts (E) and judgment (J). Human-only material (H), including legal
notices, operations and historical measurements, is not a candidate for
deletion merely because an implementation agent did not consult it. A test
of one transition is evidence for that transition, not proof that all future
transitions are safe.

| Inventory | Baseline claim groups |
| --- | ---: |
| `root.tsv` | 45 |
| `architecture.tsv` | 199 |
| `contributor.tsv` | 127 |
| `performance.tsv` | 288 |

Of the 659 groups, 130 are restatements, 189 enforceable or partially
enforceable, 133 judgment and 207 human reference/history. Read `support` and
`action` together: identifying an enforceable rule is not the same as
implementing a check. `safeguards.tsv` names regressions and remaining gaps
for ten contracts affected by the architecture rewrite.

The static pass reduced the original file set by 25,099 bytes (306,581 to
281,482), including a 1,875-byte reduction in the root instructions. Those
numbers exclude the new audit artifacts and are **not** task-performance scores.

## Blinded ablation: keep the minimal root

| Repository text available | Replicate scores /10 | Median | Median worker seconds |
| --- | --- | ---: | ---: |
| A: baseline root and all references | 10, 10, 10 | 10 | 200.7 |
| B: domain root and four references | 10, 10, 10 | 10 | 219.0 |
| C: one-line root, no references | 10, 10, 10 | 10 | 258.3 |

The task was to upgrade existing OpenCode orchestrator permissions without
losing user overrides. Each fresh DeepSeek worker used a single-commit checkout
with identical code. Four held-out probes, the existing config suite and rustfmt
accounted for six points. A separate GPT judge, given the opaque patches and
build/test outcomes but no arm mapping or worker notes, awarded four points
for preset correctness, refresh routing and regression coverage. Two patches
covered legacy upgrade at unit level without a refresh integration test; the
registered rubric explicitly accepted either. No recurring scored failure.

Neither larger set beat C by the registered two median points. The root now
matches C byte for byte (18 bytes, down from 5,377). No repo skills existed.
This selects what to **inject**, not what humans may read: we retain user
manuals, license notices and historical records on demand. The working repo
is not the doc-free C fixture. There was **no observed score benefit or
penalty** from extra text. One detailed prompt, three runs per arm, and scores
at the ceiling do not establish equivalence on other tasks. Worker times are
descriptive, not a latency benchmark.

**Exposure:** 348 completed tool calls, including 84 direct reads. No read
tool opened a baseline Markdown file. One C worker explicitly ran `cat` on
its minimal `AGENTS.md`. All 38 other paths in `files.tsv` were never visibly
opened. Listing a name was not counted as reading contents. The JSONL streams
omit the rendered system prompt: root files were installed and discoverable,
but automatic injection cannot be independently verified. No cross-trial leak
was observed; this is a transcript audit, not syscall tracing. Four transcripts
showed file-owner metadata. No raw transcripts are published.

One initial pilot was stopped for protocol defects; six later pilot attempts
were excluded because their directory name disclosed the experiment. None
entered the scorecard. The nine scored runs used opaque directories, with
no timeouts or replacements. The [registration](prereg.json) was frozen before
those runs, not before the excluded pilots. The [replay setup](ablation/README.md),
[per-trial scores](ablation/scores.tsv), [exposure audit](ablation/exposure.tsv)
and [blinded grading packet](ablation/judge/JUDGE.md) are available separately.
