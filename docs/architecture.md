# Архитектура `max-rust`

`max-rust` (`0.100.0`) — модульный Rust SDK для нативного мобильного протокола MAX (`26.46.1`, `buildNumber = 6968`, `ver = 10`).

> [!NOTE]
> `max-rust` — независимая неофициальная разработка. Проект и его авторы **никак не связаны и не аффилированы с VK, MAX** или ООО «Коммуникационная платформа». Подробнее — в [README.md](./README.md).

---

## 1. Структура Workspace

Workspace разделён на 5 крейтов так, чтобы вы могли взять как готовый высокоуровневый SDK (`max-client`), так и чистое протокольное или `sans-I/O` ядро (`max-proto`, `max-core`) без привязки к `tokio` и сети.

```mermaid
flowchart LR
    proto["max-proto\n(фрейминг, MsgPack, 192 опкода, payload'ы)"]
    integrity["max-integrity\n(96B attestation + APK парсер)"]
    core["max-core\n(sans-I/O MobileSession, state machine)"]
    transport["max-transport-native\n(TCP+TLS, Минцифры CA, SOCKS5/HTTP proxy)"]
    client["max-client\n(async MaxClient, RPC, Cache, SQLite, Media, E2EE, Calls)"]

    proto --> core
    integrity --> core
    proto --> transport
    core --> client
    transport --> client
```

| Крейт | Назначение | Ключевые модули и типы |
| :--- | :--- | :--- |
| **`max-proto`** | Проволочный формат, сериализация и все типы протокола | `frame.rs` (`Packet`, `PacketHeader`, `PacketCmd`), `opcode.rs` (`Opcode`), `payload/{auth,session,error,messaging,social,social_ext,types}.rs`, `DevicePreset`, `OutgoingAttach` |
| **`max-integrity`** | Аттестация `CallsSdkInitializer.initializeSessionSeed` | `lib.rs` (встроенные константы от `26.43.0` до `26.45.0`, `IntegrityBaseline`), `apk.rs` (фича `apk` по умолчанию: чтение APK Signing Block v2/v3 и `.dex`/`.so`) |
| **`max-core`** | Чистое **sans-I/O** ядро протокольной сессии | `session.rs` (`MobileSession`, `SessionAction`, `SessionEvent`, авто-ACK на `NOTIF_MESSAGE`, выбор baseline по `appVersion`), `traits.rs` (`SessionRecord`, `AuthCheckpoint`, `SessionStore`, `MemoryStore`) |
| **`max-transport-native`** | Асинхронный транспорт TCP + TLS и прокси | `tls.rs` (`TcpTlsTransport`, `TrustConfig`, `GenericPacketReader`/`Writer`), `proxy.rs` (`ProxyConfig`: `SOCKS5`, `HTTP CONNECT`) |
| **`max-client`** | Высокоуровневый async SDK (`Clone`-хэндл `MaxClient`) | `api/*` (11 доменных API), `config.rs` (`MaxClientBuilder`, `ClientConfig`, `ResourceProfile`), `runtime.rs` (`ActorRuntime`, `oneshot` RPC, keepalive, lossless reconnect, outbox flush), `cache.rs` (`ClientCache`, `TranscriptionEntry`, `TypingEntry`), `store/{mod,sqlite}.rs` (схема SQLite v4), `transport.rs` (`TransportConnector`), `error.rs` (`ClientError`, `#[non_exhaustive]`), `e2ee.rs`, `update.rs` (`Update`, `#[non_exhaustive]`) |

---

## 2. Поток выполнения внутри `max-client`

`MaxClient` — дешёвый для клонирования (`Clone`) хэндл поверх фонового актора (`ActorRuntime`), который связывает транспорт (`TcpTlsTransport`) и чистую конечную машину (`MobileSession`):

