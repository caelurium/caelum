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
