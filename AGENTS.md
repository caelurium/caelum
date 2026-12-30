Run `make check`.

For UI work with a matching Nova builder, run `nova --compact nix develop -c make check-preview`
to run `make check` and build the desktop in one workspace. After it succeeds, run
`make previews PREVIEW_ARGS="--binary target/debug/caelum-desktop"` locally.

When creating or updating pull requests, follow `.github/PULL_REQUEST_TEMPLATE.md`.

## Tool calls

- Batch independent Rust test filters for one crate in one invocation, e.g.
  `cargo test --locked -p caelum-desktop -- tests::composer:: tests::tabs::`.
- When the harness sends completion events, run long checks and requested CI
  watches in the background. Use the event instead of sleeping or polling,
  and confirm the result before reporting success.

## UI taste and restraint

- Subtract before adding: never add a second trigger, pill, or header for state
  already shown elsewhere; dock contextual controls into the surface they belong to.
- Never add filler copy, subtitles, or explanatory blurbs: let clear labels,
  status, and layout speak for themselves.
- Avoid nested cards and heavy chrome: prefer `k.c.layer_01` surfaces separated by
  `ui::divider(k)` over boxes inside boxes or extra borders.
- Keep iconography restrained: prefer subtle 6px status dots and 14px line glyphs
  over loud or literal icons (avoid robot icons and emoji).
- Reuse `ui::*` primitives and `Kit` tokens strictly: match existing row heights,
  spacing, and control widths (e.g. `232px` in Settings); verify narrow layouts
  (~800px) do not clip or overflow.
- Default to quiet density: collapse 3+ repeated items into one expandable summary
  instead of stacking identical cards.
- Keep light and dark themes balanced: verify border contrast, muted text, and
  accent fills in both themes with `make previews` before reporting UI work done.
