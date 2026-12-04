# Caelum

A native Rust desktop and CLI for Codex and OpenCode sessions. Ownership lives
in `docs/architecture.md`; structure and checks in `docs/contributing.md`.

## Ownership and structure

- A feature owns its state, events, keys and registrations. Keep shared workspace
  structs focused on coordination; put new subsystem state with its owner.
- Keep `caelum-core` independent of Rune and desktop rendering.
- Extract an over-cap area before adding behaviour to it, in a separate
  structural PR.
- Put tests beside the feature they cover: sibling `tests.rs`, `*_tests.rs` or a
  capability-specific `tests/` module.
- Keep visibility narrow. Prefer private or `pub(super)` implementation details
  over broadening the public API to accommodate a move.

## Comments and documentation

- Keep comments exceptional: explain a non-obvious invariant, constraint or
  rationale that code cannot. Do not restate nearby code or narrate behavior;
  prefer clear names, types and tests. Use `///` and `//!` for public contracts.
  Preserve comments required by tools, licenses or generated files.

## State and asynchronous work

- Model mutually exclusive lifecycle phases as enums carrying the data valid in
  each phase. Prefer explicit state/event transitions returning effects over
  combinations of booleans, optional values and timestamps.
- Route effects through the existing core command/event runtime. Desktop-only
  effects belong in Rune handlers; core state transitions remain testable without UI.
- Preserve project/provider/session ownership and request generations. Late
  results and timer events for an obsolete attempt must not change newer state.
- Treat timers as events with a recorded deadline and attempt identity. Use the
  subsystem clock and schedule a wake rather than repeatedly polling an idle loop.

## UI and performance

- Keep blocking filesystem, network, process and persistence work off the UI thread.
  Start nonessential launch work after the first frame.
- Return changed from polling only when visible state changes. Stop requesting
  frames when work and animation finish.
- Build mounted rows through virtualization and use memoization where appropriate.
  Use the layout/live-value APIs available in the pinned Rune revision.
- Bound caches by entries and bytes, including decoded image memory.
- Preserve native editor identity, selection, undo history and session-owned scroll.
- Use `docs/performance/README.md` for measurements and report the workload and
  what was measured. Keep diagnostics idle unless there is work to record.

## Verification

- Use the documented checks while iterating and complete `make check` before
  reporting work as finished. macOS is required for native packaging and
  previews; Linux desktop checks also run under dbus.
- Keep structural changes behaviour-preserving, verify existing test coverage is
  still registered, and inspect native previews for rendering/layout changes.

## Contributions

- Keep changes focused and preserve unrelated work. Report validation in the
  user-facing summary, not the pull request body.
- Public examples and committed artifacts use repo-relative paths, synthetic
  identifiers and example hosts. Keep credentials, private session content and
  machine-specific diagnostics out of commits; commit references that docs use.

The size, capability ownership and state-transition guidelines are adapted from
[Rune's agent guidelines](https://github.com/anomalyco/rune/blob/main/AGENTS.md).
