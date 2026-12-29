# Changelog

## 0.100.0

- **PORT-01–PORT-05 (`max-client::transport`):** Added `RuntimeDependencyMap::workspace_audit()`, `EnvCapability`, `ExecutionModel`, `FsPolicy`, `EnvUnsupportedError`, `PortableTimer`, `PortableRng`, `PortableTaskRunner`, `PortableEnv`, `NativePortableEnv`, `TestPortableEnv`, and shared `run_portable_cancel_restart_scenario` verifying `max-proto` and `max-core` remain pure sans-I/O.

## 0.99.0

- **TRACK-01–TRACK-05 (`max-client::call_runtime`):** Added `CallTrackManager`, `TrackControllerAdapter`, `NullTrackControllerAdapter`, `ParticipantTrackState`, `TrackKind`, `MediaSourceId`, `TrackQualityStats`, and `TrackControlError` enforcing screen-share capability + host consent, single active source per track, and zero leaked tracks on `close_all`.

## 0.98.0

- **MOD-01–MOD-05 (`max-client::api::chats`):** Added `ModerationRule`, `ModerationRuleMatch`, `ModerationCard`, `ModerationDryRunPreview`, `ModerationAuditEntry` (no message body), `ModerationDecisionRequest`, and `ModerationQueue` handling conflicts, deleted targets, revoked roles, and `ReopenedForReview`.

## 0.97.0

- **PUBLISH-01–PUBLISH-06 (`max-client::api::stories`):** Added `ChannelPostCard`, `ChannelCalendar`, `PublishRightCheck`, `StatsValue` (`Missing` vs `Count(u64)`), plus confirmed MAX `26.46.0` (`fc9.java`) `DonationEntryPoint`, `DonationWebAppParams`, `DonationParamsOutcome`, and `build_donation_web_app_params`.

## 0.96.0

- **DRIVE-01–DRIVE-05 (`max-client::media_cache`):** Added `PersonalDriveConfig`, `VirtualFolder`, `DriveFileVersion`, `DriveFileEntry`, `DriveRebuildReport`, `DriveError`, and `PersonalDriveIndex` scoped to an explicit caller-supplied `target_chat_id` (never auto-creating chats) with deduplication, URL expiry tracking, and `rebuild_from_history`.

## 0.95.0

- **ARCHIVE-01–ARCHIVE-05 (`max-client::storage_ext`):** Added `ChatArchiveExporter`, `ArchiveExportScope`, `ArchiveFormat` (`Json`, `Jsonl`, `Markdown`, autonomous `Html` with `escape_html`), `validate_archive_entry_path`, `ArchiveManifest`, and `ArchiveCheckpoint` with filename collision dedup, byte limits, cancel, and strict exclusion of foreign accounts and tokens.

## 0.94.0

- **BRIDGE-01–BRIDGE-05 (`max-client::outbox`):** Added `MessageBridgeEngine`, `BridgeScope`, `BridgeIdPair`, `BridgeOriginTag`, `PendingParentEntry`, `BridgeIncomingMessage`, and `BridgeOutcome` with bidirectional ID mapping, loop prevention, bounded TTL pending-parent resolution, `ContentSharingDenied`, and snapshot restart.

## 0.93.0

- **SINK-01–SINK-05 (`max-client::update`):** Added `EventSink`, `SinkItemOutcome`, `SinkBatchResult`, `JournalSinkBridge`, `BoundedQueueSink`, and `MockWebhookSink` with per-item batch disposition, visible `Ambiguous` outcomes, and `JournalConsumer` ack/nack integration.

## 0.92.0

- **EVENT-01–EVENT-05 (`max-client::update`):** Added `ExternalEventEnvelope`, `ExternalEventVersion`, `BigIntId` (string JSON serialization preserving `> 2^53` and `i64::MAX`), forward-compatible `ExternalEventPayload::Unknown`, `ExternalEventSchemaCatalog`, and `redact_event_error`.

## 0.91.0

- **GROUP-01–GROUP-05 (`max-client::dx`):** Added `AccountGroup`, `GroupSnapshot`, `AccountMemberStatus`, `FairBudgetScheduler`, `GroupOperationReport`, and `AccountGroupCoordinator` with fair round-robin budgeting and isolated member failures/removals.

## 0.90.0

- **LEASE-01–LEASE-05 (`max-client::storage_ext`):** Added `SessionOwnerContract`, safe `LocalProcessFileLock` (`OpenOptions::create_new`), `DistributedLease`, `FencingToken`, `LeaseHandoffPlan`, and `SessionLeaseManager` rejecting stale fencing tokens.

## 0.89.0

- **PROGRESS-01–PROGRESS-05 (`max-client::media_pipeline`):** Added `OperationId`, `OperationPhase`, `ProgressUnit`, `OperationSnapshot`, `OperationControlAction`, `OperationOutcome`, `OperationProgressThrottle`, and `OperationTracker` with single-winner terminal outcome transitions.

## 0.88.0

- **CAP-01–CAP-05 (`max-client::api::chats`):** Added `CapabilityAction`, `ChannelAdminSection` (`Posts`, `Stories`), `CapabilityStatus` (`Allowed`/`Denied`/`Unknown`), `CapabilityDecision`, and `CapabilityEvaluator` with `stories_channel_entry_point` support and cache invalidation.

## 0.87.0

- **COMPOSE-01–COMPOSE-05 (`max-client::api::messages`):** Added `MessageComposer`, `ComposerAttachment`, `SplitStrategy`, `ComposePreview`, `ComposerDraft`, and `ComposeError` with UTF-16 entity-safe chunk splitting and `AttachmentChangedSincePreview` verification.

## 0.86.0

- **SEARCH-01–SEARCH-05 (`max-client::api::chats`):** Added `UnifiedSearchQuery`, `SearchSource` (`Local`, `Server`, `Suggests`), `SourceReadiness`, `UnifiedSearchHit`, and `UnifiedSearchSession` with stale-generation filtering, composite `(chat_id, message_id)` merge, and partial-failure readiness.

## 0.85.0

- **HANDLE-01–HANDLE-05 (`max-client::api`):** Added lightweight `Clone + Serialize` account-scoped handles (`AccountScopedRef`, `MessageHandle`, `UserHandle`, `ChatHandle`, `ChannelHandle`, `CommentHandle`, `StoryHandle`, `MediaHandle`) with explicit `AccountMismatch` and `StaleSessionEpoch` validation.

## 0.84.0

- **JOB-01–JOB-05 (`max-client::outbox`):** Added `JobScheduler`, `JobDefinition`, `MisfirePolicy` (`SkipMissed`, `RunOnceCoalesced`, `CatchUpBounded`), `JobCheckpoint`, and `ScheduledJobRun` with single-active-instance guards, deterministic idempotency keys, and step completion checkpoints.

## 0.83.0

- **FSM-01–FSM-05 (`max-client::storage_ext`):** Added `FsmKey`, versioned `FsmStateRecord`, `FsmTransitionError`, `FsmStore`, and `MemoryFsmStore` with atomic `compare_and_swap`, expiration, event deduplication, and snapshot restart recovery (SQLite schema unchanged at v7).

## 0.82.0

- **CTX-01–CTX-05 (`max-client::dx`):** Added `DispatchContext`, `MiddlewareChain` (before/after onion execution with short-circuit), `PerKeyConcurrencyLimiter`, `ChainAckDisposition` with single-ack guard, and PII-free `DispatchMetrics`.

## 0.81.0

- **FILTER-01–FILTER-05 (`max-client::text_tools`):** Added short-circuit `FilterExpr`, `EventFilterContext`, `FilterOutcome`, and `extract_command_args` with bounded pattern length and AST depth (`MAX_FILTER_PATTERN_LEN`, `MAX_FILTER_DEPTH`) and zero hidden network fetches.

## 0.80.0

- **ROUTE-01–ROUTE-05 (`max-client::dx`):** Added deterministic priority `Router`, `RouteTarget`, `RouteOutcome` (`Handled` / `Continue`), `RouteSource`, and `RouterShutdownReport` unifying `Update` and `EventJournal` dispatch with nested `include_router` and graceful drain.

## 0.79.0

- **OFFLINE-01–OFFLINE-05 (`max-client::outbox`):** Added `OfflineAvailabilityMatrix`, `OfflineIntent`, `OfflineReconciler`, `ThreeWayMergeOutcome`, and `OfflineConflict` with automatic 3-way merge of independent fields, persisted conflict resolution, and explicit `PermissionRevoked` handling.

## 0.78.0

- **BG-01–BG-05 (`max-client::dx`):** Added `ClientLifecycleCoordinator`, `WorkPriority`, `LifecycleState`, `SuspendReport`, and `ResumeOutcome` with deadline-aware suspend checkpoints, active-call preservation, and coalesced multi-signal resume.

## 0.77.0

- **NOTIFY-01–NOTIFY-05 (`max-client::client_state`):** Added `NotificationDecisionEngine`, `NotificationDecision`, `NotificationReason`, `NotificationGroupKey`, lock-screen content masking, `ChannelViewFilterPolicy`, and `batch_reset_single_channel_views` (MAX `26.46.1` `fbi.java:2642`).

## 0.76.0

- **ACK-01–ACK-05 (`max-client::update`):** Added `JournalConsumer`, `EventLease`, `DeliveryDecision`, `DeadLetterEntry`, and `AckError` over `EventJournal` with contiguous cursor advancement, lease expiration reclaim, bounded retries, idempotency keys, and dead-letter replay.

## 0.75.0

- **INBOX-01–INBOX-05 (`max-client::update`):** Added optional bounded `EventJournal`, `EventJournalEntry`, `EventJournalSnapshot`, and `JournalReadOutcome` with named per-account cursors, restart recovery via snapshot (SQLite schema unchanged at v7), disabled mode, and explicit `Gap` reporting on eviction or write failure.

