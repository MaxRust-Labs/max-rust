# Skill: reproduce-bug

Use this workflow **before editing production code** for any bug fix (`C01`–`C07`, `M*`, `F*`, `V*`, or any regression).

## Inputs
- Task ID and bug statement (expected vs. actual behavior).
- Base `SHA` or release tag (e.g., `v0.3.1` / `1302e1c`).
- Affected file paths and matching guides from [agent_docs/index.md](../../../agent_docs/index.md).

## Steps
1. **Verify baseline state:** run `git log -n 5 --oneline` and `git tag --sort=-v:refname` to confirm the exact base revision and check for existing tests covering this path.
2. **Design a minimal synthetic repro:**
   - Cache / unread / preview bugs: unit test in `crates/max-client/src/cache.rs` (testing both standard delete and `preserve_deleted_messages = true` where relevant).
   - SQLite / restart / tombstone / outbox bugs: temp-file DB test using `SqliteStore::open(temp_path)` — close and reopen the DB to verify persistence (do NOT rely only on `:memory:`).
   - Protocol / network / out-of-order RPC bugs: mock-server test following `crates/max-client/tests/mock_client.rs` or unit test in `crates/max-proto`.
   - Timing-dependent `max-core` logic: inject a deterministic `Clock` implementation.
3. **Run on unmodified base:** execute the new test *before* applying any production fix. Save the exact command and failing assertion output.
4. **Already fixed?** If the test passes on base, do NOT modify production code — keep the regression test, document the evidence, and stop.
5. **Apply minimal fix:** fix the root cause without changing public API signatures, Cargo features, `ResourceProfile` bounds, or SQLite schema (unless owner-approved). Do not add production `.unwrap()`, `.expect()`, `panic!()`, `#[allow(...)]`, or `let _ =`.
6. **Verify:**
   - Re-run the regression test (must pass).
   - Test at least one negative/boundary case (duplicate delivery, missing source, empty input, partial page boundary, cancelled op, account switch).
   - Run `python scripts/verify.py --quick` (and `--full` / `--no-sqlite` when touching `store/`, `media.rs`, `config.rs`, or `feature`-gated code).

## Required Artifacts
- Exact base `SHA`, failing command + output on base.
- Passing command + output on head.
- Minimal diff + `scripts/verify.py` summary.

## Stop Conditions
- Reproduction requires a real account, phone number, token, `max.session.json`, or live network traffic.
- Fix requires changing public API, SQLite schema/migrations, `ResourceProfile` limits, or wire-protocol fields without verified evidence.
- Fixing requires deleting, weakening, or adding `#[ignore]` to an existing test.
