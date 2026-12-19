# MaxRust · Agent Entry Point & Repository Map

This file is tracked. Keep `docs/plans/` local and untracked. When available, use `docs/plans/0.7.0-0.11.0/` (README, agent rules, benchmarks and release tasks). On clean checkouts start with [agent_docs/index.md](agent_docs/index.md) and [the roadmap](ROADMAP.md).

## Release version checklist (every REL-* task)

1. Read the outgoing version from the base workspace manifest. Set the target in `Cargo.toml` and refresh only the workspace package entries in `Cargo.lock`. Verify all five packages with `cargo metadata --locked --no-deps --format-version 1`.
2. Update the current SDK version in **both** `README.md` and `docs/README.md`, dependency examples, `ROADMAP.md`, `ROADMAP.ru.md`, both milestone pages under `docs/roadmap/`, and `CHANGELOG.md`. Pin an actual SDK revision until the tag exists. Verify that the pin has the target package version.
3. Check both `docs/assets/banner-dark.svg` and `docs/assets/banner-light.svg`, badges, snippets, examples and other current-version references. Run `git grep -n -F "<old-version>" -- "*.md" "*.svg" "*.toml" "*.rs"` with the actual old version. Inspect each hit. Keep historical milestones, dependency versions, external app pins and MAX protocol/build constants intact.
4. Parse both SVG files, run `python scripts/check_docs.py` and record the version audit in the release PR. Keep patch commits local until the single REL-* PR is ready. Do not publish tags as part of this workflow.

## Reading Order Before Any Edit

1. Read this file (`AGENTS.md`).
2. Look up the paths you plan to touch in [agent_docs/index.md](agent_docs/index.md) and read every matching layer guide in full.
3. Read the matching workflow skill in `.agents/skills/<name>/SKILL.md` (e.g., `reproduce-bug` before fixing a bug, `protocol-change` before editing `max-proto`).
4. Match the task to its ID in `docs/plans/0.7.0-0.11.0/03-release-tasks.md` when available and verify actual state against `git tag`, `git log -n 10`, and current tests — never assume a task is done or undone from docs alone.
5. Check `ROADMAP.ru.md` only for broader context; do not modify roadmap/changelog files unless executing a `REL-*` task.

## Workspace Architecture & Crate Ownership

`max-rust` is a 5-crate Rust 2021 workspace implementing the native MAX binary mobile protocol (`ver = 10`, `MAX_APP_VERSION = 26.45.0`, `MAX_BUILD_NUMBER = 6960`).

```text
max-proto ──────────┐
                    ├──> max-core ──────────────┐
max-integrity ──────┘ (default-features=false)  ├──> max-client
                                                │
max-proto ──────────> max-transport-native ─────┘
```

| Crate | Path | Responsibility & Key Types | Allowed Internal Deps | Feature Gates | Owner |
| :--- | :--- | :--- | :--- | :--- | :--- |
| `max-proto` | `crates/max-proto` | Wire framing (`Packet`, `PacketHeader`, `PacketCmd`, `PROTOCOL_VERSION = 10`, `HEADER_LEN = 10`, `MAX_PAYLOAD_LEN = 0x00FF_FFFF`, `LZ4_COMPRESS_THRESHOLD = 32`), LZ4/Zstd, 192 `Opcode` variants, MsgPack `payload/*`, `ProtoError`, `DevicePreset`, `OutgoingAttach`. Zero async/I/O. | none | none | `@stipic159` |
| `max-integrity` | `crates/max-integrity` | 96-byte `CallsSdkInitializer.initializeSessionSeed` attestation (`IntegrityBaseline`), optional APK Signing Block v2/v3 parser (`apk.rs`). | none | `default = ["apk"]`, `apk = ["dep:zip"]` | `@stipic159` |
| `max-core` | `crates/max-core` | Pure **sans-I/O** state machine: `MobileSession`, `SessionState`, `SessionAction`, `SessionEvent`, `Clock`/`SystemClock`, `SessionRecord`, `AuthCheckpoint`, `SessionStore`, `MemoryStore`, `CoreError`, `StoreError`. Must stay free of `tokio`, sockets, and filesystem. | `max-proto`, `max-integrity` (`default-features = false`) | none | `@stipic159` |
| `max-transport-native` | `crates/max-transport-native` | Async `TCP+TLS` (`TcpTlsTransport`, `TrustConfig`, embedded Ministry of Digital Development CA certs, `GenericPacketReader`/`Writer`), `ProxyConfig` (`SOCKS5`, `HTTP CONNECT`), `TransportError`. | `max-proto` | none | `@stipic159` |
| `max-client` | `crates/max-client` | High-level async SDK: `MaxClient` (cheap `Clone` handle), `ActorRuntime` (`runtime.rs`), `ClientCache` (`cache.rs`), `ClientConfig` / `ResourceProfile` (`config.rs`), `ClientError` (`error.rs`, `#[non_exhaustive]`), `Update` (`update.rs`), `store::{mod,sqlite}.rs`, `api/*` (12 domain modules), `e2ee.rs`. | `max-proto`, `max-integrity`, `max-core`, `max-transport-native` | `default = ["json-store"]`, `full`, `json-store`, `media`, `media-encode`, `proxy`, `sqlite`, `webrtc`, `e2ee` | `@stipic159` |

**Hard layer rule:** Lower crates (`max-proto`, `max-integrity`, `max-core`, `max-transport-native`) must NEVER depend on `max-client`. `max-core` must NEVER pull in `tokio`, `reqwest`, `sqlx`, or `zip` (always `max-integrity` with `default-features = false`).