## 0.74.0

- **WATCH-01–WATCH-05 (`max-client::comments`):** Added `EntityWatcherRegistry`, `EntityKey`, `EntityState`, and `EntityPresence` with ref-counted observer coalescing, SDK-clock typing/presence expiration, explicit deleted/revoked states, and teardown on last unsubscribe.

## 0.73.0

- **LIST-01–LIST-05 (`max-client::dx`):** Added `ObservableChatList`, `ChatListRow`, and `ChatListFilter` with deterministic pin/timestamp/id ordering, draft-aware previews, revision tracking, and folder/archive filtering.

## 0.72.0

- **FOCUS-01–FOCUS-05 (`max-client::client_state`):** Added `HistoryFocusController`, `HistoryFocusTarget`, and `FocusWindow` with stale-page generation cancellation, explicit gap flags, deleted-target fallback reason, and forced `load_around` for unsubscribed public channels (`REGULAR` in MAX `26.46.0`).

## 0.71.0

- **TL-01–TL-05 (`max-client::cache`):** Added `TimelineModel`, `TimelineItem`, `TimelineDiffOp`, `TimelineDiffBatch`, and `apply_timeline_diff` with atomic `(revision, snapshot)`, identity-preserving `cid` -> `server_id` promotion, and bounded-buffer `Reset` catch-up.

## 0.70.0

- **SYNC-01–SYNC-05 (`max-client::dx`):** Added `SyncService`, `SyncState`, `SyncSection`, and `SectionReadiness` with local-first restore ordering, per-section readiness/partial-failure reporting, open-chat priority, coalesced sync waiters with cancellation, and epoch reset on account switch.

## 0.69.0

- **LINK-01–LINK-05 (`max-client::text_tools`):** Added side-effect-free `parse_max_link`, `MaxLinkTarget`, `LinkAction`, `ParsedMaxLink`, `CALL_INVITEE_TTL_SECS` (`60`), and `MAX_ALT_APP_SCHEME` (`messaging-platform://`), rejecting disallowed hosts and double-encoding without joining chats or opening apps.

## 0.68.0

- **LIBRARY-01–LIBRARY-05 (`max-client::media_cache`):** Added `SharedContentLibrary`, `SharedContentItem`, and `SharedMediaCategory` keyed by `(chat_id, message_id, position)` with category filtering, album grouping, source-deletion removal, and cache-eviction availability updates.

## 0.67.0

- **ORG-01–ORG-05 (`max-client::storage_ext`):** Added `LocalChatOrgStore`, `OrgSnapshot`, `ChatDisposition`, `MessageReminder`, and `ChatCleanupEstimate` with account-scoped local archive/labels/favorites/pins, undo-delete exposure, deleted-target reminder flags, and outbox-safe cleanup estimates.

## 0.66.0

- **BOOK-01–BOOK-05 (`max-client::api::contacts`):** Added `AddressBookStore`, `AddressBookRecord`, `AvatarSource`, `BookDiffEntry`, `BookMatchKind`, `BookApplyResult`, and `normalize_phone_digits` separating server name/alias/device entry, blocking automatic merge of ambiguous matches, and gating writes on permission and explicit approval.

## 0.65.0

- **PRIV-01–PRIV-05 (`max-client::client_state`):** Added `PrivacyApi`, `PrivacyScope` (`Device`/`Account`/`Server`), `PrivacyDiffEntry`, `PrivacyPreview`, and `PrivacyApplyOutcome` with optimistic server-revision conflict detection and explicit exception tracking.

## 0.64.0

- **ASSET-01–ASSET-05 (`max-client::api::stickers`):** Added `AssetCatalog`, `AssetOrigin`, `AssetCatalogSection`, `AssetCatalogSet`, and `AssetCatalogItem` with account-scoped recents/favorites, delta invalidation, safe textual fallback for legacy/removed items, and epoch-guarded refresh against cache-clear races.

## 0.63.0

- **FWD-01–FWD-05 (`max-client::outbox`):** Added `ForwardBuilder`, `ForwardMode`, `ForwardSourceMessage`, `ForwardMediaRef`, `ForwardExecutionReport`, and `ForwardPairOutcome` layered over `OutboxDagQueue`, blocking copy-bypass when forwarding is forbidden and supporting selective continuation without resending succeeded pairs.

## 0.62.0

- **STORY-01–STORY-05, STORY-02a (`max-client::api::stories`):** Added `StoryBuilder`, `StoryMedia`, `StorySegmentSpec`, `StoryAudience`, `StorySegmentError`, `StoryReplyDraft`, `StoryFeedStore`, and optional Cargo feature `stories-sequential-upload` with `SequentialStoryUploadPlan` (segment validation, resume/rollback, account-switch guard, draft preservation, and local feed expiration/tombstones).

## 0.61.0

- **THREAD-01–THREAD-05 (`max-client::comments`):** Extended `CommentThreadStore` with `ThreadKey`, `ThreadState` (per-post read position, inclusive history ranges, post-deletion/access-revocation tombstones), portable `ThreadPersistenceSnapshot` export/import (keeping SQLite schema at v7), ref-counted observer subscriptions (`subscribe_thread`/`unsubscribe_thread`), and `reconcile_thread_count` exposing explicit incomplete-data status. Verified restart parity, late-push rejection after post deletion, observer teardown, and two-account isolation.

## 0.60.0

- **SOAKPERF-01–SOAKPERF-05 (`BM-12` soak & `B01`–`B30` summary):** Completed full release `bench_suite` (`B01`–`B30`, all `invariants_ok: true`), `soak_runner` fault-injection checks (`clean=0`, `--inject-drop=2`, `--inject-dup=2`, both=`2`), and a clean 30-minute soak (`--profile 1h --rounds 1800`, `1,821,200 ms`, `1,800` expected messages, `18` deleted ranges, `2` reconnects, `0` dropped, `0` duplicates, `ok: true`). Headline deltas vs `0.50.0` (`717f914`): `B09` −47.7%, `B15` −45.3%, `B17` p95 −40.3%, `B24` p50/p95 −8.6%/−16.1%, `B29` −25.4%, `B30` −31.3%.

## 0.59.0

- **LRUPERF-01–LRUPERF-05 (`max-client::media_cache`):** Added an ordered `BTreeMap<u64, String>` LRU index (`lru_order`) replacing the `O(k * N)` linear scan in `evict_lru_locked` with `O(k log N)` `pop_first()`. Moved `std::fs::remove_file` outside the async mutex and gave each LRU write a unique versioned path (`<key>.<version>`) so delayed unlinks can never delete a newer object written to the same logical key. Also fixed stale-generation cleanup to unlink the renamed target instead of the already-moved temp file.

## 0.58.0

- **QUEUEPERF-01–QUEUEPERF-05 (`max-client::outbox`):** Replaced `ScheduledSendQueue`'s `Vec` (sort-on-every-insert, full-realloc `drain_due`) with per-account `BTreeMap<(i64, u64), Vec<ScheduledSendItem>>` preserving exact `(send_at_ms, id)` FIFO order (including duplicate keys and `u64::MAX`), isolating accounts, and removing empty account buckets after draining.

## 0.57.0

- **EVENTPERF-01–EVENTPERF-05 (`max-client::runtime`):** Avoided cloning `notif.message` / `notif.chat` and constructing `Update` payloads on `IncomingMessage` and `MessageEdited` when `updates_tx.receiver_count() == 0` (moving directly into `DbWriteOp` when SQLite is active), and moved `notif.message` directly into `Update::MessageEdited` when sending to subscribers. Preserves bounded queues, ACK/event ordering, lag signaling, reconnects, and clean shutdown.

## 0.56.0

- **WIREPERF-01–WIREPERF-05 (`max-transport-native::tls`):** Eliminated the extra `wire_payload.to_vec()` copy for uncompressed (`cof == 0`) packets inside `read_packet_into_scratch` without altering `max-proto` public API. Added per-reader reusable `scratch` buffer for compressed (LZ4/Zstd) frames with post-frame shrink cap (`64 KiB`), avoiding unbounded pools and global locks while preserving exact framing, decompression limits, and error semantics.

## 0.55.0

- **FTSPERF-01–FTSPERF-05 (`max-client::store::sqlite`):** Selected `chat_id`, `message_id`, and `search_text` during `upsert_message_in_tx` conflict lookup and omitted `search_text` from `UPDATE ... SET` when `(chat_id, message_id, search_text)` are unchanged, skipping SQLite's `AFTER UPDATE OF search_text` trigger (`messages_fts_au`) and eliminating redundant FTS5 delete+insert churn while still persisting metadata updates (`cid`, `status`, reactions, `edit_count`). Verified trigger-skip count = 0 via test audit trigger and multilingual Cyrillic/Latin FTS parity. SQLite schema stays at v7.

## 0.54.0

- **STARTPERF-01–STARTPERF-05 (`max-client::store::sqlite`):** Eliminated the N+1 per-chat query loop inside `SqliteStore::hydrate_cache` by batching chat message reads into chunked (`64` chats/query) `ROW_NUMBER() OVER (PARTITION BY chat_id ORDER BY time DESC, seq DESC, message_id DESC, COALESCE(cid, 0) DESC)` window queries returning messages in exact chronological order, preserving the `per_chat_messages` cap, equal-timestamp tie-breaking, tombstones, folders, markers, and single-connection safety. SQLite schema stays at v7.

## 0.53.0

- **WRITEPERF-01–WRITEPERF-05 (`max-client::store::sqlite`):** Extracted `upsert_message_in_tx` and added `pub(crate) SqliteStore::upsert_messages_batch` committing bounded chunks (`16`–`128`, default `64`) per transaction without changing SQLite schema v7 or durability settings. Wired into `MessagesApi::history`, `DbWriteOp::LoggedIn`, and `persist_cache`, collapsing per-message transaction overhead while preserving tombstones, `cid` reconciliation, edit history, anti-delete rules, FTS5 sync, and idempotent retries.

