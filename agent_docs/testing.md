# Testing, Reproduction & Evidence Rules (`testing.md`)

**Applies to:** `crates/**/tests/**`, `#[cfg(test)]` modules in `crates/**/src/**/*.rs`, `scripts/verify.py`, `scripts/tests/**`.

## Exact Verification Matrix

```bash
# Fast local loop (runs docs, boundaries, governance unit tests, fmt, workspace tests)
python scripts/verify.py --quick

# Full CI-equivalent loop (adds doc, examples, no-sqlite check, clippy on default & optional features, optional tests if ffmpeg is on PATH)
python scripts/verify.py --full

# Explicit v0.3.1 non-SQLite guarantee
python scripts/verify.py --no-sqlite
```

Targeted test commands:
```bash
# Offline end-to-end mock server test (no MAX account needed)
cargo test --locked -p max-client --test mock_client session_init_login_and_out_of_order_concurrent_rpcs

# Optional feature suite (SQLite + media + FFmpeg + proxy + e2ee)
cargo test --locked -p max-client --features sqlite,media,media-encode,proxy,e2ee

# Debug stress test (verifies correctness, NOT release performance)
cargo test --locked -p max-client --test sdk_04_stress

# Governance Python scripts unit tests
python -m unittest discover -s scripts/tests -v
```

## Hard Rules

### 1. Repro First for Every Bugfix
Follow `.agents/skills/reproduce-bug/SKILL.md`:
1. Write a minimal deterministic regression test reproducing the bug against the **unmodified** base commit.
2. Capture the failing output (exact command + failure message).
3. If the base commit already behaves correctly, do NOT modify production code — keep the test and document the result.
4. Apply the minimal fix and capture the passing output.

### 2. Tests Are Protected Assets
- **Critical PR (requires owner approval):** deleting an existing test, removing `#[test]` / `#[tokio::test]`, adding `#[ignore]`, reducing loop/data coverage inside an existing stress test, or weakening assertions.
- **Normal PR (independent review):** adding a new regression test or unit test.
- **Enforced by:** `scripts/check_boundaries.py` (net test-attribute removal and `#[ignore]` detection), `.github/workflows/risk-gate.yml`, and `.github/CODEOWNERS`.

### 3. Synthetic Data Only — Zero Live Credentials
- Never use real accounts, phone numbers, tokens, `max.session.json`, `*.db`, or real message contents in tests, fixtures, CI logs, or PR descriptions.
- Use in-memory mock transports (`crates/max-client/tests/mock_client.rs`), deterministic `Clock` implementations (`max_core::Clock`), and temp-dir SQLite files (`SqliteStore::open(temp_path)`).
- **Enforced by:** `scripts/check_boundaries.py` (`git ls-files`) + reviewer.

### 4. Debug Stress Tests Are Not Benchmarks
`crates/max-client/tests/sdk_04_stress.rs` runs in debug mode by default; its elapsed time must NEVER be cited as a release performance budget. See [benchmarks.md](benchmarks.md).

### 5. What Automated Checks Cannot Guarantee
Static analysis (`clippy`, `check_boundaries.py`, `risk_classify.py`) **cannot** prove:
- that assertions actually test the bug's root cause instead of a trivial side effect;
- that SQLite tests reopen a real on-disk DB rather than hiding WAL/reopen bugs in `:memory:`;
- that negative cases (unknown fields, duplicate deliveries, lost ACK, partial page boundary, cancelled upload, account switch) are covered;
- that an indirect helper call does not hold a `std::sync` lock across `.await`.

Reviewers must verify these manually using `.agents/skills/independent-review/SKILL.md`.

### 6. Exception Policy
Temporary test skips or lint suppressions require explicit owner approval naming: (a) task ID, (b) exact reason, (c) affected test/file, and (d) removal condition/follow-up task.
