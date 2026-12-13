# Практические рецепты `max-client` и справочник `max-cli`

> [!NOTE]
> `max-rust` — независимый неофициальный проект. Мы **никак не связаны и не аффилированы с VK, MAX** или ООО «Коммуникационная платформа». Подробнее — в [README.md](./README.md).

---

## Содержание

1. [Подключение и интерактивная авторизация в коде](#1-подключение-и-интерактивная-авторизация-в-коде)
2. [Настройка клиента: пресеты, прокси, SQLite, APK-аттестация](#2-настройка-клиента-пресеты-прокси-sqlite-apk-аттестация)
3. [Сообщения: reply, forward, тихая отправка, отложенные, контакты](#3-сообщения-reply-forward-тихая-отправка-отложенные-контакты)
4. [Медиа, голосовые и видеокружки (`ffmpeg`)](#4-медиа-голосовые-и-видеокружки-ffmpeg)
5. [События в реальном времени, кэш и контакты](#5-события-в-реальном-времени-кэш-и-контакты)
6. [Клиентское сквозное шифрование (E2EE)](#6-клиентское-сквозное-шифрование-e2ee)
7. [Вызов любого из 192 опкодов (`raw_rpc`) и обработка ошибок](#7-вызов-любого-из-192-опкодов-raw_rpc-и-обработка-ошибок)
8. [Шпаргалка по `max-cli` и горячим клавишам TUI](#8-шпаргалка-по-max-cli-и-горячим-клавишам-tui)

---

## 1. Подключение и интерактивная авторизация в коде

Если у вас уже есть сохранённый токен в `max.session.json` (или SQLite), достаточно вызвать `.connect()` — клиент сам выполнит `SESSION_INIT (6)` и `LOGIN (19)`. Если токена ещё нет, используйте `.connect_for_auth()`, который остановится после `SESSION_INIT (6)` и позволит провести SMS/2FA-авторизацию:

```rust,no_run
use max_client::{AuthOutcome, MaxClient};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let client = MaxClient::builder()
        .json_store("max.session.json")
        .connect_for_auth()
        .await?;

    if !client.auth().has_login_token() {
        // 1. Запрос SMS-кода (resend = false для первичного запроса)
        let req_resp = client.auth().request_code("+79990001122", false).await?;
        println!("Ожидаем код длиной {:?} цифр", req_resp.code_length);

        let sms_code = "123456"; // прочитайте от пользователя

        // 2. Проверка кода -> вход, 2FA-пароль или регистрация нового аккаунта
        match client.auth().verify_code(sms_code).await? {
            AuthOutcome::LoggedIn { .. } => {}
            AuthOutcome::NeedsPassword(challenge) => {
                println!("Требуется 2FA (подсказка: {:?})", challenge.hint);
                client.auth().verify_password("your_2fa_password").await?;
            }
            AuthOutcome::NeedsRegistration { .. } => {
                client
                    .auth()
                    .confirm_registration("Иван", Some("Петров".to_owned()))
                    .await?;
            }
        }
    }

    // 3. Финальный LOGIN (19): токен уже сохранён в json_store автоматически
    let login = client.auth().login(true).await?;
    println!("Чатов загружено: {}", login.chats.len());

    client.shutdown().await;
    Ok(())
}
```

---

## 2. Настройка клиента: пресеты, прокси, SQLite, APK-аттестация

`MaxClientBuilder` позволяет гибко настроить эмулируемое устройство, хранилище, сеть и аттестацию:

```rust,no_run
use std::time::Duration;
use max_client::{DevicePreset, MaxClient};

# async fn demo() -> Result<(), Box<dyn std::error::Error>> {
let client = MaxClient::builder()
    // Реалистичный профиль устройства (Pixel8, SamsungS24, Xiaomi14, OnePlus12)
    .device_preset(DevicePreset::SamsungS24)
    // Хранилище SQLite вместо JSON (требует фичу `sqlite`):
    // хранит сессию, историю, чаты, контакты, outbox и E2EE-ключи
    .sqlite_path("max.db")
    // Прокси SOCKS5 или HTTP CONNECT (требует фичу `proxy`)
    .proxy_url("socks5://127.0.0.1:1080")?
    // Запасной эндпоинт на случай недоступности основного api2.oneme.ru:443
    .fallback_endpoint("api-tg.oneme.ru", 443)
    // Опционально: посчитать хэши аттестации напрямую из локального APK
    // (без этого используются встроенные константы для 26.44.0)
    // .apk_integrity("MAX (1).apk")
    .request_timeout(Duration::from_secs(20))
    .keepalive_interval(Duration::from_secs(25))
    .auto_reconnect(true)
    .connect()
    .await?;
# Ok(())
# }
```

---

## 3. Сообщения: reply, forward, тихая отправка, отложенные, контакты

`SendMessageBuilder` покрывает все сценарии `MSG_SEND (64)`, включая добавленные в `26.44.0` тихую отправку, отложенные сообщения и карточки контактов:

```rust,no_run
use max_client::{MaxClient, SendMessageBuilder};

# async fn demo(client: &MaxClient, chat_id: i64) -> Result<(), Box<dyn std::error::Error>> {
// Обычный ответ + тихая отправка без push-уведомления
client
    .messages()
    .send(
        SendMessageBuilder::new(chat_id)
            .text("Отправляю без звука")
            .reply_to(123456789)
            .silent(true),
    )
    .await?;

// Пересылка сообщения из другого чата
client
    .messages()
    .send(
        SendMessageBuilder::new(chat_id)
            .forward(987654321, 123456789)
            .text("Посмотри на это"),
    )
    .await?;

// Отложенное сообщение (timestamp в миллисекундах)
let fire_at_ms = chrono::Utc::now().timestamp_millis() + 60 * 60 * 1000;
client
    .messages()
    .send(
        SendMessageBuilder::new(chat_id)
            .text("Напоминание через час")
            .schedule_at(fire_at_ms, true),
    )
    .await?;

// Карточка контакта (_type = CONTACT)
client
    .messages()
    .send(
        SendMessageBuilder::new(chat_id)
            .contact(Some(424242), None, None),
    )
    .await?;

// Редактирование, реакции, поиск и транскрибация голосового
client.messages().edit(chat_id, 123456789, "Обновлённый текст").await?;
client.messages().react(chat_id, 123456789, "🔥").await?;
let found = client.messages().search(chat_id, "напоминание", 20, None).await?;
println!("Найдено: {}", found.messages.len());
# Ok(())
# }
```

---

## 4. Медиа, голосовые и видеокружки (`ffmpeg`)

Включите фичи `media` (для HTTP upload/download) и `media-encode` (для транскодирования через локальный `ffmpeg` в `PATH`):

```toml
max-client = { path = "crates/max-client", features = ["media", "media-encode"] }
```

```rust,no_run
use max_client::MaxClient;

# async fn demo(client: &MaxClient, chat_id: i64) -> Result<(), Box<dyn std::error::Error>> {
// Фото и произвольный файл
let png_bytes = tokio::fs::read("photo.png").await?;
client
    .media()
    .upload_and_send_photo(chat_id, "photo.png", png_bytes, Some("Подпись".into()))
    .await?;

let pdf_bytes = tokio::fs::read("report.pdf").await?;
client
    .media()
    .upload_and_send_file(chat_id, "report.pdf", pdf_bytes, None)
    .await?;

// Голосовое сообщение: автоматическое кодирование в Opus/Ogg + расчёт waveform (`wave`)
let wav_bytes = tokio::fs::read("voice.wav").await?;
client
    .media()
    .send_encoded_voice(chat_id, &wav_bytes, "wav")
    .await?;

// Видеокружок: автоматический кроп/ресайз в 384x384 MP4 + `wave` + `thumbhash`
let mp4_bytes = tokio::fs::read("clip.mp4").await?;
client
    .media()
    .send_encoded_video_circle(chat_id, &mp4_bytes, "mp4")
    .await?;
# Ok(())
# }
```

---

## 5. События в реальном времени, кэш и контакты

`MaxClient` сам поддерживает актуальный `ClientCache` (чаты, контакты, сообщения, статусы присутствия, папки, индикаторы набора текста) и рассылает события через `client.subscribe()`:

```rust,no_run
use max_client::{MaxClient, Update};

# async fn demo(client: &MaxClient) -> Result<(), Box<dyn std::error::Error>> {
// Подгрузить все контакты и доразрешить неизвестные ID из загруженных чатов
client.contacts().sync(0).await?;
let resolved = client.contacts().resolve_missing_from_cache().await?;
println!("Доразрешено контактов: {}", resolved.len());

// Поиск пользователя по номеру телефона
if let Some(contact) = client.contacts().find_by_phone("+79990001122").await? {
    println!("Найден пользователь id={}", contact.id);
}

let mut rx = client.subscribe();
while let Ok(ev) = rx.recv().await {
    match ev {
        Update::ConnectionState(state) => println!("Сеть: {state:?}"),
        Update::NewMessage(msg) => println!("[{}] {}", msg.chat_id, msg.message.text),
        Update::ReactionsChanged(r) => println!("Реакции в {} на {}", r.chat_id, r.message_id),
        Update::IncomingCall(call) => println!("Входящий звонок: {call:?}"),
        Update::SessionExpired => {
            eprintln!("Токен отозван или истёк — нужна повторная авторизация");
            break;
        }
        _ => {}
    }
}
# Ok(())
# }
```

---

## 6. Клиентское сквозное шифрование (E2EE)

С фичей `e2ee` доступен `E2eeManager` (`X25519` + `HKDF-SHA256` + `ChaCha20-Poly1305`), упаковывающий шифротекст в строковый конверт с префиксом `MAXE2EE1:` поверх обычных текстовых сообщений:

```rust,no_run
#[cfg(feature = "e2ee")]
async fn e2ee_demo(
    client: &max_client::MaxClient,
    chat_id: i64,
    peer_id: i64,
    peer_public_key: [u8; 32],
) -> Result<(), Box<dyn std::error::Error>> {
    use max_client::{E2eeEnvelope, E2eeManager, SendMessageBuilder};

    let my_id = client.cache().read().unwrap().my_id;

    // Если подключён SQLite, можно использовать load_or_init_sqlite / save_peer_key_sqlite
    let e2ee = if let Some(sqlite) = client.sqlite() {
        let mgr = E2eeManager::load_or_init_sqlite(my_id, sqlite).await?;
        E2eeManager::save_peer_key_sqlite(&mgr, sqlite, peer_id, peer_public_key).await?;
        mgr
    } else {
        let mgr = E2eeManager::generate(my_id);
        mgr.register_peer_key(peer_id, peer_public_key);
        mgr
    };

    let wire = e2ee.encrypt_for_peer(chat_id, peer_id, b"Secret payload")?;
    client
        .messages()
        .send(SendMessageBuilder::new(chat_id).text(&wire))
        .await?;

    if E2eeEnvelope::is_e2ee_message(&wire) {
        let (sender_id, plaintext) = e2ee.decrypt_in_chat(chat_id, &wire)?;
        println!("Расшифровано от {sender_id}: {}", String::from_utf8_lossy(&plaintext));
    }
    Ok(())
}
```

---

## 7. Вызов любого из 192 опкодов (`raw_rpc`) и обработка ошибок

Даже если для редкого опкода ещё нет высокоуровневого метода, вы можете вызвать его напрямую через типобезопасный `raw_rpc`:

```rust,no_run
use max_client::{ClientError, MaxClient, Opcode};
use serde::{Deserialize, Serialize};

#[derive(Serialize)]
struct CustomReq {
    #[serde(rename = "chatId")]
    chat_id: i64,
}

#[derive(Deserialize, Debug)]
struct CustomResp {
    #[serde(flatten)]
    extra: rmpv::Value,
}

# async fn demo(client: &MaxClient) -> Result<(), ClientError> {
match client.raw_rpc::<CustomReq, CustomResp>(Opcode::ChatPersonalConfig, &CustomReq { chat_id: 0 }).await {
    Ok(resp) => println!("Ответ: {resp:?}"),
    Err(err) => {
        if err.is_session_expired() {
            eprintln!("Сессия недействительна!");
        } else if err.is_retryable() {
            eprintln!("Временная ошибка ({:?}), можно повторить", err.api_kind());
        } else {
            eprintln!("Ошибка протокола: {err}");
        }
    }
}
# Ok(())
# }
```

---

## 8. Шпаргалка по `max-cli` и горячим клавишам TUI

### Общие флаги `max-cli`

```bash
cargo run -p max-cli -- [GLOBAL_FLAGS] <SUBCOMMAND>
```

| Флаг | По умолчанию | Описание |
| :--- | :--- | :--- |
| `--host <HOST>` | `api2.oneme.ru` | Целевой сервер |
| `--port <PORT>` | `443` | Порт сервера |
| `--session-file <PATH>` | `max.session.json` | JSON-файл сессии и чекпоинта |
| `--sqlite <PATH>` | — | Использовать SQLite (`SqliteStore`) вместо JSON |
| `--apk <PATH>` | — | Считать хэши аттестации динамически из `.apk` |
| `--proxy <URL>` | — | Прокси (`socks5://...` или `http://...`) |
| `--fallback <HOST:PORT>` | — | Запасной эндпоинт (можно указать несколько раз) |

### Все подкоманды `max-cli`

| Категория | Команды и примеры |
| :--- | :--- |
| **Сессия и вход** | `probe` · `auth --phone +79990001122 [--resend]` · `login` · `sessions` · `sessions-terminate` · `two-fa [--set-password ... \| --update-password ... \| --remove] [--hint ...]` |
| **TUI-мессенджер** | `tui` (алиас `chat`) `[--mouse] [--log-file app.log] [--no-typing]` |
| **Чаты и сообщения** | `chats` · `history --chat 0 --limit 20` · `send --chat 0 --text "hi" [--reply-to ID] [--silent] [--schedule MS] [--no-notify-sender]` · `send-contact --chat 0 (--contact-id ID \| --phone +7...) [--vcf file.vcf]` · `search --chat 0 --query "слово"` · `react --chat 0 --msg ID --emoji "👍" [--cancel]` · `msg-get --chat 0 --ids 1,2,3` |
| **Медиа и речь** | `send-media --chat 0 --kind <photo\|file\|voice\|circle> --path FILE [--caption "..."] [--encode]` · `transcribe --chat 0 --msg MSG_ID --media MEDIA_ID` |
| **Контакты и папки** | `whois --phone +79990001122` · `folders` · `folder-update --id ID --title "Работа" [--include 1,2] [--exclude 3] [--filters UNREAD,CHANNELS] [--options ...] [--emoji "💼"]` · `folder-delete --ids ID1,ID2` |
| **Ссылки-приглашения** | `links --chat CHAT_ID` · `link-create --chat CHAT_ID [--title "..."]` · `link-info --link "https://..."` |
| **Стикеры, истории, звонки, E2EE** | `stickers --query "привет" [--limit 10]` · `stories [--owner ID \| --id STORY_ID]` · `calls [--chat ID]` · `e2ee --chat 0 --peer-id ID --text "secret" [--send]` |

> Подсказка: `--chat 0` в CLI-командах означает «Избранное» (Saved Messages).

### Горячие клавиши `max-cli tui`

| Панель (фокус) | Клавиши | Действие |
| :--- | :--- | :--- |
| **Глобально** | `Tab` / `Ctrl+Q` | Переключить активную панель (`Чаты` → `Сообщения` → `Ввод`) / Выйти |
| **Список чатов (`Chats`)** | `↑` `↓` / `Enter` | Выбор чата / Открыть чат |
| | `/` / `m` | Поиск по чатам / Пометить чат прочитанным |
| **Лента сообщений (`Messages`)** | `↑` `↓` / `PgUp` / `End` | Навигация по сообщениям / Подгрузить старую историю / В низ ленты |
| | `r` / `e` / `d` | Ответить / Редактировать / Удалить выбранное сообщение |
| | `l` / `m` | Поставить `👍` / Пометить прочитанным |
| **Поле ввода (`Input`)** | `Enter` / `Alt+Enter` | Отправить сообщение / Перенос строки |
| | `Ctrl+R` / `Ctrl+U` / `Esc` | Ответить на последнее / Подгрузить старую историю / Вернуться к чатам |