## 0.52.0

- **CACHEPERF-01–CACHEPERF-05 (`max-client::cache`):** Replaced per-message linear scan + full sort + full trim inside `ClientCache::apply_chat_history` with a temporary page-scoped `id`/pending-`cid` index and single sort/trim pass (delegating pages of ≤1 message directly with zero index overhead). Added `insert_sorted` fast-path and sort-key-change guard in `upsert_message_outcome` to avoid redundant sorts and trims while preserving `(time, id, cid)` order, tombstones, anti-delete protection, edits, and `cid` reconciliation. SQLite schema stays at v7.

## 0.51.0

- **PERF-01–PERF-05:** Established `0.50.0` (`717f9144ba2b518e996ac8a76f450c44212a34dc`) release baseline with `bench_suite` (`B01`–`B30`, all `invariants_ok: true`) and `bm10_cold_open --pairs 15` on Windows 11 / AMD Ryzen 5 5500 / `rustc 1.99.1`, leaving `benchmarks/thresholds.json` (`approved: false`) untouched. Confirmed priority ranking for `REL-520`–`REL-590`. SQLite schema stays at v7.

## 0.50.0

- **CMT-01–CMT-05 (`max-client::comments`):** Added thread-scoped `CommentThreadStore` keyed by `(account_id, chat_id, post_id, comment_id)` supporting single-comment lookup (`get_comment`), thread-validated optimistic editing with exact rollback on `PermissionDenied`, typed deletion refusal without mutating state, revision-checked reactions, and `apply_server_push` preventing stale push/response reordering or resurrecting deleted comments. SQLite schema stays at v7.

## 0.49.0

- **DX-01–DX-06 (`max-client::dx`):** Added cursor-safe `IterBuffer` + `clamp_reactions_first_page_size` (`1..=100`, default `15`), leak-free `Standby` event waiter (auto-cleanup on timeout/cancel), `StanzaInterceptor` / `InterceptorRegistry` protecting `Ping`/`Ack`/`Auth` frames, `RetryPolicy` (`NoRetries` / `AutoSleep` with default retryable `["io.exception"]`), `SendWindowSignal`, `PingReservedRateLimiter`, multi-account `AccountManager` (per-account proxy slot, active-account event filtering, `events_dropped`), and PII-free atomic `SdkTelemetry`. SQLite schema stays at v7.

## 0.48.0

- **TEXT-01–TEXT-05 (`max-client::text_tools`):** Added `parse_markdown`, `parse_html`, and `escape_html` computing exact UTF-16 entity offsets (verified on emoji surrogate pairs and Cyrillic), `MSG_SEND_ATTACHES_FIELD` (`"attaches"`) vs `MSG_EDIT_ATTACHMENTS_FIELD` (`"attachments"`) constants, `format_mention` and safe bounded `parse_vcard`, pre-flight validators (`validate_message_text`, `validate_chat_title`, `validate_bot_commands_count` max `32`, `validate_start_payload` max `128`, `validate_album_size` max `10`), and `EventKind` bitmask filter. SQLite schema stays at v7.

## 0.47.0

- **E2EEX-01–E2EEX-06 (`max-client::e2ee_v2`, gated by `feature = "e2ee"`):** Added transactional `RatchetSession` (separate `MAX_ADVANCE = 65_536` and `MAX_SKIP = 256` bounds, state advances only after AEAD success, replay protection, volatile zeroize on `Drop`), `OfferBinding` binding `(version, chat_id, from_id, to_id)` into AAD, `PeerIdentityPin` & symmetric 6-digit `compute_sas_code`, chunked `encrypt_attachment_chunk`/`decrypt_attachment_chunk`, `import_with_force_dh`, `PqHybridMode` X-Wing capability boundary, and `SFrameCipher` call media-frame encryption hook with replay/AAD negative checks. SQLite schema stays at v7.

## 0.46.0

- **STOREX-01–STOREX-06 (`max-client::storage_ext`):** Added modular `StateStore`, `MediaStore`, `CryptoStore` traits with `MemoryDomainStore` and reusable `verify_state_store_contract`; feature-gated (`e2ee`) `StoreCipher` (ChaCha20-Poly1305 + HKDF-SHA256 subkeys, volatile zeroize on `Drop`, explicit `KdfMismatch` error); stop-before-export/import and archive path-traversal guards; 50 MiB `VACUUM INTO` free-space check (`check_db_copy_space`); and `atomic_replace_db_file` with stale `-wal`/`-shm` rejection and rollback. SQLite schema stays at v7.

## 0.45.0

- **STATE-01–STATE-05 (`max-client::client_state`):** Added `GhostReadStore` / `PrivacyReadPolicy` separating `ghost_mode` (presence) and `anti_read` (auto `CHAT_MARK 50`), supporting `15 -> 0 -> 3` local unread tracking, explicit `reveal`/`reveal_all`, and `ReadGateDecision::RequireExplicitReveal` for implicit reveals such as poll voting; local-only `DraftStore` isolated by `(account_id, chat_id, post_id)` with deduplication, account switch memory wipe, and account deletion purge (no speculative draft opcodes); deferred `ChatScrollMemory` (`flush_on_close`); `MessageRanges` coverage algebra (`covers_window`, `coverage_of_fetch`, `clip_older`, `clip_newer`, `clip_around`) and `should_confirm_remote_delete` enforcing the 2-minute `HISTORY_SETTLE_WINDOW_MS`; and pure-Rust FTS5 helpers (`build_fts5_prefix_query`, `should_rank_fts5_query` with `MIN_RANKED_TERM_LEN = 3`, `chunk_ids_for_hydration` with `900`). SQLite schema stays at v7.

## 0.44.0

- **OUTBOX-01–OUTBOX-05 (`max-client::outbox`):** Added account/epoch-isolated `OutboxDagQueue` (DAG dependencies for text, `upload -> send`, edit, delete; persistent `OutboxSnapshot`; in-flight restart recovery to `TerminalOutcome::Unknown` preventing silent duplicates; per-chat `wedge_chat`/`unwedge_chat` and cascading `abort`), `classify_send_backpressure` (`server_packet_queue_overflow` / `not.ready`), `ScheduledSendQueue`, deduplicated `BlastQueue` with cooperative cancel and DLQ `requeue_dlq()`, and rolling 3h/6h/12h/24h `NewChatRateLimiter` with rollback on send failure. SQLite schema stays at v7.

## 0.43.0

- **MEDX-06–MEDX-11 (`max-client::media_cache`):** Added disk LRU `MediaCache` with deterministic hex keys, atomic `tmp -> rename` writes, 20-way single-flight coalescing, and generation-safe `clear()` rejecting stale pre-clear in-flight writes; pinned `keep_` region (`DeletedMediaKeeper` returning explicit `KeepOutcome::RegionFull` without blocking LRU); serialized debounced `CacheJanitor`; `validate_resume_response` (`Content-Range` + `ETag`); portable `ObjectStore` + `LocalDiskObjectStore`; `LinkPreviewLimits`; and `CallSoundManifest` (`CALL_SOUND_KEYS`, strict lowercase SHA-256 hex, HTTPS-only URLs, local fallback). SQLite schema stays at v7.

## 0.42.0

- **MEDX-01–MEDX-05c (`max-client::media_pipeline`):** Added pure-Rust OGG/Opus mono 48 kHz voice validator with CRC32 verification (explicitly rejecting WebM/WAV/MP3), pure-Rust MP4 `edts` -> `free` box sanitizer (no FFmpeg required), sequential/opt-in parallel `RangeUploadPlan` with `MonotonicProgressThrottle`, account-isolated `AttachReadyTracker` (`NOTIF_ATTACH 136`, supporting early pushes), RAII `MediaFileHandle` and `adaptive_transfer_timeout`, strict HTTP-200 JSON parser (`parse_upload_response_json` rejecting `error_msg`/`error_code`), reversible `repair_latin1_mojibake`, `sanitize_header_param` / `sanitize_disk_filename`, `UploadsCleanupScheduler`, and `FdOpeningPolicy` (`Eager`/`Lazy`). SQLite schema stays at v7.

## 0.41.0

- **MAX `26.46.0` / `26.46.1` support (`max-integrity`, `max-proto`):** Added built-in `IntegrityBaseline` entries for MAX Android `26.46.0` (build `6964`) and `26.46.1` (build `6968`) across all 4 ABIs, bumped `LATEST_MAX_VERSION`, `MAX_APP_VERSION = "26.46.1"`, `MAX_BUILD_NUMBER = 6968`, and updated `LEGACY_MOBILE_VERSIONS`.
- **CALLX-06–CALLX-11 (`max-client::call_runtime`):** Added portable WebRTC-independent call runtime traits (`CallHandle`, `CallEvents`, `AudioSource`/`AudioSink`, `EncodedAudioSource`/`EncodedAudioSink`, `VideoSource`/`VideoSink`, `RelayTransportFactory`, `NullCallHandle`), strict `TurnUri` parser (`turn:`/`turns:`, IPv4 & bracketed IPv6), `RelayOnlyPolicy` (forbids STUN and host/srflx/prflx candidates with no direct fallback), `TurnProxyRelay` (loopback TCP relay over HTTP CONNECT / SOCKS5 behind `proxy` feature and loopback-only test forwarder with clean `Drop`/`close`), `MultiDeviceCallTracker`, `CalloutMode` (`0/1/2`), `CalloutStatus`, `IncomingGroupCallSummary`, and `HoldMicRestoreState`.
- Added regression test verifying `AuthResponse` decodes MAX `26.46.0` `passwordChallenge` shape with optional `token`/`tokenTypes`/`tokenAttrs`/`profile`. SQLite schema stays at v7.

