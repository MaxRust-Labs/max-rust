# INTEGRITY NOTES — реверс-инжиниринг `initializeSessionSeed` (`libmax.so`)

Технические заметки по устройству мобильной аттестации `CallsSdkInitializer.initializeSessionSeed` и предвычисленным хэшам для крейта [max-integrity](../crates/max-integrity/src/lib.rs).

> [!NOTE]
> Документ отражает результаты независимого технического анализа. Проект `max-rust` **никак не связан и не аффилирован с VK, MAX** или ООО «Коммуникационная платформа».

## Сводка эталонных хэшей (`26.43.0` – `26.45.0`)

| Компонент | `26.43.0` (`build 6941`) | `26.44.0` (`build 6948`) | `26.44.1` (`build 6954`) | `26.45.0` (`build 6960`) |
| :--- | :--- | :--- | :--- | :--- |
| `sigHash` | `1684414033eb263e2c615f8b7df5ed8793850a07656304997fbf07e9e21e1e93` | `1684414033eb263e2c615f8b7df5ed8793850a07656304997fbf07e9e21e1e93` | `1684414033eb263e2c615f8b7df5ed8793850a07656304997fbf07e9e21e1e93` | `1684414033eb263e2c615f8b7df5ed8793850a07656304997fbf07e9e21e1e93` |
| `dexMeta` | `95e38e4d3936d32c0f230fd05a31a0d0c5390e90a8176e7251801f72926737b5` | `2f039d2ff36dbddb6b84f54256ec78e168d99651d07cfbd8295d3e86449ad6e1` | `2aadc7ce557b7f18d9ac5bbe6a7025db03a8b09815b42137a22d4ac1edd8b115` | `675258d5a39dd159bd84fa08bbbb826638717515328afe611df6215218bca7f2` |
| `soMeta (arm64-v8a)` | `c2ba93a9c696b140045695c5decae2fc753cdc8441e4c51ae5fb798e8f34ebfa` | `fbdc98bcc4c558a0f1c9f628af8510de03507c71f3611b31c12136ef5d336685` | `47c8190beb577ef74fecfc9d69908f792aa65606033df8e73a7cebcbe886c921` | `c786c1cc1da182d8770663d784915432847821ef8101cf3bc4cd9f0eeffd5789` |
| `soMeta (armeabi-v7a)` | `fbec954c4c1d4261fc0ac82d39ac42a9ace1587f3d03ad50e67634e76b4d8374` | `97cfebb2c4efbeee179ab8b0dab3af5eafdaade4355e71e1953419b3cb99f8d9` | `b6bf1b42b27417216447ebe8927b304a629e321cc87061f613e47cac20492937` | `9412ac2bfc2b0cdf0581c9ded0dce806d6764c9e9053392372e813dab0c03f58` |
| `soMeta (x86_64)` | `7919259bc664fa5217029dee2110dc0ace289d081e3257bac468d3bcb29a892b` | `99ba3ad802e2fd2270ebe69c269e83aa708df4f3d86f3c78f6a889179bf05d01` | `73afca8bfe6b1e993749bc0dfe99905b6dff9aed10f55add9538bc8d06209596` | `38e8e86bb5a6d4797a0f150d5dbb088b99f0e8c098b34b57e1eda9b28fb6fd28` |
| `soMeta (x86)` | `6919a5fcd80e5693c152c28b7523229b8c28e7dd6b55a94f7477c2938463357a` | `556d0125768ccef38eb841502af1b1b5ca183fea6d30df7181e21ed4ca8d4300` | `a578d0c8160b2c317ba13b01509c7ad764aa10831668d27901bd581ae38b19a7` | `bb6b355c05b83b4e07d831909424e4ac6184c10a9620432fc57a68b2810050f5` |

---

## Журнал исследования и реализации

Правила исторического лога ниже:
1. Не удалять секции предыдущих этапов.
2. Зафиксированные факты относятся к конкретным версиям APK, указанным в секциях.