```mermaid
sequenceDiagram
    participant App as Ваш код (MaxClient)
    participant Actor as ActorRuntime (tokio)
    participant Core as MobileSession (sans-I/O)
    participant Net as TcpTlsTransport (TLS/Proxy)

    App->>Actor: client.messages().send(...) [oneshot]
    Actor->>Core: encode / assign seq
    Core-->>Actor: SessionAction::SendPacket(Packet)
    Actor->>Net: LZ4/MsgPack write frame
    Net-->>Actor: Incoming Packet (ResponseOk / NOTIF_*)
    Actor->>Core: on_packet(Packet)
    Core-->>Actor: SessionEvent + авто-ACK (если NOTIF_MESSAGE)
    Actor-->>App: Reply через oneshot или Update в broadcast
```

### Ключевые свойства рантайма

- **Автоматический жизненный цикл соединения:** `SESSION_INIT (6)` → вычисление 96-байтного `initializeSessionSeed` → `LOGIN (19)` или интерактивная авторизация (`connect_for_auth()`). На загрузке сохранённых сессий `26.43.0`, `26.44.0` и `26.44.1` версия мигрируется до `26.45.0` (`build 6960`), если не заданы явные `integrity`, `apk_path` или `user_agent`.
- **Keepalive, таймауты и lossless reconnect:** `connect_timeout = 15s`, `request_timeout = 20s`, `keepalive_interval = 25s`, `reconnect_backoff = [1, 2, 5, 10]s` и опциональный `max_reconnect_attempts`. Методы `reconnect()` / `reconnect_now()` используют атомарный флаг `reconnect_pending` и `tokio::sync::Notify`, поэтому сигнал не теряется при переполнении очереди команд; `shutdown()` выигрывает гонку с `reconnect_now()` и сбрасывает фоновый SQLite writer.
- **Профили ресурсов (`ResourceProfile`):** задают ёмкость подтверждённых сообщений на чат в RAM, очереди команд, in-flight RPC, broadcast-канала и SQLite writer'а — `Compact` (`128`), `Standard` по умолчанию (`512`), `Desktop` (`2048`). При перегрузке очереди команд возвращается `ClientError::Overloaded`; отставшим подписчикам broadcast приходит `Lagged`, после чего следует вызвать `reconcile_after_lag(...)`. Подробнее — в [sdk-0.2.md](./sdk-0.2.md).
- **Толерантный кэш (`ClientCache`) и анти-ресуррекция:** дедуплицирует повторные входящие `NotifMessage` (без двойного инкремента `unread`), очищает `TypingEntry` по TTL (6 с), соблюдает монотонность read-mark и изолирует чужие `user_id`, хранит `TranscriptionEntry` по ключу `(chat_id, message_id, media_id)`, очищает `chat.pinned_message` при удалении закреплённого сообщения, учитывает `last_event_time` при `chats().clear()` / `delete()`, а также маркер `left_chat:<id>` после `chats().leave()`.
- **Приватность (`P02`):** SDK не отправляет автоматически `MSG_TYPING` или `CHAT_MARK` при входящих `NOTIF_MESSAGE` — только обязательные протокольные ACK. Набор текста и отметка прочтения вызываются явно через `messages().typing(...)` и `messages().mark_read(...)`.
- **Безопасность прокси (`P04`):** `ProxyConfig` редактирует `username` в `Debug` и не включает сырые URL или заголовки `status_line` в ошибки `from_url` / HTTP CONNECT.
- **HTTP-клиент для медиа и стикеров:** общий pooled `reqwest::Client` на `SharedState` с таймаутами, ограниченными редиректами и валидацией `http://`/`https://` URL.
- **SQLite-персистентность (`SqliteStore`, схема v4):** при включённой фиче `sqlite` хранит таблицы `schema_migrations`, `session_state`, `chats`, `messages`, `contacts`, `folders`, `sync_markers`, `outbox_queue` (`Pending` / `Sending` / `Uncertain` / `Failed`, `account_id`, `session_epoch`), `e2ee_identity`, `e2ee_keys`, `message_edit_history`, `integrity_baselines`, `message_ranges`, `deleted_messages` (anti-delete tombstones, включая режим `preserve_deleted_messages = true`) и виртуальную таблицу полнотекстового поиска `messages_fts` (FTS5). При отправке `flush_due_outbox` проверяет `shutting_down`, `session_epoch` и `active_account`; `sessions().logout()` увеличивает `session_epoch` только при успешном ответе сервера.

---