## 0.40.0

- **CALLX-01–CALLX-05a (`158`, `103`, `vcp`, `calls.okcdn.ru/fb.do`, WS2):** Added `OkTokenResponse` (redacted `Debug`), `InboundCallsResponse`, `OkcdnConfig` (telemetry `vchat.clientStats` disabled by default, `wt_endpoint` kept strictly separate from WS2), feature-gated (`media`) `OkcdnClient`, strict LZ4 `decode_vcp` decoder (`{rawLen}:{base64(lz4(json))}` capped at 256 KiB with redacted `VcpDecoded`), and sans-I/O `Ws2SignalingMachine` (caller/callee role separation, single callee `accept-call`, raw `"ping"` -> `"pong"`, idempotent `close_once` across native hangup and WS2 close races) in `max-client::api::calls_signaling`.
- Added `CallsApi::ok_token (158)` and `CallsApi::get_inbound_calls (103)`. Exposed `max_proto::{lz4_compress_raw, lz4_decompress_exact}`. SQLite schema stays at v7.

## 0.39.0

- **BOTX-01–BOTX-06 (`64 botStarted`, `119`, keyboards, `initData`, commands, retry):** Added `max-client::api::bots` with `BotsApi::{send_bot_start, suspend_bot}` (enforcing 128-char `startPayload` limit), typed `InlineKeyboard` / `InlineButton` covering all 7 button kinds (`callback`, `link`, `request_geo_location`, `request_contact`, `message`, `open_app`, `clipboard`), pure-Rust HMAC-SHA256 `verify_init_data` (`"WebAppData"` + constant-time comparison + duplicate-key rejection + TTL expiry + redacted `InitDataClaims`), `parse_bot_command`, `strip_leading_bot_mention`, and `NotReadyRetryPolicy` (20 standard / 30 video attempts, never retrying ambiguous `Unknown` disconnects).

## 0.38.0

- **OP-01–OP-06 (`34`, `39`, `43`, `VersionCatalog`, capability audit):** Added `ContactUpdateRequest::rename` (`action="UPDATE"`), `ContactPhotosRequest`/`Response (39)`, `RemoveContactPhotoRequest (43)`, `ContactsApi::{rename, photos, remove_photo}` (preserving cached contact name on server denial), extensible local `VersionCatalog` / `VersionCatalogEntry` (zero auto network requests), and explicit `OpcodeSupportStatus` / `opcode_audit_status` table separating implemented, decoder-only, unconfirmed, and out-of-scope opcodes.
- Added `rel_380_400` offline mock tests. **Compatibility & rollback:** SQLite schema stays at v7. Roll back by restoring `release/0.35.0-0.37.0` (`893ba9a`) and lockfile.

## 0.37.0

- **AUTHX-01–AUTHX-07 (`288`/`289`, `294`/`291`, `23`, `16`, `25`, `116`, `LOGIN2`):** Added feature-gated Web/WS QR-login state machine (`WsQrSession`, `WsQrPollStatus`, `WsQrLoginState`, `WsQrNextAction`, `WsQrLoginMachine`) in `max-transport-native::ws` preventing duplicate `291` completion on repeated `289` polls (while keeping mobile `AUTH_QR_APPROVE = 290` strictly separate).
- Added `CallTrackId`, `AuthTrackRequest`/`Response`, `AuthRegisterWithAvatarRequest`, `SetProfilePhotoRequest`, `PresetAvatarsResponse`, `AuthLoginProfileDeleteRequest`/`Response` (verified in `decompiled/26.45.0` `lkc.java:246`), `needs_login2`, and `merge_login2_if_same_connection` in `max-proto::payload::auth`. All track IDs, tokens, and secrets are redacted in `Debug`.
- Added `AuthApi::{check_call_status, auth_by_call_track, register_with_avatar, set_profile_photo, preset_avatars, login_profile_delete}`, pure provider traits (`SmsCodeProvider`, `PasswordProvider`, `EmailCodeProvider`, `QrHandler`), and bounded `ReloginPolicy`. Unconfirmed opcodes `98`/`99`, `101`, `199`, `200` remain unmodeled without speculative payloads.
- Added `rel_370` offline mock tests. SQLite schema stays at v7.

## 0.36.0

- **CHATX-01–CHATX-07 (`64`, `55`, `59`, `77`, `22`, `162`, `161`, `117`, `49`):** Added `ChatAdminPermission` (separate `55` wire names vs `77` bitmask, no cross-opcode auto-retry), `CreateChatRequest` (`CHAT`/`CHANNEL`), `ChatAdminMembersUpdateRequest`, `JoinRequestsUpdateRequest`, `ConfigCategory` + `merge_config_category` (`error.push.wrong.category` isolation), `ComplaintReasonsRequest`/`Response`, `ComplaintRequest` (`hr3.java:293-310`), `ChatComplainRequest`, and `CommentThreadHistoryRequest`. Extended `ChatUpdateRequest` with optional `revokePrivateLink`, `link`, `changeOwnerId`, and `adminParticipants`.
- Added `ChatsApi::{create_group, create_channel, set_description, set_chat_photo, set_chat_access, refresh_invite_link, assign_admin, assign_admin_with_history, revoke_admin, transfer_channel_ownership, get_join_requests, confirm_join_requests, decline_join_requests, set_channel_comments, set_channel_options, block_comment_author, set_chat_mute, update_user_settings, get_complaint_reasons, send_complaint, chat_complain, get_comment_thread_history, reply_comment}`.
- Added `rel_360` offline mock tests covering admin denial cache preservation, join requests, complaints, config category isolation, and isolated comment threads. SQLite schema stays at v7.

## 0.35.0

- **SEC-01–SEC-08:** Capped Zstd (`cof = -1` / `0xFF`) decompression in `max-proto/src/frame.rs` at `MAX_DECOMPRESSED_LEN = 5 MiB` with `checked_add`, trailing-byte rejection, truncation rejection, and checksum verification. Verified LZ4 threshold (31/32/33 bytes) and coefficient bounds (never emitting `0xFF` for LZ4).
- Added `max-proto::msgpack_guard` enforcing `bin` encoding for confirmed binary fields (`wave`, `chatCacheFingerprint`, `chatsCountGroups`, `previewData`), nesting/node limits, and opaque `Ext` preservation.
- Added `Opcode::is_push_only` (`128..=159` excluding `144`, `145`, `158`) enforced inside `MobileSession::build_rpc_request` and `build_raw_rpc_packet`.
- Added fail-closed `ProxyMode::Blackhole`, `RouteDecision::Blocked`, and `ProxyRoutePolicy::from_proxy_url_fail_closed` preventing silent direct IP fallback on invalid proxy config while keeping explicit `Direct` available.
- Added `max-transport-native::net_guard` (`SsrfSafeResolver`, `CidrAllowRule`, `is_non_public_ip`) blocking loopback/private/link-local/CGNAT/reserved/v4-mapped IP ranges across DNS hops and redirects.
- Added `max-core::redact` (recursive `redact_msgpack`, `redact_str`, `is_sensitive_key`) and `max-core::keepalive` (`DeadSocketTracker` with monotonic `first_send_since_recv`, `LoginRateLimiter`). Wired `transport_generation`, `probe_liveness`, and `DeadSocketTracker` into `max-client`.
- Added cascade-delete guard `MessagesApi::is_cascade_delete_risky` and `MessagesApi::delete_checked` blocking `MSG_DELETE (66)` with `forMe=false` after `MSG_DELETE_RANGE (92)` on the same chat.
- Added `rel_350` offline mock tests. **Compatibility & rollback:** SQLite schema stays at v7. Roll back by restoring `release/0.33.0` (`5e8fd42`) and lockfile.

## 0.33.0

- **NET-01–NET-05:** Added `normalize_bypass_pattern`, `ProxyBypassPolicy`, `ProxyMode::{Direct, Proxy}`, `RouteDecision`, `ProxyRoutePolicy` (including shared `resolve_url` across TCP/TLS, WS, and auxiliary HTTP), and `connect_tcp_with_policy` in `max-transport-native/src/proxy.rs`. Existing `ProxyConfig::{Socks5, HttpConnect}` remains backwards-compatible with redacted `Debug`.
- Added optional feature-gated `max-transport-native::ws` (`ws = ["dep:serde", "dep:serde_json"]`, no new external crates, zero GPL-3.0 code) defining distinct `WsTransportProfile::BinaryMsgPackLz4` (`wss://api.oneme.ru/websocket`, `ver = 10`, QR status `BlockedPendingLiveVerification` — `AUTHX-01` blocked pending live check) and `WsTransportProfile::JsonTextV11` (`wss://ws-api.oneme.ru/websocket`, `ver = 11`, QR status `CandidateUnverified`). No automatic profile switching or session transfer.
- Enforced strict frame-kind and protocol-version validation (`decode_ws_frame`), clean `Close` handling during QR wait, shared `resolve_ws_route`, and clean build both with and without `ws`. `max-core` stays pure sans-I/O.
- **Compatibility & rollback:** SQLite schema stays at v7. Roll back by restoring `release/0.32.0` (`b568c87`) and lockfile.

## 0.32.0

