# Workspace submission property

Run the pilot from the repository root:

```sh
nova run -- nix develop -c env PROPTEST_CASES=5000 PROPTEST_RNG_SEED=42 cargo test --manifest-path scripts/proptest/Cargo.toml -- --nocapture
```

Without Nova, start at `nix develop`. Omit `PROPTEST_RNG_SEED` to explore other
sequences. The test reports executed actions and prints the failing action trace
after shrinking. Proptest saves failing seeds next to the test in
`tests/submission.regressions` when run in a persistent checkout. On a remote
builder, copy the reported `cc` line into that file. Use `PROPTEST_CASES=0`
to replay just the saved regressions.

Each trial starts with an existing Codex session and picks up to 24 legal actions
from the current workspace and pending provider request. It stops at the first
successful admission or when no actions remain. The test checks prompt order and
conservation, cancellation, overlapping requests, and retry progress. It drives
the real reducer with simulated provider replies and explicitly fires deadlines.

The isolated workspace uses the same unoptimized profile as the Tear pilot.
Compare warmed test executables, excluding compilation and CLI installation.
The two engines interpret seeds differently: compare action counts as well as
case counts. Proptest shrinks the random choices, not the actions themselves,
so a smaller input can change the rest of the sequence.
