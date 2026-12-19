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
  - `sqlite` — локальная БД (`sqlx`) с кэшем чатов/сообщений, очередью `outbox` и хранилищем ключей E2EE;
  - `media` + `media-encode` — HTTP upload/download и транскодирование голосовых (Opus/Ogg) и видеокружков (`384x384` MP4) через `ffmpeg`;
  - `e2ee` — опциональное клиентское сквозное шифрование поверх сообщений (`X25519` + `HKDF-SHA256` + `ChaCha20-Poly1305`);
  - `webrtc` — подключаемый `WebRtcCallSession` (`CallMediaEngine`) для голосовых/видеозвонков;
  - `proxy` — `SOCKS5` / `HTTP CONNECT` прокси.
- **Чистое `sans-I/O` ядро (`max-core`):** хотите свой транспорт, WASM или собственный event-loop? Подключайте `max-core` отдельно без Tokio и сети.

---

## Быстрый старт за 60 секунд

Приложения · [MaxCLI](https://github.com/MaxRust-Labs/max-cli) · [MaxGram / UniFFI](https://github.com/MaxRust-Labs/max-android)

### Подключение SDK

В [MaxRust 0.11.0](../CHANGELOG.md) обновлены [сессии и приватность](roadmap/0.11.0.ru.md). В примере для `Cargo.toml` закреплён коммит SDK, доступный до публикации тега.

```toml
[dependencies]
max-client = { git = "https://github.com/MaxRust-Labs/max-rust.git", version = "=0.11.0", rev = "3967e691435ce2101094dbf12487d1ee7d327a73" } # по умолчанию включена фича `json-store`
tokio = { version = "1", features = ["full"] }
```

Минимальный эхо-бот в «Избранном» (Saved Messages) с реакцией и ответом:

```rust,no_run
use max_client::{MaxClient, SendMessageBuilder, Update};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let client = MaxClient::builder()
        .json_store("max.session.json")
        .connect()
        .await?;

    let mut updates = client.subscribe();
    let my_id = client.cache().read().unwrap().my_id;
    println!("Подключено! my_id={my_id}");

    while let Ok(update) = updates.recv().await {
        if let Update::NewMessage(notif) = update {
            let is_saved = notif.chat_id == 0
                || notif
                    .chat
                    .as_ref()
                    .map(|c| c.is_saved_messages(my_id))
                    .unwrap_or(false);

            if is_saved && notif.message.text.trim() == "!ping" {
                let _ = client
                    .messages()
                    .react(notif.chat_id, notif.message.id, "👍")
                    .await;
                let _ = client
                    .messages()
                    .send(
                        SendMessageBuilder::new(notif.chat_id)
                            .text("pong!")
                            .reply_to(notif.message.id),
                    )
                    .await;
            }
        }
    }

    Ok(())
}
```

> В репозитории уже есть готовые запускаемые примеры:
> - `cargo run -p max-client --example echo_bot -- max.session.json`
> - `cargo run -p max-client --example dump_chats_and_folders -- max.session.json`

---

## Карта документации

| Документ | Что внутри |
| :--- | :--- |
| [cookbook.md](./cookbook.md) | **Практические рецепты SDK:** авторизация из кода (SMS/2FA/регистрация), отправка и планирование сообщений, медиа/голосовые/кружки, SQLite и кэш, E2EE, `raw_rpc`, обработка ошибок. |
| [architecture.md](./architecture.md) | **Архитектура и внутреннее устройство:** граф 5 крейтов, Cargo features, поток данных `sans-I/O` ↔ `ActorRuntime`, таблицы доменных API и инструкция по обновлению под новые APK. |
| [protocol.md](./protocol.md) | **Спецификация протокола MAX (`ver = 10`):** TLS и корневые сертификаты, 10-байтовый бинарный заголовок, LZ4/Zstd, MessagePack `bin`-нюансы, поток авторизации, `UserAgent`, ошибки `TamError`, все **192 опкода** и diff `26.44.0`. |
| [INTEGRITY_NOTES.md](./INTEGRITY_NOTES.md) | **Аттестация `libmax.so`:** разбор `CallsSdkInitializer.initializeSessionSeed`, точный псевдокод 96-байтного блоба и эталонные хэши для `26.43.0`, `26.44.0`, `26.44.1` и `26.45.0`. |

---

## Проверка без аккаунта MAX

[Интеграционный тест](../crates/max-client/tests/mock_client.rs#L125-L187) запускает настоящий клиент с тестовым сервером в памяти. Клиент одновременно запрашивает папки и сессии, а сервер отвечает в обратном порядке. Тест проверяет, что каждый вызов получает свой ответ. Аккаунт и подключение к MAX не нужны.

```sh
cargo test -p max-client --test mock_client session_init_login_and_out_of_order_concurrent_rpcs
```

## Проверка и сборка workspace

```bash
# Запустить все unit и mock-интеграционные тесты
cargo test --workspace

# Проверить примеры
cargo test --workspace --examples

# Прогнать clippy по всем крейтам и со всеми фичами max-client
cargo clippy --workspace --all-targets -- -D warnings
cargo clippy -p max-client --all-features --all-targets -- -D warnings
```
