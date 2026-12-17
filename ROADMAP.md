[English](ROADMAP.md) · [Русский](ROADMAP.ru.md) · [All roadmaps](https://github.com/MaxRust-Labs/.github/blob/main/ROADMAP.md) · [Milestone 0.2.0](https://github.com/MaxRust-Labs/max-rust/milestone/1)

# max-rust · 0.2.0

[Migration, limits and measurements](docs/sdk-0.2.md) · [Changelog](CHANGELOG.md)

Ship the standalone Rust SDK for the mobile protocol.

Each row links to its GitHub issue. Versions are targets, not published tags.

| Version | Work | Acceptance criteria |
|---|---|---|
| [0.1.2](https://github.com/MaxRust-Labs/max-rust/issues/1) | Move CLI and UniFFI to their applications. Update links, CI and docs | Build both apps from their new locations before removing old crates. Test all five library crates and record build time |
| [0.1.3](https://github.com/MaxRust-Labs/max-rust/issues/2) | Audit dependencies and Tokio flags. Add full | CI covers minimal, individual features and full. Compare build times and dependency counts with 0.1.1 and 0.1.2 |
| [0.1.4](https://github.com/MaxRust-Labs/max-rust/issues/3) | Centralize Mobile versions and document session migrations | Old session fixtures cover migration and preservation of explicit settings |
| [0.1.5](https://github.com/MaxRust-Labs/max-rust/issues/4) | Extend mock response and event tests | Unknown fields and events keep the connection alive. Malformed replies yield errors without leaking secrets |
| [0.1.6](https://github.com/MaxRust-Labs/max-rust/issues/5) | Review methods, models, errors and events. Document MaxClientBuilder and Mobile capabilities | Examples from 0.1.1 compile and tests cover documented capabilities |
| [0.1.7](https://github.com/MaxRust-Labs/max-rust/issues/6) | Bound retries, support timeouts and cancellation | Test disconnects, expired sessions, reconnects and shutdown without pending requests |
| [0.1.8](https://github.com/MaxRust-Labs/max-rust/issues/7) | Bound caches and queues and prepare resource settings | Test JSON, SQLite migrations, queue recovery after restart and memory under load |
| [0.1.9](https://github.com/MaxRust-Labs/max-rust/issues/8) | Check Windows, Linux, macOS and Android cross-builds. Prepare the changelog | Run examples, feature checks and integrations with CLI, MaxGram and server. Verify Mobile manually |
| [0.2.0](https://github.com/MaxRust-Labs/max-rust/issues/9) | Ship the standalone Rust SDK for the mobile protocol | A clean consumer builds without CLI, UniFFI, Web or server. Publish supported features and limits |

Related work · [max-cli#1](https://github.com/MaxRust-Labs/max-cli/issues/1) · [max-android#2](https://github.com/MaxRust-Labs/max-android/issues/2)

## When MAX changes

Plan daily checks of public Mobile and Web versions and offline tests via [MAX Watch](https://github.com/MaxRust-Labs/.github/issues/3). Server changes can be silent. Verify live behavior manually before releases and after incident reports. Keep account data out of CI.

Add a regression test for each confirmed break. A critical fix takes the next free patch number on the affected project. Shift planned numbers in both roadmaps and issues, and port the fix to main. Never reuse tags.