- **2FA-01–2FA-06 (`104`, `107`–`113`, `115`):** Added `AuthValidatePasswordRequest` (`107`), `AuthValidateHintRequest` (`108`), `AuthVerifyEmailRequest`/`Response` (`109`, response verified in `decompiled/26.45.0` `m4d.java:673-827`), `AuthCheckEmailRequest`/`Response` (`110`, response verified in `dif.java:1011-1132`), `AuthCheckPasswordRequest`/`Response` (`113`, response verified in `uqj.java:1139-1234`), and `AuthSetTwoFaRequest::with_email_verified()` (`expectedCapabilities` + `4`) in `max-proto`. Request shapes follow `references/rumax/src/api/two_factor.rs`. All secret fields (`track_id`, `password`, `email`, `verify_code`) are redacted in `Debug`.
- Added `AuthApi::{validate_two_fa_password, validate_two_fa_hint, verify_two_fa_email, check_two_fa_email, check_two_fa_password, fetch_two_fa_status, setup_two_fa, change_two_fa, disable_two_fa}`. `check_two_fa_password (113)` is strictly separated from login `verify_password (115)`. `113` failures block `AUTH_SET_2FA (111)`, `111` is never blindly retried on timeout/disconnect, and `104` is re-read after success.
- Added `rel_320` offline tests covering setup/change/disable capability combinations (`[0, 3, 4]`, `[1, 3]`, `[5]`), wrong current password blocking `111`, expired track errors without corrupting the session, no blind retry on `111` timeout, and canary checks across `Debug`/`Display`/`tracing`.
- **Compatibility & rollback:** SQLite schema stays at v7. Roll back by restoring `release/0.31.0` (`97b786a`) and lockfile.

## 0.31.0

- **APP-01–APP-06 (`160`, `106`, `105`):** Added `WebAppInitDataRequest`, `WebAppInitDataResponse` (`fk6.java:1079-1216`, `fjn.java:4-35`), `PhoneWebappShareRequest`, `PhoneWebappShareResponse` (`m4d.java:889-1042`, `otn.java:4-37`), `ExternalCallbackRequest`, and `is_valid_https_webapp_url` in `max-proto`. Outgoing request keys for `160`, `106`, and `105` match `references/rumax/src/api/bots.rs`; all sensitive fields (`start_param`, `url`, `query_id`, `phone`, `hash`) are redacted in `Debug`.
- Added `ChatsApi::prepare_web_app` (cancellable by dropping the future, checks `session_epoch` to reject stale late responses, validates `https://` URL, never opens a WebView or persists launch data), `ChatsApi::share_phone_with_webapp` (refuses without network I/O unless `user_consented == true`), and `ChatsApi::submit_external_callback` (separate from `MessagesApi::send_callback (118)`).
- Added `rel_310` mock tests covering concurrent out-of-order isolation, missing/invalid/non-HTTPS URL rejection, phone-share refusal, `session_epoch` invalidation, cancellation, headless no-WebView usage, and canary redaction.
- **Compatibility & rollback:** SQLite schema stays at v7. Roll back by restoring `release/0.30.0` (`67e285a`) and lockfile.

## 0.30.0

- **GEO-04–GEO-07 (`124`, `125`):** Added `LocationStopRequest { chat_id, message_id }` (`b7b.java:166-171`) in `max-proto` and `MessagesApi::stop_location` in `max-client`. Outgoing request constructor for `LOCATION_SEND (125)` remains unconfirmed in `decompiled/26.45.0` / `26.44.1`, so no speculative send struct was added.
- Added `rel_300` tests verifying explicit `LOCATION_STOP (124)`, deterministic `Clock`-based TTL expiry and permission revocation (no restart resumption), and coordinate canary redaction in `Debug` (no SQLite/outbox storage).
- **Compatibility & rollback:** SQLite schema stays at v7. Roll back by restoring `release/0.29.0` (`8785c65`) and lockfile.

## 0.29.0

- **GEO-01–GEO-03 (`147`, `148`):** Added `LocationPoint` (with WGS84/NaN/accuracy validation via `is_valid()` and redacted `Debug`), `NotifLocation` (`nsd.java:4-30`, `s6b.java:13-53`), and separate `NotifLocationRequest` (`xmh.java:373`) in `max-proto`.
- Wired `Opcode::NotifLocation` → `Update::LocationUpdated` and `Opcode::NotifLocationRequest` → `Update::LocationRequested` (`max-core` → `max-client`). Receiving `148` never collects GPS or transmits coordinates automatically.
- Added `rel_290` tests verifying separate event delivery, zero automatic outbound location packets, and coordinate redaction in `Debug`.
- **Compatibility & rollback:** SQLite schema stays at v7. Roll back by restoring `release/0.28.0` (`b2079e5`) and lockfile.

## 0.28.0

- **CFG-01–CFG-04 (`22`, `134`):** Added `AccountSettingsPatch` (with partial `merge_into`), `ConfigUpdateRequest` (`hr3.java:16-171`, case 26), and `NotifConfig` (`bsd.java:4-19`, `xmh.java:277`) in `max-proto` with redacted `Debug` so push tokens, hashes, and private settings never leak.
- Wired `Opcode::NotifConfig` → `SessionEvent::ConfigUpdated` (`max-core`) → `Update::ConfigUpdated` (`max-client`). Normal connect performs zero unsolicited `CONFIG (22)` writes.
- Added `rel_280` tests verifying no unsolicited writes, `NOTIF_CONFIG` routing, secret canary redaction, and partial merge semantics.
- **Compatibility & rollback:** SQLite schema stays at v7. Roll back by restoring `release/0.27.0` (`ae1806e`) and lockfile.

## 0.27.0

- **BAN-01–BAN-03 (`302`, `292`):** Added `BannersGetRequest`, `BannerItem` (preserving unknown types via `extra`), `BannersGetResponse` with `is_due(now_ms)`, and `NotifBanners` in `max-proto` (`q9b.java:29`, `s01.java:8`, `crd.java:6-15`, `xmh.java:415`).
- Wired `Opcode::NotifBanners` → `SessionEvent::BannersUpdated` (`max-core`) → `Update::BannersUpdated` (`max-client`). No automatic link opening or impression ack is performed.
- Added `rel_270` tests covering `NOTIF_BANNERS` routing, unknown banner types, cursor progression via `BANNERS_GET (302)`, and deterministic `Clock` show-time evaluation.
- **Compatibility & rollback:** SQLite schema stays at v7. Roll back by restoring `release/0.26.0` (`ddb61c0`) and lockfile.

## 0.26.0

- **LIVE-01–LIVE-04 (`62`):** Added `LIVESTREAM_INFO_BATCH_SIZE = 40`, `ChatLivestreamInfoRequest`, `LiveStreamInfo`, and `ChatLivestreamInfoResponse` with `merge_monotonic` in `max-proto` (`py3.java:19,33-43`, `n2b.java:4-18`, `fk6.java:1016,1042`). Added `ChatsApi::livestream_info` with dedup, empty-input short-circuit, chunking at `40`, and `rel_260` tests.
- **LIVE-05:** Playback API remains out of scope until the protocol boundary is confirmed. No polling loop is spawned without subscribers.
- **Compatibility & rollback:** SQLite schema stays at v7. Roll back by restoring `release/0.25.0` (`279554d`) and lockfile.

## 0.25.0

- **ORG-01 / ORG-02 (`256`, `308`):** Added strongly typed `OrganizationId(i64)`, `EntityOrgChatIdRef`, `EntityOrgIdWrapper`, `OrgInfoRequest` (`kte.java:7-13`), `EntityOrgInfoRequest` (`mr7.java:9-13`, `type = 2`), `OrganizationInfo` (preserving unknown fields via `extra`), `OrgInfoResponse` (`y9d.java:356`), and `EntityOrgInfoResponse` in `max-proto`.
- **ORG-03–ORG-05:** Added `ChatsApi::org_info` (deduplicated, empty-input short-circuit, no unproven TTL cache) and `ChatsApi::entity_org_info` (distinguishing absent link from access denied), plus `rel_250` two-account isolation tests.
- **Compatibility & rollback:** SQLite schema stays at v7. Roll back by restoring `release/0.24.0` (`803df05`) and lockfile.

## 0.24.0

- **PHOTO-01 / PHOTO-02 (`203`):** Added `PhotoUrlRefreshResponse { attaches }` decoder in `max-proto` (`eif.java:4-25`, `cqe.java:272`, re-exported from `payload/mod.rs`) with redacted `Debug` so temporary signed URLs are never leaked. Outgoing request constructor for opcode `203` remains unconfirmed in `decompiled/26.45.0` / `26.44.1`, so no speculative RPC request struct was added.
- **PHOTO-03–PHOTO-06:** Added `rel_240` tests with a local loopback HTTP stand (`127.0.0.1:0`) verifying confirmed URL-expiry classification (no refresh on arbitrary 403/404), coalesced single-refresh across 10 concurrent readers with 1-refresh/1-retry cap, buffer reset without prefix duplication, and SHA-256 integrity.
- **Compatibility & rollback:** SQLite schema stays at v7. Roll back by restoring `release/0.23.0` (`ca75894`) and lockfile.

## 0.23.0

- **STAT-01 (`74`):** Verified `MSG_GET_STAT = 74` request (`ys5.java:133-143`, case 18: optional `chatId` when non-zero, optional `messageIds` when non-empty) and response (`v7d.java:19-30`, `wgc.java:15-34`).
- **STAT-02 / STAT-03:** Added `MsgGetStatRequest`, `MessageStatCounters { views, forwards }`, and `MsgGetStatResponse { stats: BTreeMap<i64, Option<MessageStatCounters>> }` in `max-proto` (re-exported from `payload/mod.rs`). Distinguishes explicit zero counters, empty `{}`/`null` entries (`None`), missing keys, partial fields, stringified/integer keys, and unknown fields. Kept strictly separate from `StoryStats`, reactions, and read marks.
- **STAT-04 / STAT-05:** Added `MessagesApi::get_stats` and `rel_230` mock-client tests covering empty input rejection, out-of-order concurrent replies, same `message_id` across chats, zero vs absent vs empty, and access denied errors.
- **Compatibility & rollback:** SQLite schema stays at v7. Roll back by restoring `release/0.22.0` (`8dc2c16`) and lockfile.

## 0.22.0

