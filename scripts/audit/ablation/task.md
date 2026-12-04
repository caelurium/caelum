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
