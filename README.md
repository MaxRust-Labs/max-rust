<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="./docs/assets/banner-dark.svg" />
    <source media="(prefers-color-scheme: light)" srcset="./docs/assets/banner-light.svg" />
    <img alt="max-rust banner" src="./docs/assets/banner-dark.svg" width="100%" />
  </picture>
</p>

[Road to 1.0.0](https://github.com/MaxRust-Labs/max-rust/blob/main/ROADMAP.md) · [Milestone](https://github.com/MaxRust-Labs/max-rust/milestone/1) · [All roadmaps](https://github.com/MaxRust-Labs/.github/blob/main/ROADMAP.md)

<p align="center">
  <strong>English</strong> · <a href="./docs/README.md">Русская версия</a> &nbsp;·&nbsp; <a href="./docs/architecture.md">Architecture</a> &nbsp;·&nbsp; <a href="./docs/protocol.md">Protocol Spec</a> &nbsp;·&nbsp; <a href="./docs/cookbook.md">Cookbook</a>
</p>

Modular, async, type-safe Rust SDK with a `sans-I/O` protocol core for the native **MAX** binary mobile protocol (`26.45.0`, `buildNumber = 6960`, `ver = 10`). [MAX 26.45 SDK examples](./docs/max-26.45.md)

Direct `TCP + TLS` binary transport (`LZ4`/`Zstd` + `MessagePack`) — no headless browser, no WebSocket wrappers, and no fragile web scraping.

> [!IMPORTANT]
> **Disclaimer & Non-Affiliation**
>
> `max-rust` is an independent, unofficial open-source project created for research and engineering purposes via protocol analysis.
> **The authors and project are not affiliated with, sponsored by, or endorsed by VK, MAX, or Communication Platform LLC.**
> All trademarks belong to their respective owners. Use at your own risk.

---

## Highlights

- **Native binary transport (`ver = 10`):** raw `TCP + TLS` (`TLSv1.2`/`1.3`, `TCP_NODELAY`), 10-byte big-endian frame headers, `LZ4` / `Zstd` payload compression, and `MessagePack` serialization with proper `bin` encoding for `byte[]` fields and lenient response deserializers.
- **Session seed attestation (`max-integrity`):** built-in `CallsSdkInitializer.initializeSessionSeed` constants for MAX `26.43.0` / `26.44.0` / `26.44.1` / `26.45.0` across 4 ABIs (`arm64-v8a`, `armeabi-v7a`, `x86_64`, `x86`), plus dynamic extraction directly from an `.apk` (`.apk_integrity(...)`).
- **Resilient networking (`max-transport-native`):** bundled Russian Ministry of Digital root CAs, `SOCKS5` / `HTTP CONNECT` proxying, fallback endpoint chains, and configurable reconnect backoff.
- **Ergonomic async SDK (`max-client`):** lightweight `Clone` handle `MaxClient`, 11 domain APIs (`auth`, `messages`, `chats`, `contacts`, `folders`, `polls`, `sessions`, `media`, `stickers`, `stories`, `calls`), broadcast `Update` stream, automatic `NOTIF_MESSAGE` ACK, keepalive `PING`, in-memory `ClientCache`, and typed `raw_rpc::<Req, Resp>` for all **192 opcodes**.
- **Optional Cargo features:** `sqlite` (`sqlx` cache, outbox, E2EE keys), `media` + `media-encode` (`ffmpeg` Opus voice & `384x384` MP4 video notes), `e2ee` (`X25519` + `HKDF-SHA256` + `ChaCha20-Poly1305`), `webrtc` (`CallMediaEngine`), and `proxy`.
- **Clean `sans-I/O` core (`max-core`):** pluggable into custom event loops, transports, or FFI targets without Tokio.

---

## Workspace Crates

| Crate | Purpose |
| :--- | :--- |
| [`max-proto`](./crates/max-proto) | Wire framing, `MessagePack` serialization, 192 opcodes, and protocol payloads |
| [`max-integrity`](./crates/max-integrity) | 96-byte `initializeSessionSeed` attestation & APK Signing Block v2/v3 parser |
| [`max-core`](./crates/max-core) | Pure `sans-I/O` `MobileSession` state machine and session traits |
| [`max-transport-native`](./crates/max-transport-native) | Async `TCP + TLS` transport, bundled root CAs, and `SOCKS5` / `HTTP CONNECT` |
| [`max-client`](./crates/max-client) | High-level async `MaxClient`, actor runtime, cache, SQLite, media, E2EE, calls |

---

## 60-Second Quick Start

Applications · [MaxCLI](https://github.com/MaxRust-Labs/max-cli) · [MaxGram / UniFFI](https://github.com/MaxRust-Labs/max-android)

### Use the SDK

[MaxRust 0.95.0](CHANGELOG.md) adds [0.86.0 `UnifiedSearchSession` (`SEARCH-01–05`), 0.87.0 `MessageComposer` (`COMPOSE-01–05`), 0.88.0 `CapabilityEvaluator` (`CAP-01–05`), 0.89.0 `OperationTracker` (`PROGRESS-01–05`), 0.90.0 `SessionLeaseManager` (`LEASE-01–05`), 0.91.0 `AccountGroup` (`GROUP-01–05`), 0.92.0 `ExternalEventEnvelope` (`EVENT-01–05`), 0.93.0 `JournalSinkBridge` (`SINK-01–05`), 0.94.0 `MessageBridgeEngine` (`BRIDGE-01–05`), and 0.95.0 `ChatArchiveExporter` (`ARCHIVE-01–05`)](docs/roadmap/0.95.0.md). The example pins the SDK revision so it also works before the release tag is published.

```toml
[dependencies]
max-client = { git = "https://github.com/MaxRust-Labs/max-rust.git", version = "=0.95.0", rev = "936ab45" }
tokio = { version = "1", features = ["full"] }
```

```rust,no_run
use max_client::{MaxClient, SendMessageBuilder, Update};
use tokio::sync::broadcast::error::RecvError;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Requires an existing session file created via `--example login` (or `connect_for_auth()`).
    let client = MaxClient::builder()
        .json_store("max.session.json")
        .connect()
        .await?;

    let mut updates = client.subscribe();
    let my_id = client.cache().read().unwrap().my_id;

    loop {
        let notif = match updates.recv().await {
            Ok(Update::NewMessage(notif)) => notif,
            Ok(Update::SessionExpired) => {
                return Err("Session expired; sign in again".into());
            }
            Ok(_) => continue,
            Err(RecvError::Lagged(skipped)) => {
                eprintln!("Missed {skipped} updates; reconciling cache...");
                if let Err(err) = client.reconcile_after_lag(None).await {
                    eprintln!("Failed to reconcile after lag: {err}");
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
                eprintln!("Failed to react: {err}");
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
                eprintln!("Failed to send reply: {err}");
            }
        }
    }

    Ok(())
}
```

> **First run (creating `max.session.json`)**
> `.connect()` expects an existing session file:
> - **Using `max-client` as a dependency (no repo clone needed):** call `.connect_for_auth()` on first start inside your own `main.rs` (see the SMS/2FA snippet in [cookbook.md](./docs/cookbook.md#1-подключение-и-интерактивная-авторизация-в-коде)), or create the session file with [MaxCLI](https://github.com/MaxRust-Labs/max-cli).
> - **Working from a cloned `max-rust` repo:** run `cargo run -p max-client --example login -- max.session.json`.

Runnable examples (from a cloned `max-rust` repository) in [`crates/max-client/examples`](./crates/max-client/examples):
- `cargo run -p max-client --example login -- max.session.json` — interactive SMS / 2FA sign-in
- `cargo run -p max-client --example list_chats -- max.session.json` — print `my_id` and cached chat IDs
- `cargo run -p max-client --example echo_bot -- max.session.json` — reacts `👍` and replies `pong!` to `!ping` in Saved Messages
- `cargo run -p max-client --example commands_bot -- max.session.json` — `/ping` and `/help` bot (optional `MAX_CHAT_ID`)
- `cargo run -p max-client --example concurrent_bot -- max.session.json` — concurrent handlers via `tokio::spawn` + `Semaphore`
- `cargo run -p max-client --example dump_chats_and_folders -- max.session.json` — dump contacts, folders, and active sessions

---

## Client configuration and feature limits

See [0.2.0 limits, compatibility and migration](docs/sdk-0.2.md).

The [builder](./crates/max-client/src/config.rs) uses an in-memory store unless you select another one. The default `json-store` feature makes `json_store()` available; it does not create a file by itself.

| What you can configure | Builder methods | Required feature |
| --- | --- | --- |
| Store supplied by the caller | `store`, `store_arc` | None |
| Connection, request, and keepalive timeouts | `connect_timeout`, `request_timeout`, `keepalive_interval` | None |
| Automatic reconnect and backoff | `auto_reconnect`, `reconnect_backoff`, `max_reconnect_attempts` | None |
| Cache, command, update and database capacities | `resource_profile(ResourceProfile::Compact)` | Database writer requires `sqlite` |
| Connector supplied by the caller | `connector`, `connector_arc` | None |
| JSON file storage | `json_store` | `json-store` (enabled by default) |
| SQLite storage | `sqlite_store`, `sqlite_path` | `sqlite` |
| Proxy configuration | `proxy`, `proxy_url` | `proxy` |

The `full` feature enables every optional `max-client` feature. By default, only `json-store` is enabled. Optional APIs are separate from builder settings. Enable `media` for upload helpers and `media-encode` for encoding helpers that invoke FFmpeg at runtime. Methods that encode and upload in one call need both flags. The [cookbook](./docs/cookbook.md) has configuration and media examples, and the [mock client tests](./crates/max-client/tests/mock_client.rs) demonstrate a caller-supplied connector without a live service.

A successful standalone build verifies SDK integration, not compatibility with the current live service. See the [release checks](./ROADMAP.md) for what still requires live verification.

## Documentation

| Document | Contents |
| :--- | :--- |
| [docs/README.md](./docs/README.md) | Russian overview & quick start |
| [docs/cookbook.md](./docs/cookbook.md) | SDK recipes, auth flows, media, SQLite, E2EE, `raw_rpc` |
| [docs/architecture.md](./docs/architecture.md) | Crate graph, Cargo features, `ActorRuntime` data flow, APK update guide |
| [docs/protocol.md](./docs/protocol.md) | `ver = 10` wire spec, `LZ4`/`Zstd`, `MessagePack` nuances, 192 opcodes |
| [docs/INTEGRITY_NOTES.md](./docs/INTEGRITY_NOTES.md) | `initializeSessionSeed` analysis & reference hashes (`26.43.0` / `26.44.0` / `26.44.1` / `26.45.0`) |

---

## Try it without a MAX account

[This integration test](./crates/max-client/tests/mock_client.rs#L125-L187) runs the real client against an in-memory server. It sends folder and session requests concurrently, then replies in reverse order. The test checks that each caller gets the right result. No MAX account or connection to MAX is required.

```sh
cargo test -p max-client --test mock_client session_init_login_and_out_of_order_concurrent_rpcs
```

## Build & Verification

```sh
cargo test --workspace
cargo test --workspace --examples
cargo clippy --workspace --all-targets -- -D warnings
cargo clippy -p max-client --all-features --all-targets -- -D warnings
```

## License

Dual-licensed under [MIT](./LICENSE-MIT) or [Apache-2.0](./LICENSE-APACHE), at your option.