- **COMMON-01 (`198`):** Verified `CHAT_SEARCH_COMMON_PARTICIPANTS = 198` request (`hr3.java:280-290`, case 20: `userIds`, `count` defaulting to `50`, optional `marker`) and response (`yf4.java:85-204`: `commonChats`, `hasMore`, `marker` with negative values normalized to `None`).
- **COMMON-02:** Added `CommonParticipantsRequest`, `CommonParticipantsResponse`, and `DEFAULT_COMMON_CHATS_COUNT` in `max-proto` (re-exported from `payload/mod.rs`) with synthetic MessagePack fixtures covering pagination, negative marker normalization, empty maps, nulls, and unknown fields. Added `ClientCache::merge_chat_summary` so brief `commonChats` entries never overwrite populated fields of an existing full local `Chat`.
- **COMMON-03 / COMMON-04:** Added `ChatsApi::common_chats_page`, `ChatsApi::common_chats_all`, and `CommonChatsResult` (re-exported from `max-client`) with first-seen order preservation, deduplication by `chat.id`, cursor-loop guards (`hasMore = true` with missing/repeating `marker` terminates with `stopped_reason`), and `rel_220` tests covering overlapping pages, access denied, empty input, and two-profile isolation.
- **Compatibility & rollback:** SQLite schema stays at v7. Roll back by restoring `release/0.21.0` (`9ec7588`) and lockfile.

## 0.21.0

- **MEN-01 (`127`):** Verified `GET_LAST_MENTIONS = 127` (`cqe.java:165` in `26.45.0`, `vve.java:165` in `26.44.1`) and `lastMentionMessageId` (`ap3.java:238` / `no3.java:236`). Outgoing request constructor for opcode `127` remains unconfirmed, so no speculative RPC request struct was added.
- **MEN-02 (`a79.java:23`, `ut5.java:18`):** Added `GetLastMentionsResponse { mentions: Vec<Message> }` decoder in `max-proto` (re-exported from `payload/mod.rs`) handling valid lists, empty arrays, missing `mentions`, and skipping invalid items.
- **MEN-03:** Added `Chat.last_mention_message_id: i64` (`lastMentionMessageId`, default `0`, lenient decode) and updated `ClientCache::upsert_chat` so partial updates with `0`/omitted IDs preserve the saved non-zero ID without breaking legacy payloads.
- **MEN-04 / MEN-05:** Added `crates/max-client/tests/mock_client/rel_210.rs` verifying `MessagesApi::get_by_ids` fallback without implicit `ChatMark` (`mark_read`), duplicate filtering, deleted-range (`140`) exclusion, left/unavailable chat handling, and unread counter preservation.
- **Compatibility & rollback:** SQLite schema stays at v7. Roll back by restoring `release/0.20.0` and lockfile.

## 0.20.0 (Draft)

- **STORE01 (`BM-10` harness):** Added standalone `benchmarks/harness/src/bin/bm10_cold_open.rs` (`required-features = ["sqlite"]`) comparing legacy SQLite v1→v7 migration opens vs current v7 opens on alternating fresh copies of 1,000 synthetic messages (raw samples, p50/p95, ID reconciliation, outbox, deleted ranges `140`, pinned states `243`), plus interrupted-migration recovery and two-account DB isolation checks.
- **LOAD02 (`BM-12` 72h profile):** Reuses `benchmarks/harness/src/bin/soak_runner.rs --profile 72h`; the continuous 72-hour run remains an open manual release gate.
- **SDK02 (Compatibility & rollback):** Verified `max-client` feature-mode compilation (`--no-default-features`, default `json-store`, `--no-default-features --features sqlite`). Consumer repos (`max-android`, `max-cli`) remain untouched at their pinned revisions.
- **Open manual gates:** Continuous 72-hour `LOAD02` soak and full `verify.py --full` / consumer integration matrix are deferred to release time.
- **Compatibility & rollback:** SQLite schema stays at v7. Roll back by restoring `release/0.19.0` and lockfile.

## 0.19.0 (Draft)

- **CALL04 (`163`/`79`/`165`):** Added `CallHistorySyncRequest`/`Response` (`i2e.java:215`) and `CallsApi::sync_history` keeping the `callHistorySync` cursor isolated from `VIDEO_CHAT_HISTORY (79)` and persisting it to `sync_markers`.
- **CALL05 (`164`):** Added `CallHistoryClearRequest` (`i2e.java:134`) and `CallsApi::clear_history` (explicitly rejects empty `history_ids` until server semantics are confirmed; preserves records on error).
- **LOAD01 (`BM-12` harness):** Added standalone `benchmarks/harness/src/bin/soak_runner.rs` with external expected-event oracle, `140`/`243` events, reconnect simulation, `--profile smoke|1h|72h`, and `--inject-drop`/`--inject-dup` self-test verification.
- **Open manual gates:** Live two-device audio/video verification (`AV01` / `BM-11`) and continuous 1-hour `soak_runner --profile 1h` rehearsal (`LOAD01`) remain open manual checks; media engine was intentionally not modified without a reproduced defect.
- **Compatibility & rollback:** SQLite schema stays at v7. Roll back by restoring `release/0.18.0` and lockfile.

## 0.18.0

- **CONTACT01 (`131`/`139`):** Added `NotifContact` (`gsd.java:13`), `SessionEvent::ContactUpdated`, `SessionEvent::ContactSortUpdated`, `Update::ContactUpdated`, and `Update::ContactSortUpdated`.
- **CONTACT02 (`21`):** Added `SyncAddressBookRequest`/`Response` (`t1h.java:303`) and `ContactsApi::sync_address_book` (never sets `reset_contacts: true` by default).
- **PREF01 (`61`/`196`):** Added `ChatPersonalConfigRequest` (`g74.java:55`), `ChatHideRequest` (`ru3.java:102`), `ChatsApi::set_personal_config`, and `ChatsApi::hide` (does not delete chat history).
- **SUG01 (`300`):** Added `ChatSuggestRequest`/`Response` (`hr3.java:319`) and `ChatsApi::suggest`.
- **BOT01 (`144`/`145`):** Added `BotCommand`, `ChatBotCommandsRequest`/`Response` (`o1k.java:464`), `BotInfoRequest`/`Response` (`lc1.java:66`), `ChatsApi::bot_commands` (never triggers callbacks), and `ChatsApi::bot_info`.
- **Compatibility & rollback:** SQLite schema stays at v7. Roll back by restoring `release/0.17.0` and lockfile.

## 0.17.0

- **ST01 (`211`/`212`):** Added `StoriesGetStatsRequest`/`Response`, `StoriesGetDetailedStatsRequest`/`Response` (`t1h.java:228`, `t1h.java:277`), `StoriesApi::get_stats`, and `StoriesApi::get_detailed_stats`.
- **ST02 (`219`):** Added `StoriesHistoryRequest` (defaults `count = 30`, no unconfirmed `owner` field, `t1h.java:175`) and `StoriesApi::history`.
- **ST03 (`217`):** Added `StoriesEditRequest` (distinguishing omitted `blacklist_ids: None` from `Some(vec![])`, `t1h.java:247`) and `StoriesApi::edit_settings`.
- **SET01 (`30`/`150`):** Added `AssetsSyncRequest`/`Response` (`i2e.java:230`), `NotifAssetsUpdate` (`yqd.java:37`), `SessionEvent::AssetsUpdated`, `Update::AssetsUpdated`, and `StickersApi::sync`.
- **SET02 (`29`, `259`–`261`):** Added `AssetsAddRequest`, `AssetsRemoveRequest`, `AssetsMoveRequest`, `AssetsListModifyRequest`, `AssetsModifyResponse` (`i2e.java:170`, `i2e.java:205`, `y60.java:35`, `w60.java:32`), and `StickersApi::{add_asset, remove_assets, move_asset, modify_asset_list}`.
- **Compatibility & rollback:** SQLite schema stays at v7. Roll back by restoring `release/0.16.0` and lockfile.

## 0.16.0

- **POLL01 (`305`):** Added `VotersListByAnswerRequest` (`m4g.java:12`), `PollVoter` (`fyf.java`, `inp.java`), `VotersListByAnswerResponse` (`u01.java:877`), and `PollsApi::voters_by_answer` (no participant persistence).
- **POLL02:** Poll creation/closing serializer remains deferred until confirmed from a verified capture; no write fields were invented.
- **LINK01 (`70`):** Added `MsgSharePreviewRequest` / `MsgSharePreviewResponse` (`ys5.java:83`, `q9d.java:129`, `r9d.java:4`) and `MessagesApi::share_preview` (explicit request only, non-mutating).
- **REACT01 (`257`):** Added `ChatReactionsSettings` (`db4.java:6`), `ChatReactionsSettingsSetRequest`/`Response` (`dg4.java:169`, `cg4.java:4`), and `ChatsApi::set_reactions_settings`. Read opcode `258` (`REACTIONS_SETTINGS_GET_BY_CHAT_ID`) remains unmodeled pending caller confirmation.
- **MOD01 (`92`/`94`):** Added `MsgDeleteRangeRequest`/`Response` (`d7d.java:107`, `e7d.java:7`), `MsgDeleteUserRequest` (`q55.java:155`), `MessagesApi::delete_range` (updates cache/SQLite only after server confirmation), and `MessagesApi::delete_user_messages`.
- **MOD02 (`161`):** Added `ComplainType` (`ld5.java:19`) and `ComplainRequest` (`hr3.java:294`) model with MsgPack tests only (no auto-retry RPC exposed until reason source is confirmed).
- **Compatibility & rollback:** SQLite schema stays at v7. Roll back by restoring `release/0.15.0` and lockfile.

## 0.15.0

