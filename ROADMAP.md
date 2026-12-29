[English](ROADMAP.md) · [Русский](ROADMAP.ru.md) · [All roadmaps](https://github.com/MaxRust-Labs/.github/blob/main/ROADMAP.md) · [0.2.0 · archive](https://github.com/MaxRust-Labs/max-rust/milestone/1)

# MaxRust · Road to 1.0.0

Standalone Rust SDK for MAX Mobile. MaxGram and MaxCLI use it directly. Official MAX, SDK and application versions change independently.

**[v0.100.0](CHANGELOG.md)** · [0.2.0](docs/sdk-0.2.md) · [MaxGram](https://github.com/MaxRust-Labs/max-android/blob/main/ROADMAP.md)

A shared topic links related checks. The SDK milestone does not set a minimum dependency version. Test the pinned tag first. MaxGram releases independently. Keep the SDK tag and Cargo.lock unchanged for UI, navigation and local state changes. If Rust already supports the operation, extend the bridge in max-android and rebuild Kotlin bindings and .so from one revision. A new MaxRust tag is needed only for a confirmed SDK gap or defect with no suitable existing tag.

Steps below are planned increments leading to each minor. Tags identify releases. An urgent SDK fix can shift SDK steps independently.

| Steps | MaxRust | MaxGram |
|---|---|---|
| 0.1.2–0.1.9 | [0.2.0 · Mobile SDK](docs/roadmap/0.2.0.md) | [0.2.0](https://github.com/MaxRust-Labs/max-android/blob/main/docs/roadmap/0.2.0.md) |
| 0.2.1–0.2.6 | [0.3.0 · Reliable messaging](docs/roadmap/0.3.0.md) | [0.3.0](https://github.com/MaxRust-Labs/max-android/blob/main/docs/roadmap/0.3.0.md) |
| 0.3.1–0.3.5 | [0.4.0 · Chats and folders](docs/roadmap/0.4.0.md) | [0.4.0](https://github.com/MaxRust-Labs/max-android/blob/main/docs/roadmap/0.4.0.md) |
| 0.4.1–0.4.5 | [0.5.0 · Message semantics](docs/roadmap/0.5.0.md) | [0.5.0](https://github.com/MaxRust-Labs/max-android/blob/main/docs/roadmap/0.5.0.md) |
| 0.5.1–0.5.5 | [0.6.0 · File transfers](docs/roadmap/0.6.0.md) | [0.6.0](https://github.com/MaxRust-Labs/max-android/blob/main/docs/roadmap/0.6.0.md) |
| 0.6.1–0.6.5 | [0.7.0 · Voice and interactive messages](docs/roadmap/0.7.0.md) | [0.7.0](https://github.com/MaxRust-Labs/max-android/blob/main/docs/roadmap/0.7.0.md) |
| 0.7.1–0.7.6 | [0.8.0 · Search and contacts](docs/roadmap/0.8.0.md) | [0.8.0](https://github.com/MaxRust-Labs/max-android/blob/main/docs/roadmap/0.8.0.md) |
| 0.8.1–0.8.5 | [0.9.0 · Groups and channels](docs/roadmap/0.9.0.md) | [0.9.0](https://github.com/MaxRust-Labs/max-android/blob/main/docs/roadmap/0.9.0.md) |
| 0.9.1–0.9.5 | [0.10.0 · Connection lifecycle](docs/roadmap/0.10.0.md) | [0.10.0](https://github.com/MaxRust-Labs/max-android/blob/main/docs/roadmap/0.10.0.md) |
| 0.10.1–0.10.5 | [0.11.0 · Sessions and privacy](docs/roadmap/0.11.0.md) | [0.11.0](https://github.com/MaxRust-Labs/max-android/blob/main/docs/roadmap/0.11.0.md) |
| 0.11.1–0.11.6 | [0.12.0 · Calls and stories](docs/roadmap/0.12.0.md) | [0.12.0](https://github.com/MaxRust-Labs/max-android/blob/main/docs/roadmap/0.12.0.md) |
| 0.12.1–0.12.5 | [0.13.0 · SDK stabilization](docs/roadmap/0.13.0.md) | [0.13.0](https://github.com/MaxRust-Labs/max-android/blob/main/docs/roadmap/0.13.0.md) |
| 0.13.1–0.13.5 | [0.14.0 · Chats, gallery and deleted ranges](docs/roadmap/0.14.0.md) | — |
| 0.14.1–0.14.4 | [0.15.0 · Pins and comment threads](docs/roadmap/0.15.0.md) | — |
| 0.15.1–0.15.4 | [0.16.0 · Polls, link previews and moderation](docs/roadmap/0.16.0.md) | — |
| 0.16.1–0.16.3 | [0.17.0 · Stories and stickers](docs/roadmap/0.17.0.md) | — |
| 0.17.1–0.17.4 | [0.18.0 · Contacts, recommendations and bots](docs/roadmap/0.18.0.md) | — |
| 0.18.1–0.18.3 | [0.19.0 · Call history sync and media streams](docs/roadmap/0.19.0.md) | — |
| 0.19.1–0.19.4 | [0.20.0 · Recovery and compatibility](docs/roadmap/0.20.0.md) | — |
| 0.20.1–0.20.5 | [0.21.0 · Mentions](docs/roadmap/0.21.0.md) | — |
| 0.21.1–0.21.4 | [0.22.0 · Common chats](docs/roadmap/0.22.0.md) | — |
| 0.22.1–0.22.5 | [0.23.0 · Message statistics](docs/roadmap/0.23.0.md) | — |
| 0.23.1–0.23.6 | [0.24.0 · Photo URL refresh](docs/roadmap/0.24.0.md) | — |
| 0.24.1–0.24.5 | [0.25.0 · Organizations](docs/roadmap/0.25.0.md) | — |
| 0.25.1–0.25.5 | [0.26.0 · Live stream metadata](docs/roadmap/0.26.0.md) | — |
| 0.26.1–0.26.3 | [0.27.0 · Banners](docs/roadmap/0.27.0.md) | — |
| 0.27.1–0.27.4 | [0.28.0 · Account settings](docs/roadmap/0.28.0.md) | — |
| 0.28.1–0.28.3 | [0.29.0 · Geolocation read and events](docs/roadmap/0.29.0.md) | — |
| 0.29.1–0.29.4 | [0.30.0 · Geolocation send and stop](docs/roadmap/0.30.0.md) | — |
| 0.30.1–0.30.6 | [0.31.0 · Mini-apps](docs/roadmap/0.31.0.md) | — |
| 0.31.1–0.31.5 | [0.32.0 · 2FA and account security](docs/roadmap/0.32.0.md) | — |
| 0.32.1–0.32.5 | [0.33.0 · Proxy bypass and WebSocket transport](docs/roadmap/0.33.0.md) | — |
| 0.33.1–0.33.5 | [0.34.0 · Reference audit (rumax & Max+)](docs/roadmap/0.34.0.md) | — |
| 0.35.0 | [0.35.0 · Protocol & security hardening](docs/roadmap/0.35.0.md) | — |
| 0.36.0 | [0.36.0 · Groups, channels, admins and moderation](docs/roadmap/0.36.0.md) | — |
| 0.37.0 | [0.37.0 · Extended auth and profile flows](docs/roadmap/0.37.0.md) | — |
| 0.38.0 | [0.38.0 · Remaining opcodes and version catalog](docs/roadmap/0.38.0.md) | — |
| 0.39.0 | [0.39.0 · Native bots and mini-app helpers](docs/roadmap/0.39.0.md) | — |
| 0.40.0 | [0.40.0 · OK call signaling and WS2 codec](docs/roadmap/0.40.0.md) | — |
| 0.41.0 | [0.41.0 · MAX 26.46.1 baselines, portable `call-runtime` & TURN-over-proxy](docs/roadmap/0.41.0.md) | — |
| 0.42.0 | [0.42.0 · Pure-Rust media pipeline](docs/roadmap/0.42.0.md) | — |
| 0.43.0 | [0.43.0 · Disk LRU `MediaCache` and `ObjectStore`](docs/roadmap/0.43.0.md) | — |
| 0.44.0 | [0.44.0 · Outbox v2 DAG and send scheduler](docs/roadmap/0.44.0.md) | — |
| 0.45.0 | [0.45.0 · Client state, privacy read gate and FTS5 helpers](docs/roadmap/0.45.0.md) | — |
| 0.46.0 | [0.46.0 · Modular storage traits and at-rest encryption](docs/roadmap/0.46.0.md) | — |
| 0.47.0 | [0.47.0 · Optional E2EE v2 (`e2ee` feature)](docs/roadmap/0.47.0.md) | — |
| 0.48.0 | [0.48.0 · Text parsers, validators and `EventKind`](docs/roadmap/0.48.0.md) | — |
| 0.49.0 | [0.49.0 · Ergonomics, streams, interceptors and multi-account](docs/roadmap/0.49.0.md) | — |
| 0.50.0 | [0.50.0 · Thread-scoped comment actions](docs/roadmap/0.50.0.md) | — |
| 0.51.0 | [0.51.0 · SDK profiling and baseline measurements](docs/roadmap/0.51.0.md) | — |
| 0.52.0 | [0.52.0 · In-memory history merge](docs/roadmap/0.52.0.md) | — |
| 0.53.0 | [0.53.0 · Batched SQLite history and login writes](docs/roadmap/0.53.0.md) | — |
| 0.54.0 | [0.54.0 · Cold start and cache hydration](docs/roadmap/0.54.0.md) | — |
| 0.55.0 | [0.55.0 · FTS5 update and query cost](docs/roadmap/0.55.0.md) | — |
| 0.56.0 | [0.56.0 · Transport buffers and packet decoding](docs/roadmap/0.56.0.md) | — |
| 0.57.0 | [0.57.0 · Event delivery and runtime latency](docs/roadmap/0.57.0.md) | — |
| 0.58.0 | [0.58.0 · Scheduler and outbox queues](docs/roadmap/0.58.0.md) | — |
| 0.59.0 | [0.59.0 · MediaCache LRU eviction](docs/roadmap/0.59.0.md) | — |
| 0.60.0 | [0.60.0 · Soak testing and optimization cycle summary](docs/roadmap/0.60.0.md) | — |
| 0.61.0 | [0.61.0 · Persistent comment threads](docs/roadmap/0.61.0.md) | — |
| 0.62.0 | [0.62.0 · Story publishing and replies](docs/roadmap/0.62.0.md) | — |
| 0.63.0 | [0.63.0 · Forward and copy builder](docs/roadmap/0.63.0.md) | — |
| 0.64.0 | [0.64.0 · Stickers and animoji catalog](docs/roadmap/0.64.0.md) | — |
| 0.65.0 | [0.65.0 · Privacy management](docs/roadmap/0.65.0.md) | — |
| 0.66.0 | [0.66.0 · Address book](docs/roadmap/0.66.0.md) | — |
| 0.67.0 | [0.67.0 · Local chat organization](docs/roadmap/0.67.0.md) | — |
| 0.68.0 | [0.68.0 · Shared chat content](docs/roadmap/0.68.0.md) | — |
| 0.69.0 | [0.69.0 · MAX link parsing](docs/roadmap/0.69.0.md) | — |
| 0.70.0 | [0.70.0 · Sync service](docs/roadmap/0.70.0.md) | — |
| 0.71.0 | [0.71.0 · Observable message timeline](docs/roadmap/0.71.0.md) | — |
| 0.72.0 | [0.72.0 · History focus navigation](docs/roadmap/0.72.0.md) | — |
| 0.73.0 | [0.73.0 · Observable chat list](docs/roadmap/0.73.0.md) | — |
| 0.74.0 | [0.74.0 · Entity watching](docs/roadmap/0.74.0.md) | — |
| 0.75.0 | [0.75.0 · Incoming event journal](docs/roadmap/0.75.0.md) | — |
| 0.76.0 | [0.76.0 · Delivery leases and dead-letter queue](docs/roadmap/0.76.0.md) | — |
| 0.77.0 | [0.77.0 · Notification decision engine](docs/roadmap/0.77.0.md) | — |
| 0.78.0 | [0.78.0 · Client lifecycle coordinator](docs/roadmap/0.78.0.md) | — |
| 0.79.0 | [0.79.0 · Offline availability and 3-way reconciler](docs/roadmap/0.79.0.md) | — |
| 0.80.0 | [0.80.0 · Event router](docs/roadmap/0.80.0.md) | — |
| 0.81.0 | [0.81.0 · Filter expressions and command arguments](docs/roadmap/0.81.0.md) | — |
| 0.82.0 | [0.82.0 · Dispatch context and middleware chain](docs/roadmap/0.82.0.md) | — |
| 0.83.0 | [0.83.0 · Dialog FSM store](docs/roadmap/0.83.0.md) | — |
| 0.84.0 | [0.84.0 · Periodic job scheduler](docs/roadmap/0.84.0.md) | — |
| 0.85.0 | [0.85.0 · Account-scoped entity handles](docs/roadmap/0.85.0.md) | — |
| 0.86.0 | [0.86.0 · Unified search session](docs/roadmap/0.86.0.md) | — |
| 0.87.0 | [0.87.0 · Message composer and UTF-16 split](docs/roadmap/0.87.0.md) | — |
| 0.88.0 | [0.88.0 · Capability evaluator](docs/roadmap/0.88.0.md) | — |
| 0.89.0 | [0.89.0 · Operation progress tracker](docs/roadmap/0.89.0.md) | — |
| 0.90.0 | [0.90.0 · Session lease and fencing tokens](docs/roadmap/0.90.0.md) | — |
| 0.91.0 | [0.91.0 · Account groups and fair budgeting](docs/roadmap/0.91.0.md) | — |
| 0.92.0 | [0.92.0 · External event contract and BigInt IDs](docs/roadmap/0.92.0.md) | — |
| 0.93.0 | [0.93.0 · Event sink bridge](docs/roadmap/0.93.0.md) | — |
| 0.94.0 | [0.94.0 · Message bridge engine](docs/roadmap/0.94.0.md) | — |
| 0.95.0 | [0.95.0 · Safe chat archive exporter](docs/roadmap/0.95.0.md) | — |
| 0.96.0 | [0.96.0 · Personal drive index](docs/roadmap/0.96.0.md) | — |
| 0.97.0 | [0.97.0 · Channel publishing calendar and donations](docs/roadmap/0.97.0.md) | — |
| 0.98.0 | [0.98.0 · Moderation queue](docs/roadmap/0.98.0.md) | — |
| 0.99.0 | [0.99.0 · Call track manager](docs/roadmap/0.99.0.md) | — |
| 0.100.0 | [0.100.0 · Portable environment abstractions](docs/roadmap/0.100.0.md) | — |
| 0.34.1–0.34.6 | [1.0.0 · Stable public API](docs/roadmap/1.0.0.md) | [1.0.0](https://github.com/MaxRust-Labs/max-android/blob/main/docs/roadmap/1.0.0.md) |

## Change policy

Reproduce on the pinned tag and keep a minimal test. Check available tags before developing a fix. Document API, event, storage and migration changes. From 1.0 use PATCH for fixes, MINOR for compatible additions and MAJOR for breaking public API changes.

## When MAX changes

Plan daily checks of public Mobile and Web versions and offline tests via [MAX Watch](https://github.com/MaxRust-Labs/.github/issues/3). Server changes can be silent. Verify live behavior manually before releases and after incident reports. Keep account data out of CI.

Add a regression test for each confirmed break. A critical fix takes the next free patch number on the affected project. Shift planned numbers in both roadmaps and issues, and port the fix to main. Never reuse tags.
