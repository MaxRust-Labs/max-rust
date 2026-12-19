# PR, Release & Exception Rules (`release.md`)

**Applies to:** `Cargo.toml`, `Cargo.lock`, `crates/*/Cargo.toml`, `crates/max-client/src/lib.rs`, `CHANGELOG.md`, `ROADMAP.md`, `ROADMAP.ru.md`, `.github/**`, `scripts/**`.

## PR Evidence Contract

Every PR description must contain:
1. **Task ID** (e.g., `C01`, `M03`, `F01`) and **base SHA**.
2. **Dependent PRs** (if any) and **risk level** (`normal` or `critical`, matching `risk-gate`).
3. **Scope & guides read**: touched crates/files and applicable `agent_docs/*.md`.
4. **Reproduction / verification evidence**:
   - Bugfix: failing test output on base + passing output on head.
   - Feature/refactor: exact verification commands executed (`scripts/verify.py --quick` / `--full` / `--no-sqlite`), plus negative cases tested.
   - Public API or dependency diff (`api-diff` artifact / `Cargo.toml` note).
   - Applicable `B-ID` metrics (or explicit `N/A — no calibrated baseline yet`).
5. **Limitations & rollback**: anything unverified (e.g., live account check unavailable) and how to revert safely.
6. **Sanitization check**: confirm zero real sessions, tokens, phone numbers, chat dumps, or unredacted logs appear in code, tests, CI, or PR text.

## Hard Constraints

- **Do NOT** bump pinned `MaxGram` or `MaxCLI` versions inside `max-rust` SDK tasks.
- **Do NOT** modify `Cargo.toml` / `Cargo.lock` unnecessarily; flag every added/updated dependency explicitly.
- **Do NOT** push directly to `main`, force-push `main`, edit CI checks to pass your own PR, or spoof PR labels (`risk-gate` ignores labels completely).
- **New commit invalidates prior approval:** any `synchronize` push after review dismisses approval and requires fresh CI + review for the new `head.sha`.
- **Single-identity block:** while only one human/owner account exists without isolated author/reviewer/merge identities, autonomous merging remains **OFF**.

## Release (`REL-*`) Rules

- Publishing tags and GitHub releases is **never** part of automated PR merging; it requires explicit owner action.
- **Never move, delete, or reuse** an already-published tag (`v0.1.1` … `v0.3.1` are immutable).
- Required release gate on the exact candidate `SHA`:
  - All `ci.yml` jobs green (`check`, `governance`, `SDK on windows-latest`, `SDK on macos-latest`, `android`, `Standalone SDK consumer`).
  - Applicable `B01`–`B16` reports attached and compared against `main` and previous tag.
  - External Rust consumer compatibility verified in an isolated copy.
  - SQLite migrations (if any) verified on a copy of the previous schema.
  - `ROADMAP.md`, `ROADMAP.ru.md`, and `CHANGELOG.md` updated.
  - Unverified manual scenarios explicitly listed as **unverified** — never claim unverified items passed.

## Exceptions & Incident Recovery

- **False block:** preserve run links and logs, escalate to owner; fix the rule in a **separate PR** with a unit test covering the case.
- **Post-merge regression:** pause dependent tasks and open a revert PR. If a SQLite migration was included, verify backup/copy compatibility first.
- **Local-only files:** keep `AGENTS.md`, `docs/plans/`, and any `*.session.json` / `*.db*` strictly untracked.
