# Changelog

## 0.3.1

- Guarded `rt.shared.sqlite` in `SessionAction::PersistSession` behind `#[cfg(feature = "sqlite")]` so `max-client` compiles cleanly without the `sqlite` feature (`default`, `minimal`, `json-store`, `media`, `media-encode`, `proxy`, `webrtc`, `e2ee`).

## 0.3.0

- Exported `MessageCursor` and `OutboxStatus` (under `sqlite`), `Update::OutboxConfirmed`, `Update::OutboxFailed`, `Update::StorageError`, and `ClientError::is_permanent_send_failure`.
- Implemented `SDK-01..05` and `SDK-08` reliability updates across `max-proto` and `max-client`: composite keyset cursor pagination `(time, seq, message_id)`, lag reconciliation, outbox `(chat_id, cid)` tracking and permanent error classification, observable SQLite write errors, transactional message upserts with edit history / anti-delete tombstones, and resilient attachment decoding preserving message text.
- Improved avatar/photo/profile decoding and contact resolution across `chats`, `contacts`, `folders`, `cache`, and `runtime`.
- Added expanded `mock_client` tests and the `sdk_04_stress` 10,000-event deterministic stress test.

## 0.2.1

- Added `MaxClientBuilder::user_agent`, `device_id`, and `mt_instance_id` (plus `ClientConfig` fields and fluent `UserAgent` builder helpers) so library consumers can supply custom device/app parameters instead of relying only on `DevicePreset`. Re-exported `UserAgent`, `MAX_APP_VERSION`, and `MAX_BUILD_NUMBER` from `max_client`.
- Preserved explicit `user_agent` overrides against automatic legacy version migration on session load.
- Persisted message reaction updates (`ReactionsChanged`, `YouReacted`, `react`, `cancel_reaction`, `get_reactions`) to `SqliteStore` and added `SqliteStore::list_messages_after` for bidirectional local paging.
- Emitted `Update::MessageEdited` when incoming or response-backed message edits are received in `ActorRuntime`.

## 0.2.0

- Five standalone Mobile SDK crates. Use the Git tag `v0.2.0` and select optional features explicitly. `full` includes all modules.
- Added Compact, Standard and Desktop resource profiles, bounded command and SQLite writer queues, per-chat confirmed history limits and overload reporting.
- Added configurable reconnect budgets, handshake and caller deadlines, cancellation on abandoned initial connections and shutdown waiting for the actor.
- Centralized legacy Mobile session migration. Explicit configuration wins. SQLite retry records are persisted before returning from failed sends.
- Added offline tests for protocol changes, session migration, cancellation and outbox recovery, plus an opt-in Mobile smoke example.
- See [compatibility and limits](docs/sdk-0.2.md) before upgrading. No server, CLI, Web or Android runtime is bundled.

## 0.1.2

The workspace now contains five Rust libraries for the MAX mobile protocol.
The public library API and session formats are unchanged from 0.1.1.

- Build the [terminal client](https://github.com/MaxRust-Labs/max-cli) in its own repository.
- Build [MaxGram and its UniFFI bridge](https://github.com/MaxRust-Labs/max-android) from the Android repository.
- CLI and Android dependencies no longer enable optional SDK features implicitly in workspace builds. Select the features your application uses explicitly.
- CI tests both the default workspace and the optional features used by the applications.

## 0.1.1

[Mobile SDK for MAX 26.45.0](docs/max-26.45.md)
