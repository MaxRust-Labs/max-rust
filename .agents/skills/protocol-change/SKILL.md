# Skill: protocol-change

Use this workflow whenever modifying `crates/max-proto/**`, `crates/max-integrity/**`, `docs/protocol.md`, or `docs/max-26.45.md`.

## Inputs
- Task ID and **anonymized** verified protocol evidence (sample payload, opcode number, field types, offset unit).
- Layer rules: [agent_docs/protocol.md](../../../agent_docs/protocol.md).

## Steps
1. **Verify evidence first:** confirm every new opcode, field name, enum variant, attach format, or `MessageElement` offset unit is backed by an anonymized capture or verified doc entry. If anything is uncertain, STOP — do not invent fields.
2. **Check layer & API boundaries:**
   - Confirm `max-proto` remains free of async/I/O/network deps and `max-integrity` compiles with `--no-default-features` (no `zip`).
   - Flag any change to `pub` types/fields/variants as `critical` (owner approval required).
3. **Implement tolerantly:**
   - Do NOT use `#[serde(deny_unknown_fields)]` on incoming structs.
   - Use `#[serde(default)]` for optional server fields.
   - Encode binary arrays as MessagePack `bin8`/`bin16`/`bin32` (not int arrays).
   - Avoid unchecked indexing and `.unwrap()` / `.expect()` / `panic!()` on wire bytes; return typed `ProtoError`.
4. **Add 3 mandatory test cases:**
   - Valid anonymized sample decode / roundtrip.
   - Same sample with an **extra unknown field** (must succeed without dropping known fields).
   - **Corrupt / truncated** frame or attachment (must return explicit `Err` or preserve text without panicking).
   - If touching text `elements` (`M04`), include multi-byte UTF-8, emoji/ZWJ, and combining characters.
5. **Update docs:** reflect confirmed changes in `docs/protocol.md` (with anonymized values only).
6. **Verify:**
   ```bash
   cargo test --locked -p max-proto
   cargo test --locked -p max-integrity
   cargo check --locked -p max-integrity --no-default-features
   python scripts/verify.py --quick
   ```

## Required Artifacts
- Anonymized sample payload (zero tokens, phone numbers, real user IDs, or chat text).
- Test output for valid, unknown-field, and corrupt inputs.
- Explicit public API diff list for owner review.

## Stop Conditions
- Missing verified evidence for any wire field, opcode, or offset unit.
- Task requires changing `MAX_APP_VERSION`, `MAX_BUILD_NUMBER`, `IntegrityBaseline`, or legacy version migration logic without explicit owner approval.
