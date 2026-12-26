# Workspace submission pilot

Run from the repository root. The script downloads and verifies the Tear 0.4.0
CLI and builds an isolated Rust host. No provider credentials are needed.

```sh
nova run -- nix develop -c bash scripts/tear/run.sh --runs 5000 --seed 42
nova run -- nix develop -c bash scripts/tear/run.sh --replay <token>
```

Without Nova, start each command at `nix develop`. Omit `--seed` to explore
different sequences. Replay against the same checkout and action choices.

Each trial drives one existing Codex session through up to 24 steps, ending at
the first successful admission. Tear chooses when to queue more prompts, cancel,
disconnect, fire a retry timer, resume manually, or complete a send or reconnect.
Only the provider is simulated. The host checks prompt order and conservation,
single-flight requests, cancellation and retry progress. It does not exercise
running turns, real threads, or wall-clock backoff.
