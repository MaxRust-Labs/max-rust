# Спецификация мобильного протокола MAX (`26.45.0`)

Документировано по декомпилированным Android-клиентам MAX:
- **`26.43.0`** (`versionCode = 6941`, `MAX.apk`)
- **`26.44.0`** (`versionCode = 6948`, `MAX (1).apk` -> `de-26.44.0`)
- **`26.44.1`** (`versionCode = 6954`, встроенные хэши в `max-integrity` и [INTEGRITY_NOTES.md](./INTEGRITY_NOTES.md))
- **`26.45.0`** (`versionCode = 6960`, текущая цель SDK; примеры в [max-26.45.md](./max-26.45.md))

> [!NOTE]
> Спецификация получена путём независимого технического анализа бинарного протокола и клиентских сборок. Проект `max-rust` **никак не связан и не аффилирован с VK, MAX** или ООО «Коммуникационная платформа».

## Содержание

1. [Транспорт и TLS](#1-транспорт-и-tls)
2. [Бинарный фрейминг (10-байтовый заголовок, big-endian)](#2-бинарный-фрейминг-10-байтовый-заголовок-big-endian)
3. [Сериализация Payload](#3-сериализация-payload)
4. [Жизненный цикл сессии и авторизация](#4-жизненный-цикл-сессии-и-авторизация)
5. [Обработка ошибок (`TamError` / `ApiErrorKind`)](#5-обработка-ошибок-tamerror--apierrorkind)
6. [Таблица опкодов (`pwe.java` — 192 опкода)](#6-таблица-опкодов-pwejava--192-опкода)
7. [Что изменилось в `26.44.0` относительно `26.43.0`](#7-что-изменилось-в-26440-относительно-26430)

---

## 1. Транспорт и TLS

- **Основной хост:** `api2.oneme.ru:443` (в клиенте также присутствуют тестовые/альтернативные хосты `api-test.oneme.ru`, `api-tg.oneme.ru`, `api-test2.oneme.ru`, `api-test3.oneme.ru`).
- **Транспорт:** сырой TCP + TLS (`TLSv1.2` / `TLSv1.3`), `TCP_NODELAY = true`, без WebSocket-обёртки — бинарные пакеты идут сразу после TLS-хендшейка.
- **Корневые сертификаты (`res/raw/`):**
  - `ministry_of_digital_root.pem` (1478 Б DER)
  - `ministry_of_digital_sub_2024.pem` (1772 Б DER)
  - `rootca_russia_2022.cer` (1478 Б DER, в `26.43.0` назывался `rootca_ssl_rsa2022`)
- **Прокси и fallback:** в `max-transport-native` поддержаны цепочка fallback-эндпоинтов и туннелирование через `SOCKS5` / `HTTP CONNECT`.

---

## 2. Бинарный фрейминг (10-байтовый заголовок, big-endian)

Соответствует `d4f.java` / `y0.java` в MAX `26.44.0` и реализовано в [frame.rs](../crates/max-proto/src/frame.rs).

```text
 0      1      2      3      4      5      6      7      8      9
+------+------+------+------+------+------+------+------+------+------+
| ver  | cmd  |     seq     |   opcode    | cof  |    payload_len     |
+------+------+------+------+------+------+------+------+------+------+
  u8     u8        u16           u16        i8          u24 (BE)
```

| Поле | Тип | Описание |
| :--- | :--- | :--- |
| `ver` | `u8` | Версия протокола: клиент отправляет `10`, принимает `5..=10`. |
| `cmd` | `u8` | `0` (`RequestOrNotif`) — запрос клиента или входящее уведомление `NOTIF_*`; `1` (`ResponseOk`) — успешный ответ / ACK; `2` (`NotFound`) — ресурс/команда не найдены; `3` (`ResponseErr`) — ошибка (`TamError`). |
| `seq` | `u16` | Последовательный номер пакета для сопоставления запроса и ответа (`1..=65535`, `0` пропускается при инкременте). |
| `opcode` | `u16` | Код команды (192 опкода, таблица в [opcode.rs](../crates/max-proto/src/opcode.rs) и `pwe.java`). |
| `cof` | `i8` | Старший байт 32-битного слова `(cof << 24) \| payload_len` (флаг сжатия). |
| `payload_len` | `u24` | Младшие 24 бита слова (`<= 0x00FF_FFFF`) — длина тела на проводе. |

### Сжатие (`cof`)

- `cof == 0`: тело не сжато. Исходящие пакеты с `payload.len() < 32` не сжимаются.
- `cof > 0` (`1..=127`): **LZ4 raw block** (без заголовка размера).
  - При отправке (`len >= 32`): `cof = (uncompressed_len / compressed_len) + 1` (если укладывается в `i8::MAX`, иначе без сжатия).
  - При приёме: верхняя граница буфера распаковки `max_uncompressed = payload_len * cof`.
- `cof == -1` (`0xFF`): **Zstd** (используется для входящих пакетов).

---

## 3. Сериализация Payload

- Тело пакета — **MessagePack map** со строковыми ключами (пустой запрос может иметь `payload_len = 0`, например `PING`).
- **Критично для массивов байт:** поля `byte[]` в Java (`mode`, `chatCacheFingerprint`, `chatsCountGroups`, `wave`, `thumbHash`) должны кодироваться как MessagePack **bin** (`0xC4`/`0xC5`/`0xC6`), а не как массив целых чисел (`array`). В `max-proto` это обеспечивается адаптером `opt_msgpack_bytes` ([auth.rs](../crates/max-proto/src/payload/auth.rs)).
- Сервер периодически возвращает числа в строковом или смешанном представлении (например, `counters[i].reaction` и `yourReaction` как строки), поэтому все структуры ответов используют толерантные десериализаторы модуля `lenient` ([types.rs](../crates/max-proto/src/payload/types.rs)).
- Смещения и длины элементов форматирования в `MessageElement` измеряются в **UTF-16 code units** (проверено в `0.5.0` / `M04` на суррогатных парах emoji, ZWJ-последовательностях и комбинирующих знаках).

---

## 4. Жизненный цикл сессии и авторизация

```mermaid
sequenceDiagram
    participant C as Клиент (max-core)
    participant S as Сервер (api2.oneme.ru)
    C->>S: SESSION_INIT (6): userAgent (26.45.0 / 6960), deviceId, clientSessionId, mt_instanceid
    S-->>C: ResponseOk: callsSeed, location, app-update-type, reg-country-code, recovery-url, isVpn
    alt Есть login_token
        C->>S: LOGIN (19): token, chatCacheFingerprint (96B), sync-параметры, exp
        S-->>C: ResponseOk: profile, chats, contacts, messages, config, [new token]
    else Первичная авторизация
        C->>S: AUTH_REQUEST (17): phone, type=START_AUTH|RESEND, mode (96B)
        S-->>C: ResponseOk: token, codeLength, callOutParams, ...
        C->>S: AUTH (18): token, verifyCode, authTokenType="CHECK_CODE"
        S-->>C: ResponseOk: tokenAttrs (LOGIN/REGISTER), [passwordChallenge]
        opt 2FA (есть passwordChallenge)
            C->>S: AUTH_LOGIN_CHECK_PASSWORD (115): trackId, password
            S-->>C: ResponseOk: tokenAttrs.LOGIN, profile
        end
        opt Новый аккаунт (токен REGISTER)
            C->>S: AUTH_CONFIRM (23): token, tokenType="REGISTER", firstName, [lastName]
            S-->>C: ResponseOk: token (LOGIN), profile
        end
        C->>S: LOGIN (19)
        S-->>C: ResponseOk
    end
```

### Формат `UserAgent` в `SESSION_INIT (6)` (`xnm.java`, `znm.java`, `s7j.java`)

| Поле | Значение по умолчанию в `26.45.0` | Примечание |
| :--- | :--- | :--- |
| `deviceType` | `"ANDROID"` | Константа |
| `pushDeviceType` | `Some("GCM")` | Опционально |
| `appVersion` | `"26.45.0"` | В `26.43.0` было `"26.43.0"` |
| `buildNumber` | `6960` | В `26.43.0` было `6941` |
| `arch` | `"arm64-v8a"` | Также поддержаны `armeabi-v7a`, `x86_64`, `x86` |
| `osVersion` | `"Android 14"` | Формат `"Android %s"` |
| `locale` / `deviceLocale` | `"ru"` | Язык локали |
| `deviceName` | `"Google Pixel 8"` | `<MANUFACTURER> <MODEL>` |
| `screen` | `"420dpi 420dpi 1080x2400"` | `<density_label_or_dpi> <dpi>dpi <W>x<H>` |
| `timezone` | `"Europe/Moscow"` | ID таймзоны |
| `deviceId` | 16 lowercase hex символов | `Settings.Secure.ANDROID_ID` |
| `clientSessionId` | `1` | Инкрементальный счётчик сессий (`app.stats.session.id`) |
| `mt_instanceid` | UUIDv4 | Постоянный ID инстанса приложения |

Встроенные пресеты устройств (`DevicePreset` в [session.rs](../crates/max-proto/src/payload/session.rs)):

| Вариант | `deviceName` | `screen` |
| :--- | :--- | :--- |
| `DevicePreset::Pixel8` (по умолчанию) | `"Google Pixel 8"` | `"420dpi 420dpi 1080x2400"` |
| `DevicePreset::SamsungS24` | `"Samsung SM-S921B"` | `"450dpi 450dpi 1080x2340"` |
| `DevicePreset::Xiaomi14` | `"Xiaomi 23127PN0CG"` | `"440dpi 440dpi 1200x2670"` |
| `DevicePreset::OnePlus12` | `"OnePlus CPH2581"` | `"480dpi 480dpi 1440x3168"` |

### Нативная аттестация (`initializeSessionSeed`)

Оба поля — `AUTH_REQUEST.mode` и `LOGIN.chatCacheFingerprint` — принимают 96-байтный blob, вычисляемый из `callsSeed` (`i64` в big-endian) и `deviceId` (UTF-8):

$$\text{out}[0..32] = \text{SHA256}(\text{sigHash} \parallel \text{seed}_{8} \parallel \text{deviceId})$$
$$\text{out}[32..64] = \text{SHA256}(\text{dexMeta} \parallel \text{seed}_{8} \parallel \text{deviceId})$$
$$\text{out}[64..96] = \text{SHA256}(\text{soMeta} \parallel \text{seed}_{8} \parallel \text{deviceId})$$

Хэши для версий от `26.43.0` до `26.45.0` вынесены в [INTEGRITY_NOTES.md](./INTEGRITY_NOTES.md) и `crates/max-integrity`. При отсутствии корректного blob сервер может формально вернуть `OK` на `AUTH_REQUEST`, но молча не отправить SMS.

---

## 5. Обработка ошибок (`TamError` / `ApiErrorKind`)

При `cmd = 3` (`ResponseErr`) тело содержит `error`, а также опциональные `message`, `localizedMessage`, `title`, `description`.

| Код сервера (`error`) | `ApiErrorKind` | Поведение клиента |
| :--- | :--- | :--- |
| `"proto.state"` | `ProtoState` | Некорректное состояние сессии: закрыть сокет и переподключиться с новым `SESSION_INIT`. |
| `"not.ready"` | `NotReady` | Транзиентная неготовность: безопасен автоматический retry. |
| `"FAIL_LOGIN_TOKEN"`, `"login.token"`, `"auth.token.invalid"` | `AuthTokenInvalid` | Токен истёк/отозван: эмит `Update::SessionExpired`. |
| `"FAIL_WRONG_PASSWORD"`, `"password.wrong"`, `"verify.password.wrong"` | `WrongPassword` | Неверный пароль 2FA. |
| `"verify.code.wrong"` | `VerifyCodeWrong` | Неверный код из SMS. |
| `"limit.exceeded"`, `"too.many.requests"`, `"rate.limit"` | `RateLimited` | Превышен лимит запросов. |
| `"chat.denied"`, `"access.denied"` | `ChatDenied` | Нет доступа к чату/действию. |
| `"not.found"`, `"chat.not.found"`, `"message.not.found"`, `"user.not.found"` | `NotFound` | Сущность не найдена. |

---

## 6. Таблица опкодов (`pwe.java` — 192 опкода)

| Категория | Опкоды (`id`) |
| :--- | :--- |
| **Сессия и отладка** | `PING (1)`, `DEBUG (2)`, `RECONNECT (3)`, `LOG (5)`, `SESSION_INIT (6)`, `LOGIN2 (8)`, `LOGIN (19)`, `LOGOUT (20)`, `SYNC (21)`, `CONFIG (22)` |
| **Авторизация и 2FA** | `AUTH_REQUEST (17)`, `AUTH (18)`, `AUTH_CONFIRM (23)`, `AUTH_LOGIN_RESTORE_PASSWORD (101)`, `AUTH_2FA_DETAILS (104)`, `AUTH_VALIDATE_PASSWORD (107)`, `AUTH_VALIDATE_HINT (108)`, `AUTH_VERIFY_EMAIL (109)`, `AUTH_CHECK_EMAIL (110)`, `AUTH_SET_2FA (111)`, `AUTH_CREATE_TRACK (112)`, `AUTH_CHECK_PASSWORD (113)`, `AUTH_LOGIN_CHECK_PASSWORD (115)`, `AUTH_LOGIN_PROFILE_DELETE (116)`, `OK_TOKEN (158)`, `AUTH_QR_APPROVE (290)`, `AUTH_BY_TRACK (291)`, `AUTH_CHECK_CALL (294)` |
| **Профиль, сессии, доверенные устройства** | `PROFILE (16)`, `SESSIONS_INFO (96)`, `SESSIONS_CLOSE (97)`, `PHONE_BIND_REQUEST (98)`, `PHONE_BIND_CONFIRM (99)`, `PROFILE_DELETE (199)`, `PROFILE_DELETE_TIME (200)`, `TRUSTED_DEVICE_CREATE (309)`, `TRUSTED_DEVICE_SET (310)` |
| **Контакты и присутствие** | `CONTACT_INFO (32)`, `CONTACT_ADD (33)`, `CONTACT_UPDATE (34)`, `CONTACT_PRESENCE (35)`, `CONTACT_LIST (36)`, `CONTACT_SEARCH (37)`, `CONTACT_PHOTOS (39)`, `CONTACT_SORT (40)`, `CONTACT_VERIFY (42)`, `REMOVE_CONTACT_PHOTO (43)`, `CONTACT_INFO_BY_PHONE (46)` |
| **Чаты, каналы, ссылки, закреп** | `CHAT_INFO (48)`, `CHAT_HISTORY (49)`, `CHAT_MARK (50)`, `CHAT_MEDIA (51)`, `CHAT_DELETE (52)`, `CHATS_LIST (53)`, `CHAT_CLEAR (54)`, `CHAT_UPDATE (55)`, `CHAT_CHECK_LINK (56)`, `CHAT_JOIN (57)`, `CHAT_LEAVE (58)`, `CHAT_MEMBERS (59)`, `PUBLIC_SEARCH (60)`, `CHAT_PERSONAL_CONFIG (61)`, `CHAT_LIVESTREAM_INFO (62)`, `CHAT_SEARCH (68)`, `CHAT_SUBSCRIBE (75)`, `CHAT_MEMBERS_UPDATE (77)`, `CHAT_PIN_SET_VISIBILITY (86)`, `CHAT_COMPLAIN (117)`, `CHAT_BOT_COMMANDS (144)`, `BOT_INFO (145)`, `CHAT_HIDE (196)`, `CHAT_SEARCH_COMMON_PARTICIPANTS (198)`, `GET_EXTERNAL_CHAT_RESTRICTIONS (204)`, `CHAT_LINKS_LIST (221)`, `CHAT_LINK_CREATE (222)`, `CHAT_LINK_DELETE (223)`, `GET_PINNED_MESSAGE_STATES (240)`, `PINNED_MESSAGES_GET (241)`, `PINNED_MESSAGE_UPDATE (242)`, `CHAT_REACTIONS_SETTINGS_SET (257)`, `REACTIONS_SETTINGS_GET_BY_CHAT_ID (258)`, `CHAT_SUGGEST (300)`, `CHAT_CHECK_ESIA (307)` |
| **Сообщения и реакции** | `MSG_SEND (64)`, `MSG_TYPING (65)`, `MSG_DELETE (66)`, `MSG_EDIT (67)`, `MSG_SHARE_PREVIEW (70)`, `MSG_GET (71)`, `MSG_SEARCH_TOUCH (72)`, `MSG_SEARCH (73)`, `MSG_GET_STAT (74)`, `LINK_INFO (89)`, `GET_COMMENTS_UPDATES (91)`, `MSG_DELETE_RANGE (92)`, `MSG_DELETE_USER (94)`, `MSG_SEND_CALLBACK (118)`, `GET_LAST_MENTIONS (127)`, `MSG_REACTION (178)`, `MSG_CANCEL_REACTION (179)`, `MSG_GET_REACTIONS (180)`, `MSG_GET_DETAILED_REACTIONS (181)`, `MSG_DELIVERY (303)` |
| **Папки, опросы, жалобы, промо** | `GET_PROMOTED_CONTENT (9)`, `PROMOTED_CONTENT_CALLBACK (10)`, `EXTERNAL_CALLBACK (105)`, `PHONE_WEBAPP_SHARE (106)`, `SUSPEND_BOT (119)`, `WEB_APP_INIT_DATA (160)`, `COMPLAIN (161)`, `COMPLAIN_REASONS_GET (162)`, `ORG_INFO (256)`, `FOLDERS_GET (272)`, `FOLDERS_GET_BY_ID (273)`, `FOLDERS_UPDATE (274)`, `FOLDERS_REORDER (275)`, `FOLDERS_DELETE (276)`, `BANNERS_GET (302)`, `SEND_VOTE (304)`, `VOTERS_LIST_BY_ANSWER (305)`, `GET_POLL_UPDATES (306)`, `ENTITY_ORG_INFO (308)` |
| **Медиа, ассеты, стикеры** | `PRESET_AVATARS (25)`, `ASSETS_GET (26)`, `ASSETS_GET_BY_IDS (28)`, `ASSETS_ADD (29)`, `ASSETS_SYNC (30)`, `PHOTO_UPLOAD (80)`, `STICKER_UPLOAD (81)`, `VIDEO_UPLOAD (82)`, `VIDEO_PLAY (83)`, `FILE_UPLOAD (87)`, `FILE_DOWNLOAD (88)`, `STICKER_CREATE (193)`, `STICKER_SUGGEST (194)`, `TRANSCRIBE_MEDIA (202)`, `PHOTO_URL_REFRESH (203)`, `ASSETS_REMOVE (259)`, `ASSETS_MOVE (260)`, `ASSETS_LIST_MODIFY (261)`, `AUDIO_PLAY (301)` |
| **Истории (Stories)** | `STORIES_LIST (208)`, `STORIES_LIST_BY_OWNER_ID (209)`, `STORIES_GET_BY_OWNER_ID (210)`, `STORIES_GET_STATS (211)`, `STORIES_GET_DETAILED_STATS (212)`, `STORIES_REACT (213)`, `STORIES_MARK (214)`, `STORIES_SEND (215)`, `STORIES_EDIT (217)`, `STORIES_DELETE (218)`, `STORIES_HISTORY_GET_BY_OWNER_ID (219)`, `STORIES_GET_BY_STORY_ID (220)` |
| **Звонки, видеочаты, геолокация** | `VIDEO_CHAT_START (76)`, `VIDEO_CHAT_START_ACTIVE (78)`, `VIDEO_CHAT_HISTORY (79)`, `VIDEO_CHAT_CREATE_JOIN_LINK (84)`, `GET_INBOUND_CALLS (103)`, `LOCATION_STOP (124)`, `LOCATION_SEND (125)`, `LOCATION_REQUEST (126)`, `CALL_HISTORY (163)`, `CALL_HISTORY_CLEAR (164)`, `VIDEO_CHAT_JOIN (166)`, `VIDEO_CHAT_HANGUP (167)`, `VIDEO_CHAT_MEMBERS (195)` |
| **Серверные уведомления (`NOTIF_*`)** | `NOTIF_MESSAGE (128)`, `NOTIF_TYPING (129)`, `NOTIF_MARK (130)`, `NOTIF_CONTACT (131)`, `NOTIF_PRESENCE (132)`, `NOTIF_CONFIG (134)`, `NOTIF_CHAT (135)`, `NOTIF_ATTACH (136)`, `NOTIF_CALL_START (137)`, `NOTIF_CONTACT_SORT (139)`, `NOTIF_MSG_DELETE_RANGE (140)`, `NOTIF_MSG_DELETE (142)`, `NOTIF_CALLBACK_ANSWER (143)`, `NOTIF_LOCATION (147)`, `NOTIF_LOCATION_REQUEST (148)`, `NOTIF_ASSETS_UPDATE (150)`, `NOTIF_MSG_DELAYED (154)`, `NOTIF_MSG_REACTIONS_CHANGED (155)`, `NOTIF_MSG_YOU_REACTED (156)`, `NOTIF_PROFILE (159)`, `NOTIF_CALL_HISTORY (165)`, `NOTIF_STORIES_UPDATE (216)`, `NOTIF_CHAT_MESSAGE_PINNED (243)`, `NOTIF_FOLDERS (277)`, `NOTIF_BANNERS (292)`, `NOTIF_TRANSCRIPTION (293)` |

> **Несмоделированные payload'ы (`0.4.0–0.11.0`):** опкоды присутствуют в `Opcode`, но без подтверждённого захвата намеренно не имеют выдуманных типизированных структур в `max-client` — настройки уведомлений (`CONFIG (22)`, `CHAT_PERSONAL_CONFIG (61)`, `NOTIF_CONFIG (134)`), удаление профиля (`PROFILE_DELETE (199)`, `PROFILE_DELETE_TIME (200)`) и операции закреплённых сообщений (`GET_PINNED_MESSAGE_STATES (240)`–`NOTIF_CHAT_MESSAGE_PINNED (243)`). Вызывать их при необходимости можно через `raw_rpc`.

---

## 7. Что изменилось в `26.44.0` относительно `26.43.0`

По прямому diff декомпилированных исходников `26.43.0` (`max_src`) и `26.44.0` (`de-26.44.0`):

1. **Протокол и аттестация:**
   - Таблица из 192 опкодов (`pwe.java`), бинарный заголовок (`ver = 10`, `d4f.java`) и алгоритм `CallsSdkInitializer.initializeSessionSeed` (`libmax.so`) не изменились.
   - Обновлены `appVersion = "26.44.0"`, `buildNumber = 6948`, а также дайджесты `dexMeta` и `soMeta` (все 4 ABI).
   - В `PmsKey` (`l1g.java`) параметр `net-session-send-wnd-size` заменён на `net-session-send-wnd-config`, добавлены `webview-ssl-recheck` и `alt_app_host_0` (`messaging-platform.org`).
2. **Безопасность и защита аккаунта:**
   - Появился `one.me.pinbars.suspiciouslogin.AccountProtectionBottomSheet` (UI/флоу защиты при подозрительном входе: сброс других сессий и предложение сменить или установить 2FA-пароль).
   - Добавлено исключение `one.me.sdk.integrityprotection.AndroidAttestationKeyStore$AttestationKeyStoreException`.
3. **Сообщения, папки, контакты, каналы:**
   - Тихая отправка и отложенные сообщения: `DelayedAttributes` (`timeToFire`, `notifySender`) в `MSG_SEND (64)` / `MSG_EDIT (67)` (`ru5.java`, `lu6.java`) и уведомление `NOTIF_MSG_DELAYED (154)` (`gvj.java`), также флаги `silent` и `postId` (поддержаны в `max-proto`, `max-core`, `max-client` и `max-cli`).
   - Вложение контакта `CONTACT` (`cp5.java`, `lf0.java`: `vcfBody`, `contactId`, `hash`, `firstName`, `lastName`, `photoUrl`), флаги `contact-sharing`, `channel-switch-enabled`, `channel-recom-without-sub*`, `non-contact-chats-loader`, `stories-opening-animation`.
   - Фильтры и опции папок (`tp8.java` / `hq8.java`: `FolderFilter`, `FolderOption`), поля `favorites`, `templateId`, `isHiddenForAllFolder`, расширенные фильтры-исключения (`oj1.java`: `folder_exclusion_filter_unread`, `folder_exclusion_filter_mention`, `folder_exclusion_filter_not_muted`), обновление архива чатов.
   - Настройка 2FA (`AUTH_2FA_DETAILS (104)`, `AUTH_CREATE_TRACK (112)`, `AUTH_SET_2FA (111)`) и транскрибация голосовых/видеокружков (`TRANSCRIBE_MEDIA (202)`, `NOTIF_TRANSCRIPTION (293)`).
4. **Звонки и WebTransport:**
   - Полностью переписан пакет WebTransport-сигналинга: вместо `one.video.calls.sdk.net.signaling.wt.nal.*` используется `one.video.calls.sdk_private.wts.*`.
   - Добавлены флаги и метрики звонков: `calls-wt-disabled`, `calls-wths-tmt`, `calls-mab`, `calls-h265-disabled`, `calls-first-frame-listen`, `calls-network-wait-indicator`, `calls-indicator-wave-shader`, `calls-unstable-text`, `RTCPeriodicMetricsCallback`, `Issues$DecoderQueueThreadStuck`.