- **PIN01 (`240`/`241`):** Added `ChatIdRef` (`hv3.java`), `PinnedMessagesState` (`lpf.java`), `GetPinnedMessageStatesRequest`/`Response`, `PinnedMessagesGetRequest`/`Response`, `ChatsApi::get_pinned_states`, and `ChatsApi::get_pinned_messages`.
- **PIN02 (`243`):** Added `PinnedMessagesStateEnvelope`, `SessionEvent::PinnedMessagesUpdated`, `Update::PinnedMessagesUpdated { state, needs_resync }`, idempotent duplicate/stale suppression and gap detection in `ClientCache::apply_pinned_state`, and additive SQLite schema **v7** (`pinned_message_states` table + hydrate on reopen).
- **PIN03 (`242`/`86`):** Verified `PinnedAction` codes from `qof.java` (`Pinned = 0`, `Unpinned = 1`, `UnpinnedAll = 2`). Added `PinnedMessageUpdateV2Request` (retaining legacy `PinnedMessageUpdateRequest`), `ChatsApi::update_pinned_messages` (preserving prior state on permission error), `ChatPinSetVisibilityRequest`, and `ChatsApi::set_pin_visibility`.
- **THREAD01 (`75`):** Added `ChatSubscribeRequest`, `ChatsApi::subscribe`, `ChatsApi::restore_active_subscriptions`, isolated `(chat_id, post_id)` tracking in `ClientCache::active_subscriptions`, and cleanup on `SessionsApi::logout()`.
- **THREAD02 (`91`):** Added `GetCommentsUpdatesRequest`, `CommentsInfo` (`wbc.java`), `CommentInfoUpdate` (`lap.java`), `GetCommentsUpdatesResponse`, and `ChatsApi::get_comments_updates` (rejects empty `post_ids`, keeps comment counters isolated from main-chat unread counters).
- **Compatibility & rollback:** SQLite schema v7 is additive (`CREATE TABLE IF NOT EXISTS`). Roll back by restoring the previous SDK revision and lockfile.

## 0.14.0

- **Q01 (`mock_client` feature matrix & CI):** Gated `JsonFileStore` import and `json_file_store_writes_atomically_without_tmp_leftovers` behind `#[cfg(feature = "json-store")]` in `crates/max-client/tests/mock_client.rs`, and added the 3-mode matrix (`--no-default-features`, `--no-default-features --features sqlite`, default) to `.github/workflows/ci.yml`.
- **EV01 (`NOTIF_MSG_DELETE_RANGE = 140`):** Added `NotifMsgDeleteRange` (`max-proto`, `dtd.java:18`), `SessionEvent::IncomingMessagesDeletedRange`, `Update::MessagesDeletedRange`, `ClientCache::deleted_ranges` anti-resurrection and both standard/preserve handlers (ignoring `post_id != 0` comment threads so main-chat previews are isolated), and additive SQLite schema **v6** (`deleted_message_ranges` table with FTS5 sync and reopen recovery).
- **CHAT01 (`CHATS_LIST = 53`):** Added `ChatsListRequest` / `ChatsListResponse` (`rl4.java:63`, `am4.java:7`) and `ChatsApi::list_page` / `list_all_deduped` with chat-ID deduplication and loop termination on `marker == 0` or repeated markers.
- **MEDIA01 (`CHAT_MEDIA = 51`):** Added `ChatMediaRequest` / `ChatMediaResponse` (`hr3.java:435`, `jz3.java:7`) and `ChatsApi::get_media` without mutating cached chat history.
- **EV02 (`NOTIF_ATTACH = 136`):** Added `NotifAttach` (`zqd.java:36`), `SessionEvent::AttachUpdated`, and `Update::AttachUpdated`.
- **CHAT02 (`CHAT_CHECK_LINK = 56`):** Added `ChatCheckLinkType` / `ChatCheckLinkRequest` (`wu4.java:39`, `lza.java:6`) and `ChatsApi::check_link` without joining.
- **BM-09:** Documented separation between legacy standalone `b17`–`b20` binaries and unified `bench_suite` (`B17`–`B20`) in `benchmarks/README.md`.
- **Compatibility & rollback:** SQLite schema v6 is additive (`CREATE TABLE IF NOT EXISTS`). To roll back, restore the previous SDK revision and lockfile.

## 0.13.0

- **0.12.0 (calls & stories, bundled in 0.13.0):**
  - Added idempotent SQLite schema **v5** migration creating the `call_history` table (`conversation_id` primary key) and `idx_call_history_time` / `idx_edit_history_msg_id` indexes; added `CallLifecycleState` and `is_terminal_call_state` (exported from `max-client`) so terminal call states cannot be overwritten by non-terminal events.
  - Added `mock_client::calls_stories` tests covering repeated call-history deduplication and duration persistence, single terminal signaling state on incoming/reject/simultaneous hangup, call media-engine cleanup on RPC error, and stories view/react/unreact/delete independently of calls.
- **0.13.0 (SDK stabilization & benchmarks):**
  - Added `mock_client::stabilization` tests covering `ResourceProfile` bounds (`128`/`512`/`2048`) without evicting pending outbox, `JsonFileStore` legacy load & corrupt-JSON safety, SQLite v1→v5 migration recovery preserving IDs and outbox, and accelerated soak deduplication / bounded memory.
  - Replaced standalone `b17`–`b20` binaries with unified ordered benchmark suite `benchmarks/harness/src/bin/bench_suite.rs` (`B01`–`B30`) and updated `benchmarks/README.md` and `benchmarks/history/runs.jsonl`.
  - Added runnable examples `login`, `list_chats`, `commands_bot`, and `concurrent_bot`, and updated `README.md`, `docs/README.md`, `docs/cookbook.md`, `docs/architecture.md`, and `docs/protocol.md`.
  - Added roadmap milestone pages `0.14.0`–`0.34.0` (EN/RU) and updated `ROADMAP.md` / `ROADMAP.ru.md` and `docs/roadmap/1.0.0.{md,ru.md}`.
- **Known limitations:** Live 72-hour soak testing and two-device WebRTC audio/video verification remain unverified manual checks. `mock_client --no-default-features` still requires gating `JsonFileStore` imports behind `json-store` (`Q01`, tracked in `0.14.0`). SQLite schema v5 is additive (`CREATE TABLE IF NOT EXISTS` / `CREATE INDEX IF NOT EXISTS`). To roll back, restore the previous SDK revision and lockfile.

## 0.11.0

- **P01:** Verified `sessions().list()`, `terminate_others()` (current session remains alive; closed sessions do not reappear), and `approve_qr()` (expired QR returns explicit `ClientError::Api`).
- **P02:** Verified no automatic `MSG_TYPING` or `CHAT_MARK` frames are emitted on incoming `NOTIF_MESSAGE`; explicit calls emit the corresponding RPCs. Documented in `ClientConfig` (no unapproved config flags added).
- **P03:** Verified three edit versions in `message_edit_history`, preview, and `search_messages_fts` across standard deletion (removed from FTS/history/reopen) and preservation mode (`deleted_remotely_at` preserved and returned in FTS hits).
- **P04:** Re-verified early security fix from `0.9.0` (`username` redacted in `Debug`, raw proxy URLs removed from `from_url` errors, raw `status_line` removed from HTTP CONNECT errors, canary tests covering `Display`, `Debug`, and captured `tracing` events).
- **P05:** Fixed `flush_due_outbox` `Ok(resp)` branch to re-check `shutting_down` and `session_epoch != flush_epoch` before mutating SQLite/cache or broadcasting `Update::OutboxConfirmed`. Blocked flushing when `active_account == 0` (unknown logged-in user) while preserving compatibility with legacy `enqueue_outbox()` rows (`account_id = 0`) used by `sqlite_store_hydrates_cache_and_flushes_outbox_on_login`. `SessionsApi::logout()` now advances `session_epoch` only on successful RPC response.
- **P06:** Verified `PROFILE_DELETE (199)` and `PROFILE_DELETE_TIME (200)` offline without inventing payloads or calling live accounts. Verified Windows SQLite handle release (`pool().close().await`) and separate-account DB isolation. Documented that WAL size alone does not prove physical erasure.
- **B20:** Added standalone synthetic benchmark `benchmarks/harness/src/bin/b20.rs` covering BM-08 canary isolation on 100/1000 outbox items (with negative self-check) and 10k edit-history revisions.
- Public signatures, Cargo features, dependencies, and SQLite schema v4 are unchanged. To roll back, restore the previous SDK revision and lockfile.

## 0.10.0

- **L01:** Verified incoming event deduplication (no double unread increment on duplicate `NotifMessage` without explicit `unread`) and 6-second `TypingEntry` TTL pruning.
- **L02:** Enforced monotonic read-mark positions and isolated foreign `user_id` read marks in both `ClientCache` (`apply_chat_marked_read`, `apply_read_mark`) and `SqliteStore` (`update_chat_read_mark`, `update_chat_read_mark_for_account` inside a transaction). Clamped negative `unread` values to `0` while still allowing unread updates at an equal mark.
- **L03:** Added atomic `reconnect_pending` + `tokio::sync::Notify` wakeup so `reconnect()`/`reconnect_now()` never drops signals when the bounded command queue is full; avoided panicking on empty `reconnect_backoff`; ensured `shutdown()` wins races against `reconnect_now()`; flushed the SQLite writer on backoff exit.
- **L04:** Documented unmodeled notification-setting opcodes (`CONFIG (22)`, `CHAT_PERSONAL_CONFIG (61)`, `NOTIF_CONFIG (134)`) without inventing fields.
- **L05–L06:** Documented that background OS push delivery while the process is stopped is not implemented. Verified real `broadcast::Receiver::Lagged` on a paused subscriber at `ResourceProfile::Compact` capacity (`128`) while a fast subscriber receives all `256` `NotifTyping` frames without loss, followed by `reconcile_after_lag`.
- **B19:** Added standalone synthetic benchmark `benchmarks/harness/src/bin/b19.rs` covering 100/1000 descending `NotifMark` events, typing burst TTL pruning, and broadcast lag detection.
- Public signatures, Cargo features, dependencies, and SQLite schema v4 are unchanged. To roll back, restore the previous SDK revision and lockfile.

