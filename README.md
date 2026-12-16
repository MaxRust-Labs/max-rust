<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="./docs/assets/banner-dark.svg" />
    <source media="(prefers-color-scheme: light)" srcset="./docs/assets/banner-light.svg" />
    <img alt="max-rust banner" src="./docs/assets/banner-dark.svg" width="100%" />
  </picture>
</p>

[0.2.0 roadmap](https://github.com/MaxRust-Labs/max-rust/blob/main/ROADMAP.md) · [Milestone](https://github.com/MaxRust-Labs/max-rust/milestone/1) · [All roadmaps](https://github.com/MaxRust-Labs/.github/blob/main/ROADMAP.md)


<p align="center">
  <strong>English</strong> · <a href="./docs/README.md">Русская версия</a> &nbsp;·&nbsp; <a href="./docs/architecture.md">Architecture</a> &nbsp;·&nbsp; <a href="./docs/protocol.md">Protocol Spec</a> &nbsp;·&nbsp; <a href="./docs/cookbook.md">Cookbook</a>
</p>

Modular, async, type-safe Rust SDK, `sans-I/O` protocol core, and Ratatui terminal client for the native **MAX** binary mobile protocol (`26.45.0`, `buildNumber = 6960`, `ver = 10`). [MAX 26.45 SDK examples](./docs/max-26.45.md)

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
- **Session seed attestation (`max-integrity`):** built-in `CallsSdkInitializer.initializeSessionSeed` constants for MAX `26.43.0` / `26.44.0` / `26.44.1` / `26.45.0` across 4 ABIs (`arm64-v8a`, `armeabi-v7a`, `x86_64`, `x86`), plus dynamic extraction directly from an `.apk` (`--apk` / `.apk_integrity(...)`).
- **Resilient networking (`max-transport-native`):** bundled Russian Ministry of Digital root CAs, `SOCKS5` / `HTTP CONNECT` proxying, fallback endpoint chains, and configurable reconnect backoff.
- **Ergonomic async SDK (`max-client`):** lightweight `Clone` handle `MaxClient`, 11 domain APIs (`auth`, `messages`, `chats`, `contacts`, `folders`, `polls`, `sessions`, `media`, `stickers`, `stories`, `calls`), broadcast `Update` stream, automatic `NOTIF_MESSAGE` ACK, keepalive `PING`, in-memory `ClientCache`, and typed `raw_rpc::<Req, Resp>` for all **192 opcodes**.
- **Optional Cargo features:** `sqlite` (`sqlx` cache, outbox, E2EE keys), `media` + `media-encode` (`ffmpeg` Opus voice & `384x384` MP4 video notes), `e2ee` (`X25519` + `HKDF-SHA256` + `ChaCha20-Poly1305`), `webrtc` (`CallMediaEngine`), and `proxy`.
- **Clean `sans-I/O` core (`max-core`):** pluggable into custom event loops, transports, or FFI targets without Tokio.
- **Terminal messenger (`max-cli tui`):** interactive Ratatui client with history, replies, edits, deletes, reactions, search, and mouse support.

---

## Workspace Crates

| Crate | Purpose |
| :--- | :--- |
| [`max-proto`](./crates/max-proto) | Wire framing, `MessagePack` serialization, 192 opcodes, and protocol payloads |
| [`max-integrity`](./crates/max-integrity) | 96-byte `initializeSessionSeed` attestation & APK Signing Block v2/v3 parser |
| [`max-core`](./crates/max-core) | Pure `sans-I/O` `MobileSession` state machine and session traits |
| [`max-transport-native`](./crates/max-transport-native) | Async `TCP + TLS` transport, bundled root CAs, and `SOCKS5` / `HTTP CONNECT` |
| [`max-client`](./crates/max-client) | High-level async `MaxClient`, actor runtime, cache, SQLite, media, E2EE, calls |
| [`max-cli`](./crates/max-cli) | CLI subcommands (`probe`, `auth`, `login`, `tui`, etc.) and Ratatui TUI |
| [`max-android-ffi`](./crates/max-android-ffi) | UniFFI bridge bindings for native mobile targets |

---

## 60-Second Quick Start

### Try the CLI & TUI

```sh
# 1. Verify TCP+TLS + SESSION_INIT + PING against api2.oneme.ru:443
cargo run -p max-cli -- probe

# 2. Authenticate via SMS code (and 2FA password if enabled); saves max.session.json
cargo run -p max-cli -- auth --phone +79990001122

# 3. Launch the terminal messenger
cargo run -p max-cli -- tui
```

### Use `max-client` in Rust

```toml
[dependencies]
max-client = { git = "https://github.com/stipic159/max-rust" }
tokio = { version = "1", features = ["full"] }
```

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

    while let Ok(update) = updates.recv().await {
        if let Update::NewMessage(notif) = update {
            let is_saved = notif.chat_id == 0
                || notif
                    .chat
                    .as_ref()
                    .map(|c| c.is_saved_messages(my_id))
                    .unwrap_or(false);

            if is_saved && notif.message.text.trim() == "!ping" {
                let _ = client.messages().react(notif.chat_id, notif.message.id, "👍").await;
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

Runnable examples in [`crates/max-client/examples`](./crates/max-client/examples):
- `cargo run -p max-client --example echo_bot -- max.session.json`
- `cargo run -p max-client --example dump_chats_and_folders -- max.session.json`

---

## Documentation

| Document | Contents |
| :--- | :--- |
| [docs/README.md](./docs/README.md) | Russian overview & quick start |
| [docs/cookbook.md](./docs/cookbook.md) | SDK recipes, auth flows, media, SQLite, E2EE, `raw_rpc`, CLI & TUI shortcuts |
| [docs/architecture.md](./docs/architecture.md) | Crate graph, Cargo features, `ActorRuntime` data flow, APK update guide |
| [docs/protocol.md](./docs/protocol.md) | `ver = 10` wire spec, `LZ4`/`Zstd`, `MessagePack` nuances, 192 opcodes |
| [docs/INTEGRITY_NOTES.md](./docs/INTEGRITY_NOTES.md) | `initializeSessionSeed` analysis & reference hashes (`26.43.0` / `26.44.0` / `26.44.1` / `26.45.0`) |

---

## Build & Verification

```sh
cargo test --workspace
cargo test --workspace --examples
cargo clippy --workspace --all-targets -- -D warnings
cargo clippy -p max-client --all-features --all-targets -- -D warnings
```

## License

Dual-licensed under [MIT](./LICENSE-MIT) or [Apache-2.0](./LICENSE-APACHE), at your option.
