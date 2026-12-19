# Runtime, Cache & Concurrency Rules (`runtime.md`)

**Applies to:** `crates/max-core/src/session.rs`, `crates/max-core/src/traits.rs`, `crates/max-client/src/runtime.rs`, `crates/max-client/src/cache.rs`, `crates/max-client/src/config.rs`, `crates/max-client/src/update.rs`, `crates/max-client/src/error.rs`.

## Architecture & Exact Contracts

### 1. `max-core` (Pure Sans-I/O State Machine)
- `MobileSession` (`crates/max-core/src/session.rs`) takes `SessionRecord` (+ optional `IntegrityBaseline`) and emits `Vec<SessionAction>` and `SessionEvent`.
- Sequence allocation (`alloc_seq` → `u16`), `ensure_logged_in`, `on_connected` / `on_disconnected`, auto-ACK on `NOTIF_MESSAGE`, and request building all happen here without any I/O.
- Wall time **must** come from the `Clock` trait (`crates/max-core/src/traits.rs`), not direct `SystemTime::now()` calls inside state-machine logic, so tests remain deterministic.
- `max-core` must NEVER depend on `tokio`, sockets, or `max-client`.

### 2. `ActorRuntime` (`crates/max-client/src/runtime.rs`)
- Owns the single `MobileSession` + `TcpTlsTransport` connection loop (`run_actor` → `run_single_connection`).
- Callers communicate via `ActorCommand` over a bounded `mpsc` channel, awaiting a `oneshot` reply (`PendingRpc` / `PendingLifecycle`).
- `AbortOnDrop` wraps background task handles so dropping an initial `connect()` aborts its actor cleanly.
- Backpressure & bounds come strictly from `ResourceProfile` (`crates/max-client/src/config.rs`):
  - `Compact` = `128`
  - `Standard` (default) = `512`
  - `Desktop` = `2048`
  Each bounds: confirmed messages per chat (`trim_confirmed`), command channel, in-flight RPCs, broadcast channel (`Update`), and SQLite writer queue (`DbWriteOp` via `spawn_db_writer`).
- **Default timeouts & reconnect**: `connect_timeout = 15s`, `request_timeout = 20s`, `keepalive_interval = 25s`, `reconnect_backoff = [1s, 2s, 5s, 10s]`, `max_reconnect_attempts = None` (unlimited; `Some(0)` disables reconnect).
- **Error semantics** (`crates/max-client/src/error.rs`, `#[non_exhaustive]`):
  - `ClientError::Overloaded` — refused **before** dispatch (safe to back off and retry).
  - `ClientError::Timeout { opcode, duration }` — **ambiguous outcome!** The server may already have executed the request. Reconcile by `cid` before retrying sends.
  - `ClientError::Disconnected` — in-flight work may or may not have reached the server.
  - `ClientError::SessionExpired` — terminal until re-auth (`fail_all_pending_session_expired`).
  - `ClientError::MalformedResponse { opcode }` — never leak raw payload bytes in the error string.
  - Slow `client.subscribe()` consumers receive `broadcast::error::RecvError::Lagged` and must resynchronize — never replace the broadcast channel with an unbounded queue.

### 3. `ClientCache` (`crates/max-client/src/cache.rs`)
Key entry points and state-consistency invariants:
- `upsert_chat`, `upsert_message`, `merge_cached_message`, `reconcile_sent_message`, `remove_messages`, `trim_confirmed`.
- `apply_incoming_message(&NotifMessage)`, `apply_message_sent`, `apply_message_edited`, `apply_messages_deleted`, `apply_notif_delete`, `apply_notif_delete_preserving`, `apply_chat_marked_read`, `apply_read_mark`, `apply_login`, `apply_folders`.
- **Bounded history rule:** `trim_confirmed(list, limit)` evicts only old **confirmed** messages and MUST preserve pending local sends (`SendStatus`) and the newest confirmations.
- **Known `v0.3.1` defect invariants (`C01` / `C02`):**
  1. **Duplicate / unread invariant:** Distinguish *insert*, *duplicate*, and *edit*. Re-delivering an already-cached message ID without an explicit server `unread` count must NOT increment `chat.new_messages`. Outgoing/self messages must NOT increment unread. Repeated read marks must never produce negative unread counts.
  2. **Deletion / preview invariant:** After deleting message `#N` (including the latest message), replaying `#N` as an old notification or history item must NOT resurrect `#N` into history or chat preview. Test both standard deletion (`preserve_deleted_messages = false`) and anti-delete mode (`preserve_deleted_messages = true`).
  3. **Chat snapshot / tie-breaking invariant (`C03`):** Login, reconnect, and repeated chat snapshots must keep exactly one entry per `chat_id`, preserve confirmed counters, and sort deterministically when timestamps tie.

## Hard Concurrency Rules

### DO
- Keep `std::sync::{Mutex, RwLock}` critical sections strictly synchronous, tiny, and non-reentrant — clone/extract data and `drop(guard)` (or end the `{ ... }` scope) **before** any `.await` or recursive call into `SharedState`.
- Handle `DbWriteOp` failures explicitly via `map_storage_error` / `report_storage_error` — never drop write errors silently with `let _ =`.
- Make `shutdown` wait for command receiver closure cleanly; test dropping `connect()` and cancelling in-flight calls.
- When handling `Update` or `ActorCommand` rejection, use `reject_command` / `fail_all_pending_*` so callers never hang on dropped `oneshot`s.

### DON'T
- **Never** hold a `std::sync::MutexGuard`, `std::sync::RwLockReadGuard`, or `std::sync::RwLockWriteGuard` across `.await`. This causes executor deadlocks or fails `Send` bounds.
- **Never** introduce new `std::sync::Mutex` / `std::sync::RwLock` in production `src/` (baseline already tracks the 2 existing occurrences: `max-core/src/traits.rs:2` and `max-client/src/e2ee.rs:2`).
- **Never** introduce unbounded `tokio::sync::mpsc::unbounded_channel()` or raise `ResourceProfile::capacity()` defaults without owner approval.
- **Never** blindly retry a timed-out `send` without checking `cid` / outbox state.
- **Never** suppress `ClientError` or `StoreError` with `let _ =` when updating cache/SQLite state.

```rust
// DON'T: guard held across .await
let cache = self.client.shared.cache.read().unwrap();
let id = cache.my_id;
self.client.raw_rpc(...).await?; // DEADLOCK / !Send risk

// DO: scope the lock synchronously, then .await
let id = {
    let cache = self.client.shared.cache.read().map_err(|_| ClientError::Disconnected)?;
    cache.my_id
};
self.client.raw_rpc(...).await?;
```
*(Note: existing `.read().unwrap()` calls are frozen in `.github/policy/baseline.json`; do not add new `.unwrap()` calls in production `src/`.)*

## Verification & What Reviewers Must Check
- **Automated:** `scripts/check_boundaries.py` blocks new `std::sync::{Mutex,RwLock}`, `.unwrap()`, `.expect()`, `panic!()`, `let _ =`, and flags `ResourceProfile` changes.
- **Reviewer-only (static checks cannot catch this):** indirect lock held across `.await` via helper calls, `cid` reconciliation on timeout/ACK loss, `unread` counter arithmetic on duplicate/self/read-mark events, and deleted-message preview rollback.

```bash
cargo test --locked -p max-core
cargo test --locked -p max-client --test mock_client
python scripts/verify.py --quick
```
