# MaxRust Benchmarks (`BM-01`–`BM-05`)

Independent Criterion release-benchmark suite and regression-control pipeline for MaxRust.

## Design Guarantees
- **Isolated harness (`benchmarks/harness/`):** Separate Cargo root (`[workspace]`) so Criterion and `tempfile` never enter the SDK's root `Cargo.toml` / `Cargo.lock` or downstream builds.
- **Trusted measurement code (`BM-02`):** `scripts/bench/run_paired.py` copies `benchmarks/harness/` into isolated `git worktree` checkouts and rewrites crate paths for both `base` and `head`. Neither revision can alter benchmark logic or datasets.
- **Deterministic synthetic data (`BM-01`):** Fixed PRNG seed `0x4D41585F424D3031` (`SplitMix64`) with SHA-256 checksums. Real user sessions or DB files are never used.
- **Correctness before speed:** Separate `verify_and_meta` binary checks invariants and counts allocations via a custom `#[global_allocator]` **outside** Criterion's timing window.
- **Alternating release runs:** Executes pairs as `(base, head)`, `(head, base)`, ... on the same host in `--release` mode.
- **Safe pre-calibration policy:** Timing and memory deltas are **informational only** until `benchmarks/thresholds.json` has `"approved": true` after `BM-03` calibration. Correctness and checksum failures **block immediately**.

## Scenario Coverage Matrix

| ID | Area | Status | Notes |
| --- | --- | --- | --- |
| `B01` | Protocol wire encode/decode & corrupted frame | Implemented | `Packet::decode`, `NotifMessage` (short/long/Unicode/unknown fields), corrupted frame rejection |
| `B03` | SQLite open/migrate, pagination, FTS5 | Implemented | Cold open, page 50/1000, FTS5 search, DB/WAL byte sizes |
| `B04` | Outbox enqueue → due → ack cycle | Implemented | Verifies zero leftover/duplicate rows |
| `B05` | Cache ingest with 25% duplicates, sort, snapshot | Implemented | `message_limit = Some(512)`, dedup invariant |
| `B07` | Semantics (`MsgSendRequest` MessagePack round-trip) | Implemented | Preserves `cid` and Unicode text |
| `B17` | Search and contacts | Standalone | SQLite FTS5, paged contact decoding, presence ordering and blocked IDs. Run separately from Criterion |
| `B02`, `B06`, `B08`–`B16` | Runtime, recovery, edits, media, Opus, circles, stickers, build size, soak | Planned | Require dedicated mock/FFmpeg/soak harnesses |

## Known Limitations
- **`v0.3.0` without `sqlite` feature:** `cargo check -p max-client --no-default-features` fails on `v0.3.0` (fixed in `v0.3.1` / `1302e1c`). `run_paired.py` records this explicitly in `non_sqlite_build` without blocking comparison over common `sqlite` features.
- **Git tags:** Never move, delete, or overwrite existing tags (`v0.3.0`, `v0.3.1`, etc.).

## B17 · Search and contacts

Run `cargo run --release --manifest-path benchmarks/harness/Cargo.toml --bin b17` from the repository root. The command emits one JSON line per workload after its assertions pass. Expect two lines and a successful exit. The paired Criterion runner does not invoke this binary.

| Messages | Contacts (50 per batch) | Blocked IDs (100 per page) |
|---:|---:|---:|
| 10,000 | 1,000 | 100 |
| 100,000 | 10,000 | 1,000 |

The probe checks a seeded multilingual corpus against a reference scan, globally and within one chat. Each search measures 50 queries after one warm-up. It reports microseconds for p50/p95, deletion and contact decode/application, milliseconds for inserting the corpus, and input/result checksums. SQLite runs in memory. Contact timings include MessagePack decoding and cache updates. [Mock RPC tests](../crates/max-client/tests/mock_client/search_contacts.rs) cover cursor types, retries and profile persistence separately. This probe does not measure network latency, file size or RSS.

## Commands

```powershell
# BM-01 / BM-02: compare v0.3.0 vs v0.3.1 (alternating release pairs)
python scripts/bench/run_paired.py --base v0.3.0 --head v0.3.1 --pairs 2 --output-dir bench-out/v030-vs-v031

# BM-03: calibrate noise on 20 paired self-comparison runs (SHA == SHA)
python scripts/bench/run_paired.py --base v0.3.1 --head v0.3.1 --pairs 20 --output-dir bench-out/cal-v031
python scripts/bench/calibrate.py --report bench-out/cal-v031/report.json --inject-slowdown-check --output benchmarks/thresholds.proposed.json

# BM-04: evaluate 1..3 runs against thresholds (2-of-3 same direction after approval)
python scripts/bench/confirm_regression.py --report bench-out/v030-vs-v031/report.json --thresholds benchmarks/thresholds.json

# BM-05: append to partitioned JSONL history and render standalone SVG charts
python scripts/bench/history.py append --history benchmarks/history/runs.jsonl --report bench-out/v030-vs-v031/report.json
python scripts/bench/history.py render --history benchmarks/history/runs.jsonl --output-dir bench-out/charts
```
