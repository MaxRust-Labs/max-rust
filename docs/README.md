# `max-rust` — нативный Rust SDK для протокола MAX

[План до 1.0.0](https://github.com/MaxRust-Labs/max-rust/blob/main/ROADMAP.ru.md) · [Milestone](https://github.com/MaxRust-Labs/max-rust/milestone/1) · [Все планы](https://github.com/MaxRust-Labs/.github/blob/main/ROADMAP.ru.md)

Модульный, асинхронный и типобезопасный Rust SDK для нативного бинарного мобильного протокола **MAX** (`26.45.0`, `buildNumber = 6960`, `ver = 10`). [Примеры для MAX 26.45](./max-26.45.md)

Никаких headless-браузеров, WebSocket-обёрток и хрупкого парсинга веба — только прямой `TCP + TLS` бинарный протокол мобильного клиента.

> [!IMPORTANT]
> **Отказ от ответственности и отсутствие аффилиации**
>
> `max-rust` — полностью независимый неофициальный open-source проект, созданный в исследовательских и инженерных целях путём анализа мобильного протокола.
> **Авторы и проект никак не связаны, не аффилированы, не спонсированы и не одобрены компанией VK, командой MAX, ООО «Коммуникационная платформа» или любыми другими связанными структурами.**
> Все товарные знаки и названия продуктов принадлежат их законным владельцам. Используйте библиотеку на свой страх и риск.

---

## Почему `max-rust`?

- **Нативный мобильный протокол из коробки:** сырой `TCP + TLS` (`TLSv1.2`/`1.3`, `TCP_NODELAY`), бинарный 10-байтовый фрейминг (`ver = 10`), сжатие `LZ4` / `Zstd`, сериализация `MessagePack` с корректным кодированием `byte[]` (`bin8`/`bin16`/`bin32`) и толерантной десериализацией смешанных ответов сервера.
- **Проходит антифрод-аттестацию (`max-integrity`):** встроенная реализация `CallsSdkInitializer.initializeSessionSeed` с предвычисленными хэшами для MAX `26.43.0`, `26.44.0`, `26.44.1` и `26.45.0` по всем 4 ABI (`arm64-v8a`, `armeabi-v7a`, `x86_64`, `x86`) и возможностью динамического расчёта прямо из `.apk` (`.apk_integrity(...)`).
- **Готовый транспорт для РФ и сложных сетей (`max-transport-native`):** встроенные корневые сертификаты Минцифры РФ, туннелирование через `SOCKS5` / `HTTP CONNECT`, цепочки `fallback`-эндпоинтов и авто-реконнект с настраиваемым backoff.
- **Эргономичный async SDK (`max-client`):** лёгкий `Clone`-хэндл `MaxClient`, 11 доменных API (`auth`, `messages`, `chats`, `contacts`, `folders`, `polls`, `sessions`, `media`, `stickers`, `stories`, `calls`), broadcast-поток событий `Update`, авто-ACK на `NOTIF_MESSAGE`, keepalive `PING`, in-memory кэш `ClientCache` и прямой `raw_rpc::<Req, Resp>` для любого из **192 опкодов**.
- **Батарейки по желанию (Cargo Features):**
  - `json-store` *(по умолчанию)* — атомарное файловое хранилище сессии `JsonFileStore`;
  - `sqlite` — локальная БД (`sqlx`, схема v4) с кэшем чатов/сообщений, FTS5-поиском, историей правок, anti-delete tombstones, очередью `outbox` с изоляцией по аккаунту/эпохе и хранилищем ключей E2EE;
  - `media` + `media-encode` — streaming HTTP upload/download (`TransferLimits`, `AlbumDraft`, `UploadRetryPolicy`) и hardened-транскодирование голосовых (Opus/Ogg) и видеокружков (`384x384` MP4) через `ffmpeg`;
  - `e2ee` — опциональное клиентское сквозное шифрование поверх сообщений (`X25519` + `HKDF-SHA256` + `ChaCha20-Poly1305`);
  - `webrtc` — подключаемый `WebRtcCallSession` (`CallMediaEngine`) для голосовых/видеозвонков;
  - `proxy` — `SOCKS5` / `HTTP CONNECT` прокси с редактированием учётных данных и URL в `Debug`/ошибках.
  - `full` — мета-фича, включающая все перечисленные опциональные модули `max-client`.
- **Чистое `sans-I/O` ядро (`max-core`):** хотите свой транспорт, WASM или собственный event-loop? Подключайте `max-core` отдельно без Tokio и сети.

---

## Быстрый старт за 60 секунд

Приложения · [MaxCLI](https://github.com/MaxRust-Labs/max-cli) · [MaxGram / UniFFI](https://github.com/MaxRust-Labs/max-android)

### Подключение SDK

В [MaxRust 0.95.0](../CHANGELOG.md) реализованы [единый поиск `UnifiedSearchSession` (`0.86.0`), композер `MessageComposer` (`0.87.0`), матрица прав `CapabilityEvaluator` (`0.88.0`), трекер операций `OperationTracker` (`0.89.0`), аренда владения `SessionLeaseManager` (`0.90.0`), группы аккаунтов `AccountGroup` (`0.91.0`), внешний контракт событий `ExternalEventEnvelope` (`0.92.0`), мост доставки `JournalSinkBridge` (`0.93.0`), мост сообщений `MessageBridgeEngine` (`0.94.0`) и безопасный экспорт архивов `ChatArchiveExporter` (`0.95.0`)](roadmap/0.95.0.ru.md). В примере для `Cargo.toml` закреплён коммит SDK, доступный до публикации тега.

```toml
[dependencies]
max-client = { git = "https://github.com/MaxRust-Labs/max-rust.git", version = "=0.95.0", rev = "936ab45" } # по умолчанию включена фича `json-store`
tokio = { version = "1", features = ["full"] }
```

Минимальный бот в «Избранном» (Saved Messages) с реакцией `👍` и ответом `pong!` на `!ping`:

```rust,no_run
use max_client::{MaxClient, SendMessageBuilder, Update};
use tokio::sync::broadcast::error::RecvError;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Требует готовую сессию, созданную через `--example login` (или `connect_for_auth()`).
    let client = MaxClient::builder()
        .json_store("max.session.json")
        .connect()
        .await?;

    let mut updates = client.subscribe();
    let my_id = client.cache().read().unwrap().my_id;
    println!("Подключено! my_id={my_id}");

    loop {
        let notif = match updates.recv().await {
            Ok(Update::NewMessage(notif)) => notif,
            Ok(Update::SessionExpired) => {
                return Err("Сессия истекла; войдите заново через --example login".into());
            }
            Ok(_) => continue,
            Err(RecvError::Lagged(skipped)) => {
                eprintln!("Пропущено событий: {skipped}; ресинхронизируем кэш...");
                if let Err(err) = client.reconcile_after_lag(None).await {
                    eprintln!("Ошибка reconcile_after_lag: {err}");
                }
                continue;
            }
            Err(RecvError::Closed) => break,
        };

        let is_saved = notif.chat_id == 0
            || notif
                .chat
                .as_ref()
                .map(|c| c.is_saved_messages(my_id))
                .unwrap_or(false);

        if is_saved && notif.message.text.trim() == "!ping" {
            if let Err(err) = client
                .messages()
                .react(notif.chat_id, notif.message.id, "👍")
                .await
            {
                eprintln!("Не удалось поставить реакцию: {err}");
            }
            if let Err(err) = client
                .messages()
                .send(
                    SendMessageBuilder::new(notif.chat_id)
                        .text("pong!")
                        .reply_to(notif.message.id),
                )
                .await
            {
                eprintln!("Не удалось отправить ответ: {err}");
            }
        }
    }

    Ok(())
}
```

> **Первый запуск (создание `max.session.json`)**
> `.connect()` ожидает существующий файл сессии:
> - **Если подключили `max-client` как зависимость (без клонирования репо):** при первом запуске вызывайте `.connect_for_auth()` прямо в своём `main.rs` (готовый SMS/2FA-фрагмент — в [cookbook.md](./cookbook.md#1-подключение-и-интерактивная-авторизация-в-коде)) или получите файл сессии через [MaxCLI](https://github.com/MaxRust-Labs/max-cli).
> - **Если клонировали репозиторий `max-rust`:** выполните `cargo run -p max-client --example login -- max.session.json`.

> Готовые запускаемые примеры (при локально клонированном `max-rust`) в [`crates/max-client/examples`](../crates/max-client/examples):
> - `cargo run -p max-client --example login -- max.session.json` — интерактивный вход по SMS и 2FA
> - `cargo run -p max-client --example list_chats -- max.session.json` — вывод `my_id` и ID чатов из кэша
> - `cargo run -p max-client --example echo_bot -- max.session.json` — реакция `👍` и ответ `pong!` на `!ping` в «Избранном»
> - `cargo run -p max-client --example commands_bot -- max.session.json` — бот с командами `/ping` и `/help` (опционально `MAX_CHAT_ID`)
> - `cargo run -p max-client --example concurrent_bot -- max.session.json` — параллельная обработка через `tokio::spawn` и `Semaphore`
> - `cargo run -p max-client --example dump_chats_and_folders -- max.session.json` — контакты, папки и активные сессии

---

## Карта документации

| Документ | Что внутри |
| :--- | :--- |
| [cookbook.md](./cookbook.md) | **Практические рецепты SDK:** авторизация из кода (SMS/2FA/регистрация), профили ресурсов и приватность, сообщения/отложенные, streaming-медиа/альбомы/голосовые/кружки, события и lag-реконсиляция, SQLite, E2EE, `raw_rpc`, обработка ошибок. |
| [architecture.md](./architecture.md) | **Архитектура и внутреннее устройство:** граф 5 крейтов, Cargo features, `ResourceProfile`, поток данных `sans-I/O` ↔ `ActorRuntime`, гарантии надёжности `0.2.0–0.95.0`, схема SQLite v7, доменные API и обновление под новые APK. |
| [protocol.md](./protocol.md) | **Спецификация протокола MAX (`ver = 10`):** TLS и корневые сертификаты, 10-байтовый бинарный заголовок, LZ4/Zstd, MessagePack `bin`-нюансы и UTF-16 `MessageElement`, поток авторизации, `UserAgent`, ошибки `TamError`, все **192 опкода** и diff `26.44.0`. |
| [INTEGRITY_NOTES.md](./INTEGRITY_NOTES.md) | **Аттестация `libmax.so`:** разбор `CallsSdkInitializer.initializeSessionSeed`, точный псевдокод 96-байтного блоба и эталонные хэши для `26.43.0`, `26.44.0`, `26.44.1` и `26.45.0`. |
| [max-26.45.md](./max-26.45.md) | **Примеры для MAX `26.45.0`:** истории по владельцу (`StoryOwner`, `send_batch`), `SearchLimits`, `get_reactions` и `UploadRetryPolicy`. |
| [sdk-0.2.md](./sdk-0.2.md) | **Лимиты рантайма и миграция с `0.1.x`:** таблица `ResourceProfile`, таймауты, reconnect/shutdown контракты. |
| [CHANGELOG.md](../CHANGELOG.md) | **История релизов SDK** (до `0.95.0`) и ссылки на [этапы roadmap](./roadmap/0.95.0.ru.md). |

---

## Проверка без аккаунта MAX

[Интеграционный тест](../crates/max-client/tests/mock_client.rs#L125-L187) запускает настоящий клиент с тестовым сервером в памяти. Клиент одновременно запрашивает папки и сессии, а сервер отвечает в обратном порядке. Тест проверяет, что каждый вызов получает свой ответ. Аккаунт и подключение к MAX не нужны.

```sh
cargo test -p max-client --test mock_client session_init_login_and_out_of_order_concurrent_rpcs
```

## Проверка и сборка workspace

```bash
# Единый скрипт проверки (зеркало CI на Windows/Linux/macOS)
python scripts/verify.py --quick
python scripts/verify.py --full
python scripts/verify.py --no-sqlite

# Или точечные команды Cargo
cargo fmt --all -- --check
cargo test --locked --workspace
cargo check --locked --workspace --examples
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo clippy --locked -p max-client --features sqlite,media,media-encode,proxy,e2ee --all-targets -- -D warnings
```
