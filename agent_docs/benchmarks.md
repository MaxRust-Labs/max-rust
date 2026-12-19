# Benchmarks & Regression Gate Rules (`benchmarks.md`)

**Applies to:** `benches/**`, `benchmarks/**` (reserved for `BM-01`–`BM-05`), and any performance report attached to a PR.

> **Current status on `v0.3.1`:** No calibrated release benchmark baseline exists yet (`BM-01`–`BM-05` are planned). Until `BM-03` completes calibration and the owner approves per-metric thresholds, **timing and memory deltas are informational only**. Correctness failures (wrong output, lost or duplicated messages, violated queue bounds, skipped required runs) **block immediately from day one**.

## Measurement Contract (`B01`–`B16`)

### 1. Correctness Before Speed
Before comparing latency, throughput, or allocations between `base` and `head`, verify that both produce identical reference outputs (message IDs, ordering, edit history, unread counts, previews, hashes, zero drops/duplicates). A faster run with a wrong result is an immediate failure.

### 2. Controlled Comparison Conditions
- **Profile:** `--release` only. Never mix debug and release numbers or treat debug `sdk_04_stress` timings as baselines.
- **Same host, alternating runs:** Run `base` and `head` on the same machine, alternating order, with identical `rustc`/`cargo` toolchain, `target`, `features`, thread count, SQLite settings, FFmpeg version, and input dataset (`seed` + checksum).
- **Separate setup from measurement:** Compilation and synthetic dataset generation happen outside the timed window.
- **Separate allocations from wall time:** Allocation counters perturb timing; measure them in a dedicated pass.
- **Synthetic inputs only:** Never benchmark against real user sessions or private databases.

### 3. Required Report Metadata
Every benchmark comparison posted to a PR or release note must record:
- `base_sha` and `head_sha` (or tags), scenario IDs (`B01`–`B16`) and version
- Cargo `profile` (`release`), `features`, `target`, OS, CPU model / runner class
- `rustc`, `cargo`, and `ffmpeg` versions
- Dataset `seed`, input size/work count, and checksum/verification result
- Median, spread/IQR, `p95` latency (plus `p99` when sample size permits), throughput, and delta vs `main` and previous tag
- Dependency changes (`Cargo.toml` / `Cargo.lock` diff)

### 4. Confirmation & Calibration Policy (`BM-03` / `BM-04`)
- Calibration (`BM-03`): 20 paired self-comparison runs (`SHA == SHA`) per metric to measure noise median and p95 before proposing thresholds with a minimum absolute delta for tiny values.
- Regression confirmation (`BM-04`): after calibration, an initial breach triggers two independent re-runs; regression is confirmed only if **2 of 3** paired comparisons breach in the same direction. Incomplete runs stay pending — never green.

### 5. Protected Benchmark Assets (Critical PR)
Modifying benchmark harnesses, synthetic datasets/seeds, reference outputs, workloads, or regression thresholds is a **critical change** requiring owner approval (`.github/CODEOWNERS` + `.github/workflows/risk-gate.yml`). Reducing workload size to hide a regression is explicitly forbidden.
