# Context ablation v2

This directory publishes the frozen, reproducible parts of the agent-context
ablation. Raw transcripts, stderr, private arm mapping and the held-out
reference patch stay outside the repository.

- Baseline: `ce9b3f45a59de51bab4cc6c4b17c2c2aadf0a7be`.
- Arms: A full baseline Markdown; B domain-only root AGENTS plus four domain
  docs; C minimal root AGENTS only.
- Each trial checkout is an independent single-commit repository with no parent
  history, no remotes and identical code/non-text files.
- The common task prompt is `task.md`.
- Hidden probes are `audit_probe.rs`; they are injected only after a trial.
- `harness.py` is a sanitized copy of the runner; it expects an external artifact
  store and a baseline-built cargo target and is not itself an executed record.
- `judge/JUDGE.md` is the blinded judge packet template with automated results.
- `judge/probes/` contains sanitized per-opaque-ID probe logs; no transcripts or mapping.
- `checksums.json` freezes the prereg, manifest, prompt, AGENTS, probe, Markdown list and historical harness hashes.

Registered prereg: `scripts/audit/prereg.json`.

## Replay setup (no model trials)

Reconstruct the fixture store in a new external directory:

```sh
python3 scripts/audit/ablation/setup.py /path/to/new-store
# optional: --warm-target /path/to/existing/cargo-target
```

Setup refuses an existing store, verifies `prereg.json`, `manifest.json`,
`checksums.json`, the baseline tree and all three arm commit/tree hashes before
creating anything. It writes `f/`, `s/`, `p/` with a fresh randomized private
mapping, `wt/` (empty or cloned warm target), `c/`, and empty result folders.
It never invokes the harness, Cargo tests, OpenCode, or a model.

`harness.py` is the historical frozen runner from the scored run and is copied
unchanged into the replay store. `setup.py` is fixture-only and is intentionally
separate; running `harness.py` would start model trials and is outside setup
scope. Replay setup does not emit mapping IDs or other private experiment data.