## 0.9.0

- **P04 (early security fix):** Redacted proxy `username` in `fmt::Debug for ProxyConfig` (previously exposed via `debug!(proxy = ?proxy)`), removed raw proxy URLs from `ProxyConfig::from_url` errors, and avoided echoing raw `status_line` headers in HTTP CONNECT errors. Added canary tests covering `Display`, `Debug`, and captured `tracing` events.
- **G01:** Clearing a deleted/tombstoned message now also clears `chat.pinned_message` in both `ClientCache` and `SqliteStore` (in the same transaction as `delete_messages` and on stale `upsert_chat`). Documented unmodeled pinned-message opcodes (`240`–`243`) without inventing enum values.
- **G02:** Verified `members` pagination (`marker`, `count`, `query`, `member_type`) and ensured permission denials return `Err(ClientError::Api(_))` without wiping cached chat metadata.
- **G03:** `ChatsApi::leave` now removes the chat from `ClientCache` and SQLite `chats` (keeping message history separate) and marks `left_chat:<id>` in `sync_markers` so stale snapshots cannot resurrect membership across DB reopen until an explicit `join_by_link`.
- **G04:** `add_members`, `remove_members`, `join_by_link`, `set_title`, and `create_link` now persist returned `Some(chat)` snapshots to SQLite (reporting storage errors instead of swallowing them) and never create empty snapshots on `None`.
- **G05:** Verified read-only channel history/mentions and permanent send-failure classification (`OutboxStatus::Failed` without auto-retry storms).
- **G06:** `ChatsApi::clear` and `ChatsApi::delete` now apply confirmed `last_event_time` boundaries to `ClientCache` and SQLite (removing messages with `time <= last_event_time`, updating `last_message`/`pinned_message`, clearing FTS5 via triggers, keeping newer messages and other chats intact, and leaving deletion tombstones).
- **B18:** Added standalone synthetic benchmark `benchmarks/harness/src/bin/b18.rs` covering 100/1000/5000 member page decoding, chat upsert, and pin deletion invariants.
- Public signatures, Cargo features, dependencies, and SQLite schema v4 are unchanged. To roll back, restore the previous SDK revision and lockfile.

## 0.8.0

- **S01** orders equally timed SQLite FTS hits by sequence, message ID, chat ID and local key. Empty local results cannot establish server history coverage.
- **S02** retries unfinished contact lookup batches after errors or cancellation. Removal applies the returned contact without deleting the dialog.
- **S03** prevents older positive presence timestamps from overriding newer ones across sync and notifications. Missing timestamps can clear online state.
- **S04–S05** persist confirmed profile, block and unblock contact snapshots when SQLite is enabled. Responses without a contact require a fresh read. The server remains authoritative for blocked lists.
- **S06** adds MessagePack compatibility tests and [documents unmodeled operations and avatar limitations](docs/roadmap/0.8.0.md). [B17](benchmarks/README.md) exercises synthetic search and contact workloads.
- Public signatures, features, dependencies and schema v4 are unchanged. To roll back, restore the previous SDK revision and its lockfile. No database downgrade is needed.

## 0.7.0

- **V01 (voice validation):** Added and exported `validate_voice_input`, rejecting empty audio bytes, non-positive `duration_ms`, and invalid waveform lengths (`0` or `> 128`) before any RPC/HTTP upload inside `MediaApi::send_voice`.
- **V02 & V03 (FFmpeg hardening):** Replaced colliding temp directory names with unique atomic+timestamp+PID `TempDirGuard` (`Drop` cleanup on all paths), switched temp I/O to `tokio::fs`, added `.kill_on_drop(true)` on every `ffmpeg` child process, rejected empty/corrupt inputs and zero-duration voice decodes without masking, and eliminated all `let _ =` discards in `media.rs`.
- **V04 (stickers & Lottie):** Capped `.tgs` / Lottie JSON decompression and downloads at 4 MiB (preventing gzip-bomb OOM), validated JSON object root, and verified healthy stickers remain readable alongside missing/corrupt entries.
- **V05 (polls):** Reconciled `PollsApi::vote` and `PollsApi::updates` messages through `ClientCache::upsert_message` with monotonic `update_time` ordering so out-of-order/repeated events never roll back poll state and server rejections preserve cached state.
- **V06 (transcribe):** Added `TranscriptionEntry`, `ClientCache::apply_transcription`, and `ClientCache::transcription` keyed strictly by `(chat_id, message_id, media_id)` across both `MessagesApi::transcribe` and `NOTIF_TRANSCRIPTION`, preventing late `Processing`/`Failed`/`MediaNotReady` events from overwriting settled `Success` results or cross-contaminating IDs.
- **V07 (matrix verification):** Verified full `media` / `media-encode` / non-SQLite / `sqlite,media,media-encode,proxy,e2ee` build and test matrix (no SQLite schema migration required).

## 0.6.0

- **F01 (`SDK-06`, streaming transfers):** Enabled `reqwest/stream` and `tokio/fs`; added `TransferLimits`, `TransferProgress`, `download_url_to_writer`, `download_url_to_writer_with_controls`, and `upload_{file,photo,video}_from_path` with bounded memory and explicit per-transfer size limits while preserving backward-compatible byte APIs.
- **F02 (photo atomicity):** Rejected empty uploads before any RPC/HTTP call and verified HTTP 500 / missing-token failures never invoke `MSG_SEND` or pollute cache, while valid photo+caption uploads match reloaded history.
- **F03 (video qualities & bounded refresh):** Added `select_video_url`, `VideoDownloadTarget`, and `MediaApi::download_video_to_writer` selecting preferred or fallback valid HTTP(S) qualities and refreshing expired URLs (`403`/`404`/`410`) at most once.
- **F04 (`SDK-07`, cancellation & progress):** Verified cancellation at 10%, 50%, and 90% with strictly monotonic non-decreasing progress, immediate socket release, and zero phantom sends.
- **F05 (resumable albums):** Added `AlbumDraft`, `AlbumPhotoItem`, and `MediaApi::upload_and_send_album` caching uploaded attachment tokens on partial failure so retries avoid re-uploads, preserve order/caption, and reuse a stable `cid`.
- **F06 (pooled HTTP client & URL validation):** Shared a configured `reqwest::Client` (connect/read timeouts, limited redirects) on `SharedState` across `media` and `stickers`, and enforced `http://`/`https://` URL validation before requests.

## 0.5.0

- **M01 (reply_to):** Preserved optimistic `REPLY` `MessageLink` even when the source message is deleted or missing from cache (with `message: None`, never inventing text), and retained `link` across cache/SQLite merges.
- **M02 (cross-chat forward):** Populated optimistic `FORWARD` `MessageLink` targeting the destination chat and verified attachment order/type preservation across history reloads.
- **M03 (out-of-order edits & reactions):** Fixed `ClientCache::apply_message_edited` so stale out-of-order edits cannot roll back `chat.last_message` preview; verified edit history and reaction add/update/cancel persistence outside the cache window across SQLite disk reopen.
- **M04 (elements & Unicode):** Documented UTF-16 code unit offsets on `MessageElement` and added round-trip/tolerance tests covering emoji surrogate pairs, ZWJ sequences, combining marks, links, mentions, and unknown element types without losing text.
- **M05 (silent, schedule_at, ACK loss):** Verified silent send flags, scheduled ACK-loss non-duplication and non-pollution of chat history, and documented the unmodeled cancel-scheduled-message limitation.
- **M06 (optimistic elements & attaches):** Preserved `elements` and best-effort parsed `attaches` on optimistic local messages prior to server ACK.

## 0.4.0

- **C01 (unread counters):** Distinguished insert, duplicate, edit, pending reconciliation, and tombstone ignore inside `ClientCache::apply_incoming_message`; clamped read-mark and snapshot unread counts to `>= 0`.
- **C02 (deletion / preview safety):** Blocked tombstoned messages from resurrecting in `chat.last_message` / history in both `ClientCache` and `SqliteStore` (transactional preview rollback in `delete_messages`, tombstone checks in `upsert_chat` and `hydrate_cache`).
- **C03 (chat snapshots & sorting):** Deduplicated `ChatsApi::info` IDs and verified login/reconnect snapshot uniqueness, confirmed counters, `SearchLimits::global_count`, and deterministic tie-breaking on equal timestamps.
- **C04 (reconcile error propagation):** `MaxClient::reconcile_after_lag` now retries retryable (`not.ready`) folder/chat-info requests once, emits `Update::Error` on failures, and returns `Err` on partial/total failures instead of a false `Ok(())`.
- **C05 (50-message page boundary safety):** Added `select_settled_missing_ids` so empty pages, full pages with equal timestamps (e.g., 51 IDs), and the lower timestamp boundary of potentially truncated pages never trigger false deletions.
- **C06 (folders persistence & sync guards):** Persisted `list`, `update`, `reorder`, and `delete` to `SqliteStore` inside a single transaction, deduplicated `folders_order`, ignored empty responses with unchanged `folder_sync`, and left existing order untouched on RPC rejection.
- **C07 (pin & archive audit):** Persisted `ChatsApi::pin_message` updates to SQLite and documented confirmed vs unconfirmed protocol ops (`CHAT_UPDATE` pin confirmed; `PINNED_MESSAGE_UPDATE` actions, chat archive, and chat pin remain unmodeled limitations).
- **C08 (read mark persistence & shutdown flush):** Persisted `MessagesApi::mark_read` to SQLite, waited for `DbWriteOp::LoggedIn` snapshot commit before completing initial login writes (eliminating a startup clobber race), and drained the background SQLite writer on actor shutdown.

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
