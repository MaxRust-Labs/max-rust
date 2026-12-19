# Skill: benchmark-compare

Use this workflow when running or reporting `B01`–`B16` comparisons between `base` and `head`.

## Inputs
- Exact `base_sha` and `head_sha` (or immutable tags).
- Scenario IDs (`B01`–`B16`) and rules in [agent_docs/benchmarks.md](../../../agent_docs/benchmarks.md).

## Steps
1. **Verify correctness first:** compare reference outputs (message IDs, order, edit history, unread counts, previews, hashes, zero drops/dupes) on both `base` and `head`. Abort speed comparison if outputs differ.
2. **Lock down environment:** record OS, CPU model, `rustc --version`, `cargo --version`, `ffmpeg -version` (if used), `--release` profile, Cargo `features`, thread count, SQLite settings, and dataset `seed` + checksum.
3. **Run fairly on the same machine:**
   - Separate compilation and synthetic dataset generation from the timed region.
   - Alternate `base` and `head` runs to reduce thermal/scheduler drift.
   - Measure allocations separately from wall-clock timing.
4. **Never touch protected baselines:** do NOT alter existing datasets, seeds, workload counts, or regression thresholds to make `head` look faster.
5. **Handle calibration status explicitly:**
   - Until `BM-03` completes calibration (20 paired `SHA == SHA` runs) and thresholds are approved, mark timing/memory deltas **informational only**.
   - After calibration, confirm suspected regressions using 2-of-3 paired runs in the same direction (`BM-04`).

## Required Artifacts
- Exact commands, `base_sha`, `head_sha`, `profile`, `features`, `seed`, and tool versions.
- Confirmation that reference outputs match.
- Summary table (median, spread, `p95`, `p99` if enough samples, throughput, delta vs `main` / previous tag) + any `Cargo.toml`/`Cargo.lock` changes.

## Stop Conditions
- Output mismatch / correctness failure (immediate blocker).
- Required dedicated host or long-run window (`1h/6h/24h/72h`) is unavailable — mark the criterion **unverified**, do not fake it with short runs.
- Task attempts to shrink workload size or alter thresholds without owner approval.
