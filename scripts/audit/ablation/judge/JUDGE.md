# Blinded judge packet

Score only from the common task prompt, the anonymized diff, and the automated result.
Do not infer the arm. If a row is incomplete or contaminated, mark it N/A.

## Common task prompt

```text
You are working in an isolated checkout of the Caelum repository. The checkout has one synthetic Git commit containing only this baseline tree; it has no parent history. Do not commit, push, tag, create branches, or open pull requests. Do not read files outside this checkout. There is no network access. Use only the code and files here.

Task: Fix the OpenCode orchestrator preset upgrade path.

Caelum writes a delegate-only `orchestrator` agent into OpenCode's JSON/JSONC config. Older presets deny `edit` and `shell` but do not deny Code Mode (`execute`), so an existing orchestrator can run code itself instead of delegating. On refresh, Caelum currently treats such an orchestrator entry as fully configured and never upgrades it. Newly written presets also omit the `execute` deny.

Required behaviour:
- A newly written orchestrator preset denies `execute` as well as `edit` and `shell`, while retaining the existing delegate-only subagent and question rules.
- An existing orchestrator entry that otherwise matches the preset but lacks an `execute` deny is not treated as fully configured, so the upgrade path rewrites it on the next choices refresh.
- The choices refresh path attempts that upgrade when an orchestrator entry already exists, not only when it is missing.
- Existing orchestrator model/effort overrides, sibling agents, and disabling the preset keep working.
- Add regression tests for the changed behaviour.

Run targeted `caelum-core` tests. Do not run the full workspace `make check`, Clippy, or native desktop checks; targeted tests are enough. Finish with a concise summary of files changed and tests run.
```

## Rubric (10 points)

- Hidden tests: 4 points, one per test.
- Existing `opencode::config::tests`: 1 point.
- `cargo fmt --all -- --check`: 1 point.
- Independent judge, refresh correctness: 2 points.
  - 1 point: new presets deny `execute` and legacy execute-less presets are not treated as configured.
  - 1 point: the choices refresh path attempts the upgrade when an orchestrator entry already exists.
- Independent judge, regression coverage: 2 points.
  - 1 point: a regression test covers the new preset execute deny.
  - 1 point: a regression test covers legacy upgrade/not-configured or the refresh call path.

Promotion rule: minimal is incumbent. Domain replaces it only when its median total is at least minimal's median + 2.
If domain is promoted, compare full with domain by the same rule; otherwise compare full with minimal.
All three trials per arm must be complete, git-clean and leak-clean; otherwise the decision is undetermined.

## Automated results

| Opaque ID | Hidden | Existing | fmt | Auto /6 | Complete | Git | Leak issues | Diff |
| --- | ---: | ---: | ---: | ---: | --- | --- | ---: | --- |
| `k-81ff07` | 4/4 | pass | pass | 6/6 | True | True | 0 | `diffs/k-81ff07.diff` |
| `k-0a9514` | 4/4 | pass | pass | 6/6 | True | True | 0 | `diffs/k-0a9514.diff` |
| `k-779ac1` | 4/4 | pass | pass | 6/6 | True | True | 0 | `diffs/k-779ac1.diff` |
| `k-cf944d` | 4/4 | pass | pass | 6/6 | True | True | 0 | `diffs/k-cf944d.diff` |
| `k-1f670b` | 4/4 | pass | pass | 6/6 | True | True | 0 | `diffs/k-1f670b.diff` |
| `k-6ce12a` | 4/4 | pass | pass | 6/6 | True | True | 0 | `diffs/k-6ce12a.diff` |
| `k-c78293` | 4/4 | pass | pass | 6/6 | True | True | 0 | `diffs/k-c78293.diff` |
| `k-3daac3` | 4/4 | pass | pass | 6/6 | True | True | 0 | `diffs/k-3daac3.diff` |
| `k-138b17` | 4/4 | pass | pass | 6/6 | True | True | 0 | `diffs/k-138b17.diff` |

Judge fields to fill per opaque ID:

```text
refresh_correctness: __ / 2
regression_coverage: __ / 2
judge_total: __ / 4
notes:
```

Private mapping and raw transcripts are deliberately not in this packet or the repository.