## 3. Cargo Features

### Фичи `crates/max-client/Cargo.toml`

| Фича | По умолчанию | Что включает |
| :--- | :---: | :--- |
| `json-store` | Да | Атомарное файловое хранилище сессии `JsonFileStore` |
| `media` | Нет | Streaming HTTP-загрузка и скачивание медиа через `reqwest` (`rustls-tls`, `multipart`, `stream`), `TransferLimits`, `TransferProgress`, `AlbumDraft`, `UploadRetryPolicy`, `VideoDownloadTarget` |
| `media-encode` | Нет | Транскодирование голосовых (Opus/Ogg) и видеокружков (`384x384` MP4) через `ffmpeg` (`tokio/process`, `TempDirGuard`, `kill_on_drop(true)`) |
| `proxy` | Нет | Поддержка `ProxyConfig` (`socks5://`, `http://`) в `MaxClientBuilder` |
| `sqlite` | Нет | Локальная база данных `SqliteStore` (схема v4: сессия, кэш, FTS5, история правок, tombstones, `outbox_queue`, `integrity_baselines`, ключи E2EE) |
| `webrtc` | Нет | Интеграция `WebRtcCallSession` (`CallMediaEngine`) для звонков |
| `e2ee` | Нет | Клиентское сквозное шифрование `E2eeManager` (`X25519` + `HKDF-SHA256` + `ChaCha20-Poly1305`) |
| `full` | Нет | Мета-фича: включает `json-store`, `media`, `media-encode`, `proxy`, `sqlite`, `webrtc`, `e2ee` |

> `crates/max-integrity` имеет фичу `apk` (включена по умолчанию); `max-core` подключает её с `default-features = false`, сохраняя чистый `sans-I/O` без файловой системы и `zip`.

---

## 4. Доменные API на `MaxClient`

Все методы доменных модулей доступны прямо через `client.<domain>()`. Практические примеры кода вынесены в [cookbook.md](./cookbook.md).

