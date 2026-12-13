# Архитектура `max-rust`

`max-rust` — модульный Rust SDK и CLI/TUI-клиент для нативного мобильного протокола MAX (`26.44.0`, `buildNumber = 6948`, `ver = 10`).

> [!NOTE]
> `max-rust` — независимая неофициальная разработка. Проект и его авторы **никак не связаны и не аффилированы с VK, MAX** или ООО «Коммуникационная платформа». Подробнее — в [README.md](./README.md).

---

## 1. Структура Workspace

Workspace разделён на 7 сфокусированных крейтов так, чтобы вы могли взять как готовый высокоуровневый SDK (`max-client`), так и чистое протокольное или `sans-I/O` ядро (`max-proto`, `max-core`) без привязки к `tokio` и сети.

```mermaid
flowchart LR
    proto["max-proto\n(фрейминг, MsgPack, 192 опкода, payload'ы)"]
    integrity["max-integrity\n(96B attestation + APK парсер)"]
    core["max-core\n(sans-I/O MobileSession, state machine)"]
    transport["max-transport-native\n(TCP+TLS, Минцифры CA, SOCKS5/HTTP proxy)"]
    client["max-client\n(async MaxClient, RPC, Cache, SQLite, Media, E2EE, Calls)"]
    cli["max-cli\n(CLI-команды + Ratatui TUI)"]

    proto --> core
    integrity --> core
    proto --> transport
    core --> client
    transport --> client
    client --> cli
```

| Крейт | Назначение | Ключевые модули и типы |
| :--- | :--- | :--- |
| **`max-proto`** | Проволочный формат, сериализация и все типы протокола | `frame.rs` (`Packet`, `PacketHeader`, `PacketCmd`), `opcode.rs` (`Opcode`), `payload/{auth,session,error,messaging,social,social_ext,types}.rs`, `DevicePreset`, `OutgoingAttach` |
| **`max-integrity`** | Аттестация `CallsSdkInitializer.initializeSessionSeed` | `lib.rs` (встроенные константы `26.43.0` и `26.44.0`, `IntegrityBaseline`), `apk.rs` (фича `apk` по умолчанию: чтение APK Signing Block v2/v3 и `.dex`/`.so`) |
| **`max-core`** | Чистое **sans-I/O** ядро протокольной сессии | `session.rs` (`MobileSession`, `SessionAction`, `SessionEvent`, авто-ACK на `NOTIF_MESSAGE`, выбор baseline по `appVersion`), `traits.rs` (`SessionRecord`, `AuthCheckpoint`, `SessionStore`, `MemoryStore`) |
| **`max-transport-native`** | Асинхронный транспорт TCP + TLS и прокси | `tls.rs` (`TcpTlsTransport`, `TrustConfig`, `GenericPacketReader`/`Writer`), `proxy.rs` (`ProxyConfig`: `SOCKS5`, `HTTP CONNECT`) |
| **`max-client`** | Высокоуровневый async SDK (`Clone`-хэндл `MaxClient`) | `api/*`, `config.rs` (`MaxClientBuilder`), `runtime.rs` (`ActorRuntime`, `oneshot` RPC, keepalive, авто-реконнект), `cache.rs` (`ClientCache`), `store/{mod,sqlite}.rs`, `e2ee.rs`, `update.rs` (`Update`) |
| **`max-cli`** | Консольный клиент и терминальный мессенджер | `main.rs` (27 подкоманд), `state.rs`, `tui/*` (Ratatui TUI) |
| **`max-android-ffi`** | UniFFI-мост для нативного Android-приложения | `bridge.rs`, `dto.rs`, `lib.rs`, `uniffi-bindgen` |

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

