# Storage & SQLite Rules (`storage.md`)

**Applies to:** `crates/max-client/src/store/**` (specifically `mod.rs` and `sqlite.rs`).

## Architecture & Real Schema Surface

`SqliteStore` (`crates/max-client/src/store/sqlite.rs`, behind `feature = "sqlite"`, using `sqlx = 0.8` with `runtime-tokio` + `sqlite`) provides durable persistence for:
- Session record (`load_session_async`, `save_session_async`, plus sync `SessionStore` impl).
- Chats, contacts, folders, sync markers (`upsert_chat[s]`, `upsert_contact[s]`, `save_folders`, `set_sync_marker` / `get_sync_marker`).
- Messages with keyset pagination (`MessageCursor`, `idx_messages_chat_keyset` on `(chat_id, time, seq, message_id, cid)`), `idx_messages_chat_cid`, and contiguous sync coverage (`message_ranges`).
- Anti-delete tombstones (`deleted_messages`, `mark_messages_deleted_remotely`, `is_message_deleted_tombstone`).
- Edit history (`message_edit_history`, `idx_edit_history_msg`, `get_edit_history`).
- Full-text search (`messages_fts` virtual table using `fts5`, sanitized by `sanitize_fts_query`, `save_decrypted_text`).
- Durable outgoing queue (`outbox_queue`, `idx_outbox_chat_cid`, `OutboxItem`, `OutboxStatus`, `enqueue_outbox_with_meta`, `due_outbox`, `mark_outbox_sent_by_cid`, `mark_outbox_retry_with_status`, `requeue_outbox_item`).
- Integrity baselines (`integrity_baselines`).
- E2EE keys (`e2ee_identity`, `e2ee_keys`).
- Cache hydration/persistence (`hydrate_cache`, `persist_cache`).

All schema migrations live inside `SqliteStore::migrate()` (tracks `schema_migrations`, inspects existing columns with `PRAGMA table_info(...)`). Note that `ActorRuntime` serializes background DB writes through a bounded `spawn_db_writer` channel (`DbWriteOp`).

## Hard Rules

### 1. Schema Changes & Migrations Are Critical PRs
Any change to `CREATE TABLE`, `ALTER TABLE`, indexes, FTS5 definitions, `OutboxStatus` string encodings, or `migrate()` logic is **critical** and requires personal owner approval (`CODEOWNERS` + `risk-gate.yml`).
- **Required migration test:** Test upgrading a **copy** of the previous schema (never assume an empty DB):
  - Repeated `migrate()` must be idempotent (`outbox_survives_reopen_and_repeated_migration`).
  - Existing message IDs, ordering, edit history, tombstones, reactions, sync markers, and pending `outbox_queue` rows must survive intact.
  - Document a rollback/recovery strategy in the PR description.

### 2. Atomic Multi-Step Writes
Operations updating more than one table (e.g., inserting a message + updating `message_edit_history` + updating `messages_fts` + updating `chat` preview or `outbox_queue` status) must run inside a SQLite transaction so a crash or error mid-way cannot leave inconsistent state.
- **DO NOT** swallow `sqlx::Error` with `let _ =`. Convert via `map_sqlx_err` -> `StoreError` and propagate through `report_storage_error` / caller `Result`.

### 3. Account Scoping (No Cross-Account Leaks)
When switching accounts or opening/hydrating stores:
- Session records, chats, contacts, messages, sync markers, `outbox_queue`, and E2EE keys must remain strictly scoped to their account/store.
- Never flush an outbox item belonging to account A using account B's session (`B04` requirement).
- Reviewer must explicitly verify account-switch behavior on any `store/` or `outbox` change.

### 4. Test Real Disk Reopen — Not Just `:memory:`
- `:memory:` SQLite hides WAL, file-lock, path, and reopen bugs.
- Every persistence bugfix (`C02`, `C05`, `M03`, `M05`) must test closing and reopening a temp-file DB (`SqliteStore::open(temp_path)`) to prove state survives restart (tombstones, edit history, `detailed_reactions`, `outbox_queue`, folder order, `message_ranges`).
- **Deletion safety (`C05`):** Never delete local messages from a partial/ambiguous server history page (e.g. 50-item page boundary with identical timestamps). Deletion requires explicit proof of completeness or an explicit `NOTIF_MSG_DELETE` / tombstone.

### 5. Non-SQLite Build Guarantee (`v0.3.1`)
`sqlite` is an **optional** feature (`default = ["json-store"]`). Every change touching `config.rs`, `runtime.rs`, `api/*`, `lib.rs`, or `store/mod.rs` must guard SQLite fields/imports with `#[cfg(feature = "sqlite")]` and pass `--no-default-features` and default builds.

### 6. Zero Live Data in Repo, Tests, or CI
- Never read, copy, attach, or commit `max.session.json`, `*.session.json`, `*.db`, `*.db-wal`, `*.db-shm`, `*.sqlite*`, or real chat dumps.
- **Enforced by:** `scripts/check_boundaries.py` (`git ls-files`) + `.gitignore`.

## Minimal Verification for This Layer
```bash
cargo test --locked -p max-client --features sqlite
python scripts/verify.py --no-sqlite
python scripts/verify.py --quick
```