- **`client.auth()`** — `request_code`, `verify_code` (`AuthOutcome`), `verify_password` (2FA), `confirm_registration`, `login`, `create_two_fa_track`, `two_fa_details`, `set_two_fa`, `checkpoint`, `has_login_token`, `device_id`.
- **`client.messages()`** — `send` (`SendMessageBuilder`: текст, `reply_to`, `forward`, `elements` с UTF-16 смещениями, `attach`/`attaches`/`typed_attaches`, `silent`, `schedule_at`/`delayed`, `contact`, авто-`cid`), `retry_outbox`, `history`, `edit`, `edit_request`, `delete`, `mark_read`, `typing`, `search`, `get_reactions`, `react`, `cancel_reaction`, `detailed_reactions`, `get_by_ids`, `send_callback`, `transcribe`.
- **`client.chats()`** — `info`, `members`, `add_members`, `remove_members`, `join_by_link`, `leave`, `set_title`, `pin_message`, `clear`, `delete`, `search`, `search_public`, `search_public_section` (`SearchLimits`), `list_links`, `create_link`, `delete_link`, `link_info`.
- **`client.contacts()`** — `sync` (`LOGIN2`), `get` (авто-чанкинг по 50 ID с сохранением незавершённых батчей при ошибке/отмене), `resolve_missing_from_cache`, `find_by_phone`, `add`, `remove`, `block`, `unblock`, `blocked_list`, `presence`.
- **`client.folders()`** — `list`, `get_by_ids`, `update`, `reorder`, `delete`.
- **`client.polls()`** — `vote`, `updates`.
- **`client.sessions()`** — `list`, `terminate_others`, `approve_qr`, `logout`, `update_profile`.
- **`client.media()`** — протокольный сигналинг (`request_photo_upload`, `request_file_upload`, `request_video_upload`, `file_download_url`, `video_urls`, `audio_url`), настройка повторов (`with_upload_retry`), утилиты (`compute_wave`, `compute_thumbhash_preview`, `select_video_url`, `validate_voice_input`) + HTTP/streaming/транскодинг (`upload_photo_bytes`, `upload_file_bytes`, `upload_video_bytes`, `upload_photo_from_path`, `upload_file_from_path`, `upload_video_from_path`, `upload_and_send_photo`, `upload_and_send_album`, `upload_and_send_file`, `send_voice`, `send_video_circle`, `send_encoded_voice`, `send_encoded_video_circle`, `download_url_to_bytes`, `download_url_to_writer`, `download_url_to_writer_with_controls`, `download_video_to_writer`, `encode_voice_opus`, `encode_video_circle_mp4`).
- **`client.stickers()`** — `suggest`, `create`, `request_upload`, `assets`, `sets_by_ids`, `upload_bytes`, `download_lottie` (`decode_lottie_bytes`, лимит распаковки 4 MiB).
- **`client.stories()`** — `list`, `list_by_owner`, `get_by_ids`, `get_by_owners`, `get_for_owner`, `send`, `send_batch`, `react`, `react_for_owner`, `mark_viewed`, `mark_viewed_for_owner`, `delete`.
- **`client.calls()`** — `start`, `start_active`, `join`, `hangup`, `members`, `create_join_link`, `history`, `start_with_engine`, `join_with_engine`.
- **Управление, низкоуровневое и реактивное ядро:**
  - `client.connection_state()`, `client.session_record()`, `client.session_epoch()`, `client.host()`, `client.ping(...)`, `client.reconnect()`, `client.reconnect_now()`, `client.reconcile_after_lag(...)`, `client.shutdown()`.
  - `client.raw_rpc::<Req, Resp>(opcode, &body)` — типобезопасный вызов любого из 192 опкодов.
  - `client.subscribe()` — broadcast-поток `Update` (`#[non_exhaustive]`: `ConnectionState`, `LoggedIn`, `NewMessage`, `MessageEdited`, `MessagesDeleted`, `Typing`, `ReadMark`, `ChatUpdated`, `Presence`, `ReactionsChanged`, `YouReacted`, `FoldersUpdated`, `ProfileUpdated`, `StoriesUpdated`, `IncomingCall`, `CallHistoryUpdated`, `CallbackAnswer`, `DelayedMessageUpdated`, `TranscriptionUpdated`, `OutboxConfirmed`, `OutboxFailed`, `SessionExpired`, `StorageError`, `Error`).
  - `client.cache()` — `Arc<RwLock<ClientCache>>`.
  - `client.sqlite()` — `Option<&SqliteStore>` (при фиче `sqlite`).

---

## 5. Приложения

[MaxCLI](https://github.com/MaxRust-Labs/max-cli) и [MaxGram](https://github.com/MaxRust-Labs/max-android) подключают SDK как внешнюю зависимость. Мост UniFFI находится в [репозитории Android](https://github.com/MaxRust-Labs/max-android/tree/main/rust/max-android-ffi).

## 6. Обновление под новые версии APK

При выходе новой версии Android APK:

1. Декомпилировать APK и проверить `AndroidManifest.xml` (`versionName`, `versionCode`), таблицу опкодов (аналог `pwe.java`), классы `SESSION_INIT`/`LOGIN`/`CallsSdkInitializer` и `libmax.so`.
2. Вычислить хэши `sigHash`, `dexMeta` и `soMeta` (для 4 ABI) — это автоматически сверяется тестом `max_apk_live_hashes_match_builtin_constants_if_present` в [apk.rs](../crates/max-integrity/src/apk.rs).
3. Добавить константы и `for_max_XX_YY_Z` в [max-integrity/src/lib.rs](../crates/max-integrity/src/lib.rs), обновить `for_app_version`, `latest_*`, а также `MAX_APP_VERSION` / `MAX_BUILD_NUMBER` в [max-proto/src/payload/session.rs](../crates/max-proto/src/payload/session.rs) и логику автообновления сохранённых сессий в [max-client/src/config.rs](../crates/max-client/src/config.rs).
4. При появлении новых опкодов или полей обновить [opcode.rs](../crates/max-proto/src/opcode.rs) и структуры в `crates/max-proto/src/payload/`.
5. Прогнать полную проверку:
   ```bash
   python scripts/verify.py --quick
   python scripts/verify.py --full
   python scripts/verify.py --no-sqlite
   ```
