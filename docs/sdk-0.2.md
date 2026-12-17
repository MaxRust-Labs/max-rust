# Mobile SDK 0.2.0

Use the [builder and feature matrix](../README.md) with a single Git tag for all five crates. The default feature enables JSON file storage. The builder still starts in memory. MaxGram uses sqlite, media, proxy and e2ee without defaults. MaxCLI also uses media-encode and JSON. FFmpeg is an external dependency for encoding. WebRTC offer/answer tests do not establish end-to-end Mobile call compatibility.

## Upgrade

- Both examples shipped in 0.1.1 remain unchanged. Consumer code constructing ClientConfig or ClientCache literals should use ..Default::default() for new fields. Match non-exhaustive ClientError with a wildcard.
- The [Mobile constants](../crates/max-proto/src/payload/session.rs) define the current version, build and legacy allowlist. On load, 26.43.0, 26.44.0 and 26.44.1 move to 26.45.0 build 6960 once. An explicit baseline or APK configuration suppresses migration. Other versions are preserved. No new JSON keys or SQLite schema reset are required.
- Existing stores remain private application data. The live example reads an explicitly supplied session into memory and checks login and a populated chat cache. It never writes the supplied file. Keep live accounts out of CI.

## Runtime contracts

| ResourceProfile | Confirmed messages per chat | Command, in-flight, broadcast and SQLite writer capacities (each) |
|---|---:|---:|
| Compact | 128 | 128 |
| Standard (default) | 512 | 512 |
| Desktop | 2048 | 2048 |

Limits count entries, not bytes. Pending local messages, the number of chats and the durable outbox are outside this bound. Page older history through SQLite or the history API. The SQLite writer applies backpressure. A slow broadcast subscriber must handle Lagged and resynchronize. ClientError::Overloaded means the command was refused before dispatch. A caller timeout does not prove a sent operation failed. Reconcile by cid before retrying. Malformed typed RPC responses report only the opcode.

Connect timeout defaults to 15 seconds and request timeout to 20 seconds. Dropping initial connect aborts its actor. Dropping an in-flight call cannot undo server work. Shutdown waits for command receiver closure. Automatic retries use 1, 2, 5 and then 10 second delays by default. max_reconnect_attempts limits consecutive retries after a working session, zero disables them and the default allows continued reconnect. Use a fresh connect after exhaustion.

## Verification

Run cargo test --workspace --locked, cargo check --workspace --examples --locked and the optional feature suite in [CI](../.github/workflows/ci.yml). CI covers Linux, Windows, macOS, Android arm64 and a standalone consumer. MaxServer currently contains documentation only, so no server binary is available for integration testing.

Windows snapshot, same machine and shared warmed target, one no-op check per revision. Commands use cargo check --offline --locked -p max-client --no-default-features -j 3 and cargo tree with normal edges, unique package lines including the root. Timings include Cargo startup and are not clean-build speedups.

| Version | Normal packages | Warm check |
|---|---:|---:|
| 0.1.1 | 97 | 0.77 s |
| 0.1.2 | 97 | 0.52 s |
| 0.2.0 | 92 | 0.73 s |
