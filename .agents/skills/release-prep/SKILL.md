# Skill: release-prep

Use this workflow when preparing a release candidate (`REL-40`, `REL-50`, `REL-60`, `REL-70`, or patch release).

## Inputs
- Target version/tag (verify unused via `git tag --list`) and exact candidate `SHA`.
- List of included task IDs and merged PRs.
- Rules in [agent_docs/release.md](../../../agent_docs/release.md).

## Steps
1. **Check preconditions:** confirm all required tasks for the release are merged on the candidate branch and the target tag does not exist. Never move or reuse an existing tag.
2. **Run full verification on exact `SHA`:**
   - `python scripts/verify.py --full`
   - `python scripts/verify.py --no-sqlite`
   - Confirm CI jobs green: `check`, `governance`, `SDK on windows-latest`, `SDK on macos-latest`, `android`, `Standalone SDK consumer`.
3. **Verify external consumer & integrations:** build an isolated standalone Rust consumer (and integration copies without bumping pinned `MaxGram`/`MaxCLI` versions).
4. **Verify migrations & durability:** if schema changed, verify migration on a copy of the prior release's DB. Verify applicable long-run / soak criteria (`B16`); mark any unavailable soak window explicitly as **unverified**.
5. **Prepare release docs:** update `ROADMAP.md`, `ROADMAP.ru.md`, and `CHANGELOG.md` with exact API changes, migrations, known limitations, rollback steps, and links to PRs/benchmarks.
6. **Hand off to owner:** stop before creating/pushing any git tag or publishing a GitHub release.

## Required Artifacts
- Exact candidate `SHA`, CI run links, benchmark comparison vs `main` and previous tag.
- Complete list of public API changes, migrations, known limitations, and rollback plan.
- Explicit matrix of **verified** vs **unverified** manual/soak checks.

## Stop Conditions
- Any mandatory check failed or remains unverified (do NOT declare the release ready).
- Missing explicit owner approval to tag or publish the release.
