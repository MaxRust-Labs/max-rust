# Agent Documentation Index (`agent_docs/`)

Read every guide whose path pattern matches the files you plan to inspect or edit. These guides encode **actual invariants, types, failure modes, and DO/DON'T patterns** from `max-rust` (`v0.3.1`, commit `1302e1c`).

## Path Routing Table

| Paths in repository | Required Guide | Primary Invariants | Enforcement |
| :--- | :--- | :--- | :--- |
| `crates/max-proto/**`, `crates/max-integrity/**`, `docs/protocol.md`, `docs/max-26.45.md` | [protocol.md](protocol.md) | Zero invented opcodes/fields; unknown-field tolerance; `bin8/16/32` & LZ4/Zstd fidelity; no async/IO deps; `max-integrity` stays `default-features = false` compatible | `check_boundaries.py` + `risk-gate.yml` + reviewer |
| `crates/max-core/src/session.rs`, `crates/max-core/src/traits.rs`, `crates/max-client/src/runtime.rs`, `crates/max-client/src/cache.rs`, `crates/max-client/src/config.rs`, `crates/max-client/src/update.rs`, `crates/max-client/src/error.rs` | [runtime.md](runtime.md) | `max-core` sans-I/O (`Clock`); bounded `ResourceProfile` queues (`128/512/2048`); no sync lock across `.await`; `cid` idempotency; unread/preview/delete invariants | `check_boundaries.py` + `risk-gate.yml` + reviewer |
| `crates/max-client/src/store/**` | [storage.md](storage.md) | Atomic SQLite transactions; WAL/keyset/FTS5/tombstone invariants; copy-only migrations; account scoping; non-SQLite build stays green; zero live DB/session files | `CODEOWNERS` + `risk-gate.yml` + CI (`--no-default-features` & `--features sqlite`) |
| `crates/max-client/src/api/media.rs`, `crates/max-client/src/api/stickers.rs` | [media.md](media.md) | Bounded streaming vs byte APIs; cancellation & FFmpeg child/temp cleanup; no phantom sent message on upload failure; `media`/`media-encode` feature gating | CI (`check` + `standalone-consumer`) + reviewer |
| `crates/**/tests/**`, `#[cfg(test)]` in `crates/**/src/**/*.rs`, `scripts/verify.py` | [testing.md](testing.md) | Failing repro on base before fix; zero `#[ignore]` or weakened asserts; synthetic mock-server tests only (`mock_client.rs`); exact verification matrix | `check_boundaries.py` + `risk-gate.yml` + CI |
| `benches/**`, `benchmarks/**` (reserved for `BM-01`+) | [benchmarks.md](benchmarks.md) | Correctness check before timing; `--release` with fixed `seed`; full environment metadata; baseline/threshold edits require owner approval | `CODEOWNERS` + `risk-gate.yml` |
| `Cargo.toml`, `Cargo.lock`, `crates/*/Cargo.toml`, `crates/max-client/src/lib.rs`, `CHANGELOG.md`, `ROADMAP*.md`, `.github/**`, `scripts/**` | [release.md](release.md) | PR evidence contract; no moving tags; no MaxGram/MaxCLI bumps in SDK tasks; critical-PR owner gate; rollback & exception process | `CODEOWNERS` + `risk-gate.yml` + `governance` CI |

## Task Workflow Skills (`.agents/skills/`)

| Skill | When to load |
| :--- | :--- |
| [reproduce-bug](../.agents/skills/reproduce-bug/SKILL.md) | Any bug fix (`C01`–`C07`, `M*`, `F*`, `V*`, regressions) — enforce failing repro on base first |
| [protocol-change](../.agents/skills/protocol-change/SKILL.md) | Adding/changing opcodes, payload structs, `OutgoingAttach`, or `IntegrityBaseline` |
| [benchmark-compare](../.agents/skills/benchmark-compare/SKILL.md) | Running or reporting `B01`–`B16` comparisons between `base` and `head` |
| [independent-review](../.agents/skills/independent-review/SKILL.md) | Acting as an independent PR reviewer (including **Codex Review**) |
| [release-prep](../.agents/skills/release-prep/SKILL.md) | Preparing a `REL-*` candidate, changelog, and owner release handoff |

## Governance References (`docs/governance/`)

- [permissions-setup.md](../docs/governance/permissions-setup.md) — role separation for Author / Reviewer (**Codex Review**) / Merge Service (`AG-06`).
- [ag-08-verification-plan.md](../docs/governance/ag-08-verification-plan.md) — adversarial PR test matrix (`AG-08`).

## Quick Mental Model of `max-client` Request Flow

```text
Caller (MaxClient::<domain>() API)
  └─> sends ActorCommand + oneshot::Sender through bounded mpsc (cap = ResourceProfile::capacity())
        └─> ActorRuntime (runtime.rs)
              ├─> MobileSession (max-core, sans-I/O): assigns u16 seq, encodes Packet
              ├─> TcpTlsTransport (max-transport-native): LZ4/MsgPack write over TCP+TLS
              └─> reads incoming Packet -> MobileSession::on_packet(pkt)
                    ├─> ResponseOk/ResponseErr/NotFound -> resolves PendingRpc oneshot
                    ├─> NOTIF_* -> auto-ACK (if NOTIF_MESSAGE) -> ClientCache update
                    │             -> DbWriteOp to bounded SQLite writer (if feature="sqlite")
                    │             -> Update broadcast (cap = ResourceProfile::capacity())
                    └─> Disconnect / SessionExpired -> fail_all_pending_*, reconnect backoff
```
