# MaxRust Benchmarks (`B01`–`B30` + Criterion)

Synthetic benchmark suite for MaxRust.

- **Paired Criterion suite (`sdk_bench` + `verify_and_meta`):** invoked by `scripts/bench/run_paired.py` to compare two revisions (`base` vs `head`) with alternating `--release` pairs and separate allocation counting.
- **Ordered standalone suite (`bench_suite`, `B01`–`B30`):** sorted from simplest (pure CPU / framing) to most complex (FTS5, concurrency, accelerated soak). Every benchmark uses deterministic synthetic data, verifies invariants before reporting, and prints one JSON line.

## Run `bench_suite` (`B01`–`B30`)

> **BM-09 series separation:** Legacy standalone binaries `b17`–`b20` (removed in `0.13.0`) measured different scenarios than `bench_suite` IDs `B17`–`B20` (SQLite open, v1→v5/v6 migration, outbox cycle, equal-timestamp pagination). Never merge legacy `b17`–`b20` runs with `bench_suite` `B17`–`B20` in one time series.

```powershell
# List all 30 benchmarks in order
cargo run --release --manifest-path benchmarks/harness/Cargo.toml --bin bench_suite -- --list

# Run all 30 benchmarks
cargo run --release --manifest-path benchmarks/harness/Cargo.toml --bin bench_suite

# Run a single benchmark
cargo run --release --manifest-path benchmarks/harness/Cargo.toml --bin bench_suite -- --only b14
```

## Ordered Catalog (`B01`–`B30`, simplest → hardest)

### Tier 1 · Pure CPU / wire / serialization
| ID | Description |
|---|---|
| `B01` | Packet framing round-trip (short / medium / LZ4) |
| `B02` | Corrupted & truncated frame rejection |
| `B03` | `MsgSendRequest` MessagePack round-trip (Unicode / emoji / `cid`) |
| `B04` | `NotifMessage` lenient decode (unknown fields) |
| `B05` | UTF-16 `MessageElement` offsets round-trip |
| `B06` | `CallHistoryEntry` & `StoriesListResponse` MsgPack round-trip |
| `B07` | `TamError` & `ClientError` send-failure classification |
| `B08` | `IntegrityBaseline` lookup & 96-byte session seed check |

### Tier 2 · In-memory state (`ClientCache`)
| ID | Description |
|---|---|
| `B09` | `ClientCache` ingest with 25% duplicates |
| `B10` | Unread counter idempotency on duplicate `NotifMessage` (`C01`) |
| `B11` | Anti-resurrection after delete of latest message (`C02`) |
| `B12` | Out-of-order `NotifMark` monotonicity & typing 6 s TTL (`L01`/`L02`) |
| `B13` | `Presence` timestamp monotonicity & clear (`S03`) |
| `B14` | Call lifecycle state machine — single terminal status (`0.11.2`) |
| `B15` | `ResourceProfile` (`128` / `512` / `2048`) bounds vs pending outbox (`0.12.2`) |

### Tier 3 · Local storage (JSON & SQLite)
| ID | Description |
|---|---|
| `B16` | `JsonFileStore` atomic save/load & corrupt JSON safety (`0.12.4`) |
| `B17` | SQLite cold open `p50`/`p95` (15 runs, 1 000 msgs) (`0.12.1`) |
| `B18` | SQLite schema v1 → v5 migration & reopen idempotency (`0.12.4`) |
| `B19` | Outbox enqueue → `due` → ack cycle (0 dupes / leftovers) |
| `B20` | Keyset cursor pagination on equal timestamps (`50` / `1000`) |
| `B21` | `message_edit_history` 10 000 revisions |
| `B22` | Call history dedup in `ClientCache` + SQLite v5 (`1 000` unique / `2 000` events) (`0.11.1`) |
| `B23` | Cross-account canary isolation + negative self-check (`BM-08`) |

### Tier 4 · Subsystems & search
| ID | Description |
|---|---|
| `B24` | FTS5 search on 2 000 multilingual msgs (`p50`/`p95`) |
| `B25` | Groups/channels members decode, pin deletion & chat upsert |
| `B26` | Voice input validation, waveform & thumbhash preview (no FFmpeg) |
| `B27` | Sticker/Lottie JSON decode & invalid payload rejection |

### Tier 5 · Concurrency, multi-chat & accelerated soak
| ID | Description |
|---|---|
| `B28` | `broadcast` fan-out lag detection (slow vs fast subscriber) |
| `B29` | Multi-chat deterministic ingest (`20 × 500`) & snapshot serialize |
| `B30` | Accelerated soak (50 rounds reconnect / dedup / calls / marks) |

> Live 72-hour soak testing and two-device WebRTC audio/video remain separate manual pre-release checks.

## Paired Criterion Commands (`run_paired.py`)

```powershell
python scripts/bench/run_paired.py --base v0.3.0 --head v0.3.1 --pairs 2 --output-dir bench-out/v030-vs-v031
python scripts/bench/calibrate.py --report bench-out/cal-v031/report.json --inject-slowdown-check --output benchmarks/thresholds.proposed.json
python scripts/bench/confirm_regression.py --report bench-out/v030-vs-v031/report.json --thresholds benchmarks/thresholds.json
python scripts/bench/history.py append --history benchmarks/history/runs.jsonl --report bench-out/v030-vs-v031/report.json
python scripts/bench/history.py render --history benchmarks/history/runs.jsonl --output-dir bench-out/charts
```
