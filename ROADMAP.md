[English](ROADMAP.md) · [Русский](ROADMAP.ru.md) · [All roadmaps](https://github.com/MaxRust-Labs/.github/blob/main/ROADMAP.md) · [0.2.0 · archive](https://github.com/MaxRust-Labs/max-rust/milestone/1)

# MaxRust · Road to 1.0.0

Standalone Rust SDK for MAX Mobile. MaxGram and MaxCLI use it directly. Official MAX, SDK and application versions change independently.

**[v0.11.0](CHANGELOG.md)** · [0.2.0](docs/sdk-0.2.md) · [MaxGram](https://github.com/MaxRust-Labs/max-android/blob/main/ROADMAP.md)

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
| 0.13.1–0.13.6 | [1.0.0 · Stable public API](docs/roadmap/1.0.0.md) | [1.0.0](https://github.com/MaxRust-Labs/max-android/blob/main/docs/roadmap/1.0.0.md) |

## Change policy

Reproduce on the pinned tag and keep a minimal test. Check available tags before developing a fix. Document API, event, storage and migration changes. From 1.0 use PATCH for fixes, MINOR for compatible additions and MAJOR for breaking public API changes.

## When MAX changes

Plan daily checks of public Mobile and Web versions and offline tests via [MAX Watch](https://github.com/MaxRust-Labs/.github/issues/3). Server changes can be silent. Verify live behavior manually before releases and after incident reports. Keep account data out of CI.

Add a regression test for each confirmed break. A critical fix takes the next free patch number on the affected project. Shift planned numbers in both roadmaps and issues, and port the fix to main. Never reuse tags.