- **Автоматический жизненный цикл соединения:** `SESSION_INIT (6)` → вычисление 96-байтного `initializeSessionSeed` → `LOGIN (19)` или интерактивная авторизация (`connect_for_auth()`).
- **Keepalive & Auto-Reconnect:** периодический `PING (1)` (`keepalive_interval = 25s` по умолчанию), переподключение с настраиваемым `reconnect_backoff` и перебором `fallback_endpoints`.
- **Толерантный кэш (`ClientCache`):** автоматически обновляется на `LOGIN`, `history`, `send`, `edit`, `delete`, `mark_read`, `react`, `contacts`, а также на всех входящих `NOTIF_*`.
- **SQLite-персистентность (`SqliteStore`):** при включённой фиче `sqlite` хранит сессию, историю сообщений с пагинацией, чаты, контакты, папки, маркеры синхронизации, очередь исходящих (`OutboxItem`) и E2EE-ключи.

---

## 3. Cargo Features

### Фичи `crates/max-client/Cargo.toml`

| Фича | По умолчанию | Что включает |
| :--- | :---: | :--- |
| `json-store` | Да | Атомарное файловое хранилище сессии `JsonFileStore` |
| `media` | Нет | HTTP-загрузка и скачивание медиа через `reqwest` (`rustls-tls`) |
| `media-encode` | Нет | Транскодирование голосовых (Opus/Ogg) и видеокружков (`384x384` MP4) через `ffmpeg` |
| `proxy` | Нет | Поддержка `ProxyConfig` (`socks5://`, `http://`) в `MaxClientBuilder` |
| `sqlite` | Нет | Локальная база данных `SqliteStore` (сессия, кэш чатов/сообщений, outbox, ключи E2EE) |
| `webrtc` | Нет | Интеграция `WebRtcCallSession` (`CallMediaEngine`) для звонков |
| `e2ee` | Нет | Клиентское сквозное шифрование `E2eeManager` (`X25519` + `HKDF-SHA256` + `ChaCha20-Poly1305`) |

> `crates/max-cli` включает `sqlite`, `proxy`, `media`, `media-encode` и `e2ee`.
> `crates/max-integrity` имеет фичу `apk` (включена по умолчанию); `max-core` подключает её с `default-features = false`, сохраняя чистый `sans-I/O` без файловой системы и `zip`.

---

## 4. Доменные API на `MaxClient`

Все методы доменных модулей доступны прямо через `client.<domain>()`. Практические примеры кода вынесены в [cookbook.md](./cookbook.md).

- **`client.auth()`** — `request_code`, `verify_code` (`AuthOutcome`), `verify_password` (2FA), `confirm_registration`, `login`, `create_two_fa_track`, `two_fa_details`, `set_two_fa`, `checkpoint`, `has_login_token`, `device_id`.
- **`client.messages()`** — `send` (`SendMessageBuilder`: текст, `reply_to`, `forward`, `elements`, `attaches`/`typed_attaches`, `silent`, `schedule_at`/`delayed`, `contact`, авто-`cid`), `history`, `edit`, `edit_request`, `delete`, `mark_read`, `typing`, `search`, `react`, `cancel_reaction`, `detailed_reactions`, `get_by_ids`, `send_callback`, `transcribe`.
- **`client.chats()`** — `info`, `members`, `add_members`, `remove_members`, `join_by_link`, `leave`, `set_title`, `pin_message`, `clear`, `delete`, `search`, `search_public`, `list_links`, `create_link`, `delete_link`, `link_info`.
- **`client.contacts()`** — `sync` (`LOGIN2`), `get` (авто-чанкинг по 50 ID), `resolve_missing_from_cache`, `find_by_phone`, `add`, `remove`, `block`, `unblock`, `blocked_list`, `presence`.
- **`client.folders()`** — `list`, `get_by_ids`, `update`, `reorder`, `delete`.
- **`client.polls()`** — `vote`, `updates`.
- **`client.sessions()`** — `list`, `terminate_others`, `approve_qr`, `logout`, `update_profile`.
- **`client.media()`** — протокольный сигналинг (`request_photo_upload`, `request_file_upload`, `request_video_upload`, `file_download_url`, `video_urls`, `audio_url`) + HTTP/транскодинг (`upload_photo_bytes`, `upload_file_bytes`, `upload_video_bytes`, `upload_and_send_photo`, `upload_and_send_file`, `send_voice`, `send_video_circle`, `send_encoded_voice`, `send_encoded_video_circle`, `download_url_to_bytes`, `encode_voice_opus`, `encode_video_circle_mp4`).
- **`client.stickers()`** — `suggest`, `create`, `request_upload`, `assets`, `sets_by_ids`, `upload_bytes`, `download_lottie` (`decode_lottie_bytes`).
- **`client.stories()`** — `list`, `list_by_owner`, `get_by_ids`, `send`, `react`, `mark_viewed`, `delete`.
- **`client.calls()`** — `start`, `start_active`, `join`, `hangup`, `members`, `create_join_link`, `history`, `start_with_engine`, `join_with_engine`.
- **Низкоуровневое и реактивное ядро:**
  - `client.raw_rpc::<Req, Resp>(opcode, &body)` — типобезопасный вызов любого из 192 опкодов.
  - `client.subscribe()` — broadcast-поток `Update` (`ConnectionState`, `LoggedIn`, `NewMessage`, `MessageEdited`, `MessagesDeleted`, `Typing`, `ReadMark`, `ChatUpdated`, `Presence`, `ReactionsChanged`, `YouReacted`, `FoldersUpdated`, `ProfileUpdated`, `StoriesUpdated`, `IncomingCall`, `CallHistoryUpdated`, `CallbackAnswer`, `DelayedMessageUpdated`, `TranscriptionUpdated`, `SessionExpired`, `Error`).
  - `client.cache()` — `Arc<RwLock<ClientCache>>`.
  - `client.sqlite()` — `Option<&SqliteStore>` (при фиче `sqlite`).

