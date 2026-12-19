# Protocol & Attestation Layer Rules (`protocol.md`)

**Applies to:** `crates/max-proto/**`, `crates/max-integrity/**`, `docs/protocol.md`, `docs/max-26.45.md`.

## Crate Architecture & Wire Format

`max-proto` implements the MAX binary wire protocol with **zero** async runtime, socket, or filesystem dependencies:

- **Framing** (`crates/max-proto/src/frame.rs`):
  - `PROTOCOL_VERSION = 10` (accepted incoming range: `MIN_PROTOCOL_VERSION = 5` .. `MAX_PROTOCOL_VERSION = 10`).
  - `HEADER_LEN = 10` bytes (`PacketHeader::decode` / `encode`).
  - `MAX_PAYLOAD_LEN = 0x00FF_FFFF` (24-bit length cap — never truncate or silently widen).
  - `LZ4_COMPRESS_THRESHOLD = 32` bytes for outgoing compression; incoming packets may be **LZ4 or Zstd** (`Packet::decode_body` handles both).
  - `PacketCmd`: request/response/notification/error/not-found — preserve unknown/new command handling without panicking.
  - Decode helpers: `Packet::decode_msgpack::<T>()` for typed structs, `Packet::decode_value()` for tolerant `rmpv::Value` inspection.
- **Opcodes & Payloads** (`crates/max-proto/src/opcode.rs`, `crates/max-proto/src/payload/{auth,error,messaging,mod,session,social,social_ext,types}.rs`):
  - 192 opcodes; `max-client` exposes `raw_rpc::<Req, Resp>(opcode, &body)` for unmodeled calls.
  - Version constants live in `crates/max-proto/src/payload/session.rs` (`MAX_APP_VERSION = "26.45.0"`, `MAX_BUILD_NUMBER = 6960`).
- **Errors** (`crates/max-proto/src/error.rs`): `ProtoError` (typed `thiserror::Error`). Never swallow decode errors or substitute fake defaults when a frame is truncated/corrupt.
- **Integrity** (`crates/max-integrity/src/{lib,apk}.rs`):
  - `IntegrityBaseline` computes the 96-byte `initializeSessionSeed` attestation blob.
  - APK parsing (`apk.rs`) is strictly behind `feature = "apk"` (`default = ["apk"]`). `max-core` depends on `max-integrity` with `default-features = false` — never move `zip` or `std::fs` code outside `#[cfg(feature = "apk")]`.

## Hard Rules

### 1. Zero Invented Fields, Opcodes, or Offset Units
Every new `Opcode` variant, struct field, enum value, `OutgoingAttach` shape, or `MessageElement` offset unit (UTF-8 bytes vs UTF-16 code units vs Unicode scalar values) **must** cite an anonymized real capture or verified documentation in `docs/protocol.md` / `docs/max-26.45.md`.
- If unverified: **STOP** — do not guess. Use `raw_rpc` or leave an explicit documented limitation in the PR description.
- **Enforced by:** reviewer (`independent-review` skill).

### 2. Tolerant Deserialization & Unknown Fields
MAX server responses evolve without notice. Incoming payload structs must tolerate unknown fields and unexpected shapes cleanly:
- **DO:** keep `#[derive(Deserialize)]` structs free of `#[serde(deny_unknown_fields)]`, use `#[serde(default)]` for optional server fields, and handle mixed/unknown `MessageElement` or attach types without dropping message text.
- **DO:** add unit tests for every new/modified payload covering:
  1. Valid anonymized sample roundtrip / decode.
  2. Extra unknown field (must succeed, preserving known fields).
  3. Truncated / corrupt attachment or wrong type (must return explicit `Err(ProtoError)` or ignore only the corrupt attach without losing text — never panic).
- **DO NOT:** log raw payloads containing tokens, phone numbers, session IDs, or user messages.

### 3. Binary & Unicode Fidelity
- MessagePack byte arrays (`byte[]`) must encode as `bin8`/`bin16`/`bin32` — not arrays of integers.
- Never assume ASCII byte length equals character/UTF-16 length when handling `MessageElement` offsets, emoji, ZWJ sequences, or combining marks. Add an explicit Unicode test vector when touching `elements` (`M04`).

### 4. Error Hygiene & No Panics
- Never add `.unwrap()`, `.expect()`, `panic!()`, or unchecked slice indexing (`buf[i..j]`) on untrusted wire bytes in `max-proto` or `max-integrity`. Use `.get(..)` and return `ProtoError`.
- **Enforced by:** `scripts/check_boundaries.py` against `.github/policy/baseline.json`.

### 5. Protected Version & Attestation Constants
- Modifying `MAX_APP_VERSION`, `MAX_BUILD_NUMBER`, `IntegrityBaseline`, or legacy version migration logic in `crates/max-client/src/config.rs` is a **critical change** requiring owner approval.
- Adding a new APK version follows the exact checklist in [docs/architecture.md](../docs/architecture.md) §6 (`sigHash`, `dexMeta`, 4-ABI `soMeta`, verified against `apk.rs` live hash test if the APK is available locally).
- **Enforced by:** `.github/CODEOWNERS` + `.github/workflows/risk-gate.yml`.

## Layer Dependency Rule
- `max-proto`: **zero** internal workspace dependencies.
- `max-integrity`: **zero** internal workspace dependencies; `default-features = false` must compile cleanly without `zip`.
- Neither crate may depend on `tokio`, `reqwest`, `sqlx`, `tracing`, or `max-client`.
- **Enforced by:** `scripts/check_boundaries.py` (`cargo metadata`).

## Minimal Verification for This Layer
```bash
cargo test --locked -p max-proto
cargo test --locked -p max-integrity
cargo check --locked -p max-integrity --no-default-features
python scripts/verify.py --quick
```