## Verification Commands

Use the unified Python runner (mirrors CI steps cross-platform on Windows, Linux, and macOS):

```bash
python scripts/verify.py --quick       # docs + boundaries + governance tests + fmt + workspace tests
python scripts/verify.py --full        # everything in --quick + doc + examples + no-sqlite + clippy (default & optional features) + optional feature tests
python scripts/verify.py --no-sqlite   # explicit v0.3.1 guarantee: no-default-features & default build/test without sqlite
```

Targeted commands when iterating inside a single crate:

```bash
cargo fmt --all -- --check
cargo test --locked -p max-proto
cargo test --locked -p max-client --test mock_client session_init_login_and_out_of_order_concurrent_rpcs
cargo test --locked -p max-client --features sqlite,media,media-encode,proxy,e2ee
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo clippy --locked -p max-client --features sqlite,media,media-encode,proxy,e2ee --all-targets -- -D warnings
cargo doc --locked --workspace --no-deps
cargo check --locked --workspace --examples
cargo check --locked -p max-client --no-default-features
```

Optional local pre-push hook (CI still re-runs every check independently):
```bash
git config core.hooksPath .githooks
```

## Stop Conditions (Do Not Proceed Without Owner Approval)

Stop immediately and report to the owner if the task requires any of the following:
- Modifying **public API** (`pub` items, method signatures, `ClientError` variants, re-exports in `crates/max-client/src/lib.rs`), Cargo feature names/semantics, or crate boundaries.
- Changing **SQLite schema / migrations** (`crates/max-client/src/store/sqlite.rs`), `ResourceProfile` capacities (`crates/max-client/src/config.rs`), or `MAX_APP_VERSION` / `MAX_BUILD_NUMBER` / `IntegrityBaseline`.
- Changing **CI/governance infrastructure** (`.github/**`, `scripts/**`, `agent_docs/**`, `.agents/skills/**`, `CLAUDE.md`, benchmark datasets/baselines/thresholds).
- **Removing, weakening, or adding `#[ignore]`** to any existing test (adding a new regression test is normal risk).
- **Inventing wire-protocol details** (opcode, field name, offset unit, attach schema) without an anonymized verified capture/example.
- **Touching live data**: reading, copying, logging, or committing `max.session.json`, `*.session.json`, `*.db`, `*.db-wal`, `*.db-shm`, `*.sqlite*`, `.env`, tokens, or real chat contents.
- **Repository admin actions**: changing GitHub settings, merging PRs, pushing directly to `main`, publishing release tags, or updating pinned `MaxGram` / `MaxCLI` versions inside SDK tasks.

## Enforcement Matrix (Automated vs Reviewer)

| Rule / Prohibition | Enforcement |
| :--- | :--- |
| Reverse deps from lower layers to `max-client` or new undeclared internal edges | Automated: `scripts/check_boundaries.py` + CI `governance` |
| New production `.unwrap()`, `.expect()`, `panic!()`, `#[allow(...)]`, `std::sync::{Mutex,RwLock}`, `let _ =` above baseline | Automated: `scripts/check_boundaries.py` vs `.github/policy/baseline.json` |
| Removed Cargo features | Automated: `scripts/check_boundaries.py` |
| Added `#[ignore]` or net removal of `#[test]` / `#[tokio::test]` | Automated: `scripts/check_boundaries.py` + `scripts/risk_classify.py` |
| Tracked `*.session.json`, `*.db*`, `*.sqlite*`, `.env` | Automated: `scripts/check_boundaries.py` (`git ls-files`) |
| Broken links in committed docs & crate ownership mapping | Automated: `scripts/check_docs.py` |
| Formatting, clippy (`-D warnings`), doc, examples, non-SQLite build, optional features, Android `aarch64`, Win/Mac, standalone consumer | Automated: `.github/workflows/ci.yml` |
| Public API diff visibility | Automated (advisory report): CI `api-diff` job (`cargo-public-api`) |
| Critical file edits, renames, deletions, and label-spoofing attempts | Automated: `.github/workflows/risk-gate.yml` (evaluates base-branch rules; ignores PR labels) |
| Invented protocol fields/opcodes & semantic offset errors | Reviewer (`agent_docs/protocol.md` + `independent-review` skill) |
| Indirect sync lock held across `.await`, deadlocks, race conditions | Reviewer (`agent_docs/runtime.md`) |
| Account-scoping leaks, partial SQLite writes, missing rollback/edge tests | Reviewer (`agent_docs/storage.md`, `agent_docs/testing.md`) |
| Temp file / FFmpeg child process leaks on cancellation | Reviewer (`agent_docs/media.md`) |

## Known Open Context on `v0.3.1` (`1302e1c`)

- Non-SQLite compilation was fixed in `v0.3.1` — keep `--no-default-features` green on every change.
- Known `ClientCache` / `SqliteStore` regression areas tracked by `C01`–`C02`:
  1. Re-delivering an incoming message without an explicit `unread` count must NOT double-increment unread counters.
  2. Deleting the latest message (e.g. `#42`) and replaying it later must NOT resurrect it into history or chat preview (verify both standard delete and `preserve_deleted_messages = true`).
- `baseline.json` records existing tech debt on `1302e1c` (87 prod `.unwrap()`, 1 `#[allow(deprecated)]` in `max-transport-native/src/tls.rs:100`, 1 `std::sync::Mutex` in `max-core/src/traits.rs:2`, 1 `std::sync::RwLock` in `max-client/src/e2ee.rs:2`, 117 `let _ =`). Never increase these counts; lowering them is encouraged when touching the line.