---

## 5. Команды `max-cli`

- **Сессия и интерфейс:** `probe`, `auth`, `login`, `tui` (`chat`), `sessions`, `sessions-terminate`, `two-fa`.
- **Чаты и сообщения:** `chats`, `history`, `send` (`--silent`, `--schedule`, `--no-notify-sender`), `send-contact`, `search`, `react`, `msg-get`, `send-media`, `transcribe`.
- **Контакты, папки, ссылки:** `whois`, `folders`, `folder-update` (`--include`, `--exclude`, `--filters`, `--options`, `--emoji`), `folder-delete`, `links`, `link-create`, `link-info`.
- **Медиа-сервисы и безопасность:** `stickers`, `stories`, `calls`, `e2ee`.
- **Общие флаги:** `--host`, `--port`, `--session-file`, `--sqlite`, `--apk <PATH>`, `--proxy <URL>`, `--fallback <HOST:PORT>`.

Подробные флаги и горячие клавиши TUI описаны в [cookbook.md](./cookbook.md#8-шпаргалка-по-max-cli-и-горячим-клавишам-tui).

---

## 6. Обновление под новые версии APK

При выходе новой версии Android APK:

1. Декомпилировать APK и проверить `AndroidManifest.xml` (`versionName`, `versionCode`), таблицу опкодов (аналог `pwe.java`), классы `SESSION_INIT`/`LOGIN`/`CallsSdkInitializer` и `libmax.so`.
2. Вычислить хэши `sigHash`, `dexMeta` и `soMeta` (для 4 ABI) — это автоматически сверяется тестом `max_apk_live_hashes_match_builtin_constants_if_present` в [apk.rs](../crates/max-integrity/src/apk.rs).
3. Добавить константы и `for_max_XX_YY_Z` в [max-integrity/src/lib.rs](../crates/max-integrity/src/lib.rs), обновить `for_app_version`, `latest_*`, а также `MAX_APP_VERSION` / `MAX_BUILD_NUMBER` в [max-proto/src/payload/session.rs](../crates/max-proto/src/payload/session.rs) и логику автообновления сохранённых сессий в [max-client/src/config.rs](../crates/max-client/src/config.rs).
4. При появлении новых опкодов или полей обновить [opcode.rs](../crates/max-proto/src/opcode.rs) и структуры в `crates/max-proto/src/payload/`.
5. Прогнать полную проверку:
   ```bash
   cargo test --workspace
   cargo test --workspace --examples
   cargo clippy --workspace --all-targets -- -D warnings
   cargo clippy -p max-client --all-features --all-targets -- -D warnings
   ```
