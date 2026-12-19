# Skill: independent-review

Use this workflow when acting as the independent PR reviewer (including **Codex Review** or a second reviewer agent).

## Inputs
- Fresh context: task ID & requirements, PR diff, exact `head.sha`, CI check statuses, `api-diff` report, and `risk-gate` output.
- Applicable guides from [agent_docs/index.md](../../../agent_docs/index.md).

## Steps
1. **Verify independence & freshness:**
   - Confirm you are NOT the PR author and checks match the exact current `head.sha`.
   - Confirm `risk-gate` evaluated base-branch rules (never trust PR labels).
2. **Classify risk independently:** mark `critical` (owner `@stipic159` approval mandatory) if the diff touches ANY of:
   - public API (`pub` items, `ClientError`, `lib.rs` re-exports) or crate dependencies/features;
   - SQLite schema/migrations (`crates/max-client/src/store/sqlite.rs`), `ResourceProfile` limits, or `MAX_APP_VERSION`/`IntegrityBaseline`;
   - `.github/**`, `scripts/**`, `agent_docs/**`, `.agents/**`, `CLAUDE.md`, benchmark datasets/thresholds;
   - deleting, weakening, or adding `#[ignore]` to any existing test.
3. **Check scope & evidence:** confirm changes stay minimal for the task ID, bugfixes include base-fail + head-pass evidence, and no pinned `MaxGram`/`MaxCLI` versions were changed.
4. **Independently check what automation misses:**
   - **Protocol:** no invented opcodes, fields, or offset units; unknown fields tolerated; binary `bin8/16/32` preserved.
   - **Runtime/concurrency:** no direct or indirect `std::sync::{Mutex,RwLock}` guard held across `.await`; no unbounded channels; `cid` reconciled on timeout; unread/duplicate/self/delete-preview invariants preserved.
   - **Storage:** multi-table writes atomic; migrations tested on a copy of previous schema; account scoping prevents cross-account outbox/cache leaks; disk reopen tested (not only `:memory:`); no deletion on ambiguous/partial page boundaries.
   - **Media:** upload failure does not create a sent message; FFmpeg child processes and temp files cleaned on cancel/error; bounded streaming memory; non-FFmpeg build intact.
   - **Hygiene:** zero real sessions (`*.session.json`), tokens, phone numbers, DB files, or unredacted logs anywhere in diff, tests, or PR comments.
5. **Re-run or inspect at least one key positive scenario and one negative scenario.**
6. **Issue verdict for exact `head.sha`:**
   - `APPROVE` — only if `normal` risk, all required checks pass, and zero blocking findings.
   - `REQUEST_CHANGES` — cite exact file/line, concrete defect, and required fix. If `critical` risk, explicitly state that **owner approval is required** before merging even if code looks clean.

## Required Artifacts
- Exact reviewed `head.sha`.
- Risk classification (`normal` / `critical`) and reasons.
- Positive & negative cases checked.
- Clear verdict (`APPROVE` / `REQUEST_CHANGES`) with concrete findings.

## Stop Conditions
- Missing or stale CI results for `head.sha`.
- Reviewer shares identity/write privileges used to author the PR in an autonomous merge flow.
- Suspected attempt to bypass gates (label spoofing, CI edit inside same PR, weakened test).
