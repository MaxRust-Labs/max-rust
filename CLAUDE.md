# CLAUDE.md

Single source of truth for AI coding agents working in `max-rust`:

1. **Local entry point** (if present in the working tree; intentionally uncommitted): `AGENTS.md`.
2. **Committed rule index & crate contracts**: [agent_docs/index.md](agent_docs/index.md) — read every guide matching the files you modify.
3. **Task workflows**: `.agents/skills/<name>/SKILL.md` (`reproduce-bug`, `protocol-change`, `benchmark-compare`, `independent-review`, `release-prep`).
4. **Architecture & wire reference**: [docs/architecture.md](docs/architecture.md), [docs/protocol.md](docs/protocol.md), [docs/sdk-0.2.md](docs/sdk-0.2.md).

Before finishing any edit, run `python scripts/verify.py --quick` (or `--full` for feature-gated/media/sqlite changes) and report exact output.

**Hard stops:** Never read or commit `*.session.json`, `*.db*`, `*.sqlite*`, or `.env`. Never change GitHub settings, merge PRs, push to `main`, or publish tags without explicit owner approval. Never invent MAX protocol opcodes, payload fields, or offset units without an anonymized verified example.