---

## 0. Общие факты (не менять)

### Проект
- Цель: библиотека-клиент мобильного протокола MAX (не десктопного).
- Rust-проект: workspace `max-rust`
  - crates: `max-cli`, `max-core` (session flow, `session.rs`), `max-proto` (пакеты/opcode/payload), `max-transport-native`
  - spec протокола: `max-rust/docs/protocol.md`
- APK: `MAX 26.43.0` (~117 MB, `buildNumber = 6941`)
- Декомпилированные Java-источники (jadx): локальная распаковка `sources/`
  (.packages обрезаются; искать grep'ом по именам файлов, НЕ читать дерево целиком)

### Ключевые файлы в sources
- `one/me/callssdk/CallsSdkInitializer.java` — класс аттестации:
  - `public final native byte[] initializeSessionSeed(Context, byte[] seed, byte[] deviceId)`
  - `calculateMeta(context, ext, sizeLimit, filterByArch)` — SHA-256 по zip-записям APK
    (фильтр по суффиксу `ext`, опционально только `lib/<abi>/`), используется натив-кодом
  - `calculateMeta$calculateForZip(...)` — обход ZipFile, `readExactly(stream, min(sizeLimit, size))`
- `defpackage/l2a.java` — кэш-обёртка `a(Long callsSeed)`:
  - `ByteBuffer.allocate(8).putLong(seed)` → `CallsSdkInitializer.INSTANCE.initializeSessionSeed(context, seedBytes, deviceIdBytes)`
  - `deviceId` = `rn6.a().getBytes(...)` (строка deviceId приложения)
  - результат кэшируется (`bnk`), считается один раз на seed
- `defpackage/nki.java` — обработчик ответа `SESSION_INIT (6)`:
  - в ответе приходит `callsSeed` (Long)
  - при наличии login-токена вызывает `l2a.a(callsSeed)` и кладёт byte[] в LOGIN (через `d1b`)
- `defpackage/uo0.java` — клиентская сторона AUTH_REQUEST (17) (jadx-декомпиляция сломана, `v()` не выведен — ориентироваться на payload-строители)
- `defpackage/e1b.java` — билдер LOGIN (19): `chatCacheFingerprint` = byte[] из `l2a.a(...)`
- Нативка: `lib/arm64-v8a/libmax.so` (arm64, 743 336 байт, а также `x86_64` / `armeabi-v7a` / `x86`)
  - в .rodata есть строки `"initializeSessionSeed"` и `"(Landroid/content/Context;[B[B)[B"`
  - JNI-регистрация динамическая (RegisterNatives), мнемо-строка рядом с `"Failed to register native methods for QrCodeGenerator"` и `"one/me/sdk/uikit/qr/QrCodeGenerator"`

### Текущее состояние max-rust
- `max-proto/src/payload/session.rs:77` — `callsSeed` парсится из ответа SESSION_INIT, но не используется
- `max-proto/src/payload/auth.rs` — `AuthRequest { phone, type, mode: Option<Vec<u8>> }` — `mode` всегда `None`
- `max-proto/src/payload/auth.rs` — `LoginRequest.chat_cache_fingerprint: Option<Vec<u8>>` — всегда `None`
- `max-core/src/session.rs` — flow: SESSION_INIT → AUTH_REQUEST(17) → AUTH(18) → [AUTH_CONFIRM(23)] → LOGIN(19)

### Диагноз (установлено)
Сервер при отсутствии `mode`/`chatCacheFingerprint` формально возвращает `ResponseOk` на AUTH_REQUEST
(token, code_length: 6), но на стороне антифрода молча не отправляет SMS.
Лечение: воспроизвести нативный `initializeSessionSeed` (integrity-protection модуль,
замаскированный под `one.me.callssdk.CallsSdkInitializer`) и проставить результат в `mode` (AUTH_REQUEST)
и `chatCacheFingerprint` (LOGIN).

### Известная неопределённость
- Точный алгоритм натив-функции неизвестен (нужна RE libmax.so).
- Неизвестно, что именно возвращается: хеш от (seed, deviceId, meta), или blob с метаданными.
- Неизвестно ожидаемый размер/формат byte[] на сервере.

---

## 1. Результат подзадачи 1 (RE нативной initializeSessionSeed)

### Точка входа и регистрация
- Библиотека: `lib/x86_64/libmax.so` (831 928 байт) и `lib/arm64-v8a/libmax.so` (743 336 байт).
- Таблица `JNINativeMethod` в `.data.rel.ro` обнулена в файле; указатели заполняются через `.rela.dyn` (`R_X86_64_RELATIVE` / `R_AARCH64_RELATIVE`).
  - `x86_64`: слоты `0xc9ec0` (`"initializeSessionSeed"` @ `0x1215d`), `0xc9ec8` (`"(Landroid/content/Context;[B[B)[B"` @ `0x12551`), `0xc9ed0` → fn `0x84460`.
  - `arm64`: таблица `0xb4588` → fn `0x715f8` (идентичный трамплин → `0x71274`).
- `0x84460` — трамплин, отбрасывающий `jobject thiz` (`rsi`) и передающий `(env, context, seed, deviceId)` в `0x84110`.

### Вспомогательные функции (`x86_64`)
- `0x84b10` / `0x84ce0` / `0x84d10` / `0x84d30` — JNI-обёртки над `java.security.MessageDigest`:
  - `md_init(env, ctx, "SHA-256")` → `MessageDigest.getInstance("SHA-256")`
  - `md_update(ctx, byteArray)` → `md.update(byte[])`
  - `md_reset(ctx)` → `md.reset()`
  - `md_digest(ctx)` → `md.digest()` (32 байта)
- `0x84470(env, context)` — вычисляет `sigHash` (32 байта):
  - читает `android.os.Build$VERSION.SDK_INT`;
  - вызывает `context.getPackageManager().getPackageInfo(context.getPackageName(), flags)`, где `flags = (SDK_INT >= 28) ? 0x08000000 (GET_SIGNING_CERTIFICATES) : 0x40 (GET_SIGNATURES)`;
  - получает `Signature[]`: при `SDK_INT >= 28` — `pkgInfo.signingInfo.getApkContentsSigners()`, иначе — `pkgInfo.signatures`;
  - создаёт `MessageDigest("SHA-256")`, для каждого `sig` в массиве делает `md.update(sig.toByteArray())` (DER X.509 сертификата), возвращает `md.digest()`.

### Точный псевдокод алгоритма (`0x84110`)
```text
// Вход:
//   context  : Android Context (нужен для APK-подписи и calculateMeta)
//   seed     : byte[8]  (callsSeed.to_be_bytes())
//   deviceId : byte[]   (UTF-8 байты строки deviceId)
// Выход:
//   byte[96] (0x60 байт), либо null при ошибке создания MessageDigest

function initializeSessionSeed(context, seed, deviceId) -> byte[96]:
    // 1. Хеш подписи APK (0x84470)
    sigHash = computeSigHash(context)  // SHA-256(cert_0_der || ... || cert_k_der), 32 байта
    h_sig   = SHA256(sigHash || seed || deviceId)

    // 2. Хеш .so библиотек выбранного ABI (CallsSdkInitializer.calculateMeta)
    //    filterByArch = true -> фильтр по "lib/" + Build.SUPPORTED_ABIS[0] + "/"
    //    sizeLimit    = -1   -> читать каждый .so целиком
    soMeta  = calculateMeta(context, ext=".so", sizeLimit=-1, filterByArch=true)
    h_so    = SHA256(soMeta || seed || deviceId)

    // 3. Хеш первых 20 байт всех .dex файлов (CallsSdkInitializer.calculateMeta)
    //    filterByArch = false -> без фильтра по ABI, splitSourceDirs не обходятся
    //    sizeLimit    = 20 (0x14) -> первые min(20, entry.size) байт каждого .dex
    dexMeta = calculateMeta(context, ext=".dex", sizeLimit=20, filterByArch=false)
    h_dex   = SHA256(dexMeta || seed || deviceId)

    // 4. ВАЖНО — порядок склейки отличается от порядка вычисления!
    //    Вычисляется: h_sig -> h_so -> h_dex
    //    Копируется в выходной массив byte[96]:
    out = byte[96]
    out[0..32]  = h_sig   // [rbp - 0x68] -> offset 0x00
    out[32..64] = h_dex   // r12          -> offset 0x20
    out[64..96] = h_so    // [rbp - 0x30] -> offset 0x40
    return out

function calculateMeta(apkPath, ext, sizeLimit, filterByArch, abi) -> byte[32]:
    md = SHA256.new()
    for zipPath in ([apkPath] + (splitSourceDirs if filterByArch else [])):
        entries = list(ZipFile(zipPath).entries())
        if filterByArch:
            entries = [e for e in entries if e.name.startsWith("lib/" + abi + "/")]
        entries = [e for e in entries if e.name.endsWith(ext)]
        // Компаратор s6((byte) 2) -> ej0.i(a.getName(), b.getName()): лексикографически по возрастанию
        entries.sort(key = e -> e.name)
        for e in entries:
            n = e.size if sizeLimit < 0 else min(sizeLimit, e.size)
            md.update(readExactly(zip.open(e), n))
    return md.digest()
```

### Ключевые выводы для Rust-реализации (подзадача 2)
- **Используются все 3 аргумента:** `context` (подпись + файлы APK), `seed` (8 байт BE), `deviceId` (UTF-8 байты).
- **Нет HMAC/KDF/обфускации/секретных солей:** чистый `SHA-256` с прямой конкатенацией `meta_32 || seed_8 || deviceId_utf8`.
- **Длина выхода:** ровно **96 байт** (`0x60`) = `h_sig (32) || h_dex (32) || h_so (32)`.
- **Критическая деталь порядка:** `h_dex` идёт **вторым** (`32..64`), а `h_so` — **третьим** (`64..96`), несмотря на то что `calculateMeta(".so")` вызывается раньше `calculateMeta(".dex")`.
- **Подпись в `MAX.apk`:** хранится в **APK Signing Block v2/v3** (ID `0x7109871a` / `0xf05368c0`, в `META-INF/` файлов `.RSA` нет), 1 сертификат X.509 DER длиной 966 байт.
- **Эталонные предвычисленные константы для `MAX.apk` (26.43.0, build 6941):**
  - `sigHash`: `1684414033eb263e2c615f8b7df5ed8793850a07656304997fbf07e9e21e1e93`
  - `dexMeta` (`classes.dex`, `classes2.dex`, `classes3.dex` по 20 байт): `95e38e4d3936d32c0f230fd05a31a0d0c5390e90a8176e7251801f72926737b5`
  - `soMeta` (13 `.so` файлов):
    - `arm64-v8a`: `c2ba93a9c696b140045695c5decae2fc753cdc8441e4c51ae5fb798e8f34ebfa`
    - `armeabi-v7a`: `fbec954c4c1d4261fc0ac82d39ac42a9ace1587f3d03ad50e67634e76b4d8374`
    - `x86_64`: `7919259bc664fa5217029dee2110dc0ace289d081e3257bac468d3bcb29a892b`
    - `x86`: `6919a5fcd80e5693c152c28b7523229b8c28e7dd6b55a94f7477c2938463357a`
  - При вычислении из статических констант (`sigHash`, `dexMeta`, `soMeta`) Rust-модуль вообще не обязан читать 117 МБ APK в рантайме (можно поддержать оба режима: расчёт из APK и встроенные константы для `MAX 26.43.0`).

---

## 2. Результат подзадачи 2 (Rust-модуль max-integrity)

- Добавлен крейт `crates/max-integrity` (подключён в workspace `Cargo.toml`, зависимости: `sha2`, `thiserror`, опциональная фича `apk` с `zip` — по умолчанию включена).
- `crates/max-integrity/src/lib.rs`:
  - `IntegrityBaseline { sig_hash: [u8; 32], dex_meta: [u8; 32], so_meta: [u8; 32] }`.
  - Встроенные эталонные константы `IntegrityBaseline::for_max_26_43_0(abi)` (`arm64-v8a`, `armeabi-v7a`, `x86_64`, `x86`) и `max_26_43_0_arm64()` (совпадает с `UserAgent::default_android()`).
  - `compute_session_seed(calls_seed: i64, device_id: &str) -> [u8; 96]` и `compute_session_seed_raw(seed, device_id) -> [u8; 96]`: вычисляет `h_sig || h_dex || h_so` в точном порядке `libmax.so` (`0x84110`).
- `crates/max-integrity/src/apk.rs` (под `#[cfg(feature = "apk")]`):
  - Парсер **APK Signing Block** (`APK Sig Block 42`, v3 `0xf05368c0` с fallback на v2 `0x7109871a`) — извлекает X.509 DER-сертификаты подписанта и считает `sig_hash`.
  - Порт `calculateMeta(base_apk, split_apks, ext, size_limit, filter_by_arch, abi)` с лексикографической сортировкой zip-записей по возрастанию имени.
  - `IntegrityBaseline::from_apk(path, abi)` / `from_apks(...)`.
- Тесты (`cargo test -p max-integrity`): 3/3 OK, включая живую сверку `from_apk("<path-to-apk>", abi)` по всем 4 ABI против встроенных констант.

---

## 3. Результат подзадачи 3 (интеграция в max-core/max-cli)

- **`max-proto` (`crates/max-proto/src/payload/auth.rs`) — критический фикс сериализации:**
  - По `hbo.L` в APK массивы `byte[]` упаковываются как MessagePack **bin** (`0xC4`/`0xC5`/`0xC6`), тогда как стандартный `serde` сериализовал `Option<Vec<u8>>` как массив чисел (`array`).
  - Добавлен адаптер `opt_msgpack_bytes` (`serialize_bytes` / `deserialize_bytes`) для `AuthRequest.mode`, `LoginRequest.chat_cache_fingerprint` и `LoginExperiments.chats_count_groups`.
  - Добавлен тест `integrity_blobs_encode_as_msgpack_bin8`, проверяющий наличие `0xC4 0x60` в сыром MessagePack payload.
- **`max-core` (`crates/max-core/src/session.rs`):**
  - Подключён `max-integrity` с `default-features = false` (сохранён чистый sans-I/O без файловой системы и ZIP).
  - `MobileSession` хранит `integrity: IntegrityBaseline` (по умолчанию подбирается по `record.user_agent.arch`), `calls_seed: Option<i64>` из ответа `SESSION_INIT (6)` и кэш `cached_attestation: Option<(i64, [u8; 96])>` (аналог `l2a.java`, сбрасывается при `on_connected`/`on_disconnected`).
  - Автоматически заполняет `AuthRequest.mode` и `LoginRequest.chat_cache_fingerprint` 96-байтным блобом при наличии `calls_seed`.
  - Добавлены `MobileSession::with_integrity`, `set_integrity`, `calls_seed()`; тест `handshake_ping_and_checkpoint_survive_restart` проверяет точное совпадение `mode` и `chat_cache_fingerprint`.
- **`max-proto` (`crates/max-proto/src/payload/session.rs`) & `max-core` (`crates/max-core/src/traits.rs`, `session.rs`) — выравнивание `SESSION_INIT (6)` с реальным APK (`hyl.java`, `rn6.java`, `c7d.java`, `f5o.java`):**
  - `osVersion`: `"Android 14"` (было `"14"`), `deviceLocale`: `"ru"` (было `"ru_RU"`), `deviceName`: `"Google Pixel 8"` (было `"Pixel 8"`), `screen`: `"420dpi 420dpi 1080x2400"` (было невозможным `"xxhdpi 420dpi 1080x2400"`), `pushDeviceType`: `Some("GCM")`.
  - `deviceId`: 16-символьный lowercase hex (`ANDROID_ID`, было UUIDv4), `clientSessionId`: `1` (счётчик, было timestamp), `mt_instanceid`: `Some(UUIDv4)`.
- **`max-cli` ([src/main.rs](https://github.com/MaxRust-Labs/max-cli/blob/main/src/main.rs)):**
  - Добавлен опциональный флаг `--apk <PATH>` для динамического расчёта `IntegrityBaseline::from_apk` под `user_agent.arch`; без флага используются встроенные константы MAX 26.43.0.
- Проверка всего workspace: `cargo test --workspace` — 13/13 тестов пройдены без предупреждений.

---

## 4. Результат подзадачи 4 (E2E проверка: реальная SMS + 2FA + LOGIN)

- **Статус: ПОЛНОСТЬЮ ПРОЙДЕНО (E2E от `SESSION_INIT` до `LOGIN OK` с загрузкой чатов и конфига).**
- Полная цепочка в `max-cli`:
  1. `SESSION_INIT (6)` → `OK` (`callsSeed`).
  2. `AUTH_REQUEST (17)` с 96-байтным `mode` (`bin8`) → `OK`, **реальная SMS доставлена**.
  3. `AUTH (18)` с SMS-кодом → `OK`, получен `passwordChallenge` (`trackId`, `hint`, `email`, `config`).
  4. `AUTH_LOGIN_CHECK_PASSWORD (115)` (`trackId`, `password`) → `OK`, получен долгоживущий `LOGIN`-токен и профиль; токен сохранён в `max.session.json`.
  5. `LOGIN (19)` с 96-байтным `chatCacheFingerprint` (`bin8`) → **`LOGIN OK`**, сервер отдал список чатов, последние сообщения и конфиг.
- Также реализована поддержка 2FA-логина в `max-proto` (`PasswordChallenge`, `AuthLoginCheckPasswordRequest`, `AuthLoginCheckPasswordResponse`), `max-core` (`AuthCheckpoint::AwaitingPassword`, `submit_auth_password`) и `max-cli` (`cargo test --workspace` — 15/15 OK).
- Повторные запуски теперь работают сразу через `cargo run -p max-cli -- login` без повторной SMS.

---

## 5. Обновление до MAX 26.44.0 (build 6948)

- **APK:** `MAX 26.44.0` (`versionName = "26.44.0"`, `versionCode = 6948`).
- **Проверка изменений протокола и аттестации:**
  - `one/me/callssdk/CallsSdkInitializer.java` и `defpackage/sfa.java` (бывш. `l2a.java`): алгоритм расчёта `initializeSessionSeed` без изменений.
  - `lib/arm64-v8a/libmax.so` (743 336 байт) и `lib/x86_64/libmax.so` (831 928 байт): размеры и JNI-регистрация `initializeSessionSeed` (`0x1215d` / `0x12551`) совпадают с 26.43.0.
  - Таблица опкодов `defpackage/pwe.java` (бывш. `cfe.java`): ровно 192 опкода, 0 добавленных/удалённых относительно 26.43.0.
  - Фрейминг `d4f.java` / `y0.java` (`ver = 10`, LZ4/Zstd), `SESSION_INIT` (`s7j.java` / `u7j.java`), `AUTH_REQUEST` (`iq0.java` / `jq0.java`), `AUTH` (`xp0.java` / `kp0.java`), `AUTH_CONFIRM` (`np0.java`), `AUTH_LOGIN_CHECK_PASSWORD` (`n4m.java`), `LOGIN` (`seb.java` / `anf.java`) и корневые сертификаты Минцифры в `res/raw/` — без структурных изменений.
  - `UserAgent` (`xnm.java` / `znm.java`): `appVersion = "26.44.0"`, `buildNumber = 6948`.
- **Эталонные предвычисленные константы для `MAX (1).apk` (26.44.0, build 6948):**
  - `sigHash` (тот же сертификат X.509 DER, 966 байт): `1684414033eb263e2c615f8b7df5ed8793850a07656304997fbf07e9e21e1e93`
  - `dexMeta` (`classes.dex`, `classes2.dex`, `classes3.dex` по 20 байт): `2f039d2ff36dbddb6b84f54256ec78e168d99651d07cfbd8295d3e86449ad6e1`
  - `soMeta` (13 `.so` файлов):
    - `arm64-v8a`: `fbdc98bcc4c558a0f1c9f628af8510de03507c71f3611b31c12136ef5d336685`
    - `armeabi-v7a`: `97cfebb2c4efbeee179ab8b0dab3af5eafdaade4355e71e1953419b3cb99f8d9`
    - `x86_64`: `99ba3ad802e2fd2270ebe69c269e83aa708df4f3d86f3c78f6a889179bf05d01`
    - `x86`: `556d0125768ccef38eb841502af1b1b5ca183fea6d30df7181e21ed4ca8d4300`
- **Изменения в крейтах:**
  - `max-integrity`: добавлены константы и методы `for_max_26_44_0`, `max_26_44_0_arm64`, `for_app_version`, `latest_for_abi`, `latest_arm64` (при сохранении `26.43.0`), `Default` переведён на `26.44.0`.
  - `max-proto`: `MAX_APP_VERSION = "26.44.0"`, `MAX_BUILD_NUMBER = 6948`, добавлен `UserAgent::with_app_version`.
  - `max-core`: `MobileSession::new` подбирает baseline по `(user_agent.app_version, user_agent.arch)`.
  - `max-client`: при загрузке сохранённой сессии версии `26.43.0` (если не задан кастомный `--apk` или `integrity`) `MaxClientBuilder` автоматически обновляет `user_agent` до `26.44.0` (`6948`).

## 6. MAX 26.45.0 (build 6960)

| ABI / metadata | 26.44.1 (6954) | 26.45.0 (6960) |
|---|---|---|
| `sigHash` | `1684414033eb263e2c615f8b7df5ed8793850a07656304997fbf07e9e21e1e93` | `1684414033eb263e2c615f8b7df5ed8793850a07656304997fbf07e9e21e1e93` |
| `dexMeta` | `2aadc7ce557b7f18d9ac5bbe6a7025db03a8b09815b42137a22d4ac1edd8b115` | `675258d5a39dd159bd84fa08bbbb826638717515328afe611df6215218bca7f2` |
| `soMeta (arm64-v8a)` | `47c8190beb577ef74fecfc9d69908f792aa65606033df8e73a7cebcbe886c921` | `c786c1cc1da182d8770663d784915432847821ef8101cf3bc4cd9f0eeffd5789` |
| `soMeta (armeabi-v7a)` | `b6bf1b42b27417216447ebe8927b304a629e321cc87061f613e47cac20492937` | `9412ac2bfc2b0cdf0581c9ded0dce806d6764c9e9053392372e813dab0c03f58` |
| `soMeta (x86_64)` | `73afca8bfe6b1e993749bc0dfe99905b6dff9aed10f55add9538bc8d06209596` | `38e8e86bb5a6d4797a0f150d5dbb088b99f0e8c098b34b57e1eda9b28fb6fd28` |
| `soMeta (x86)` | `a578d0c8160b2c317ba13b01509c7ad764aa10831668d27901bd581ae38b19a7` | `bb6b355c05b83b4e07d831909424e4ac6184c10a9620432fc57a68b2810050f5` |
