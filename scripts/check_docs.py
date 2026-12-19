#!/usr/bin/env python3
"""Verify internal markdown links and ensure every workspace crate has a documented owner."""

from __future__ import annotations

import json
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
LINK_RE = re.compile(r"\[[^\]]*\]\(([^)]+)\)")


def get_workspace_crates(root: Path) -> list[str]:
    raw = subprocess.check_output(
        ["cargo", "metadata", "--format-version", "1", "--no-deps"],
        cwd=root,
        text=True,
    )
    meta = json.loads(raw)
    members = set(meta["workspace_members"])
    return sorted(p["name"] for p in meta["packages"] if p["id"] in members)


def collect_doc_files(root: Path) -> list[Path]:
    files: list[Path] = []
    for name in ("CLAUDE.md", "AGENTS.md"):
        candidate = root / name
        if candidate.is_file():
            files.append(candidate)
    for rel in ("agent_docs", ".agents/skills", "docs/governance"):
        folder = root / rel
        if folder.is_dir():
            files.extend(sorted(folder.rglob("*.md")))
    return files


def check_links(doc_files: list[Path], root: Path) -> list[str]:
    errors: list[str] = []
    for md in doc_files:
        text = md.read_text(encoding="utf-8", errors="replace")
        for line_no, line in enumerate(text.splitlines(), 1):
            for match in LINK_RE.finditer(line):
                target = match.group(1).strip()
                if not target or target.startswith(("#", "http://", "https://", "mailto:")):
                    continue
                # Strip optional anchor and title
                target_path = target.split("#", 1)[0].split(" ", 1)[0].strip()
                if not target_path:
                    continue
                resolved = (md.parent / target_path).resolve()
                # Local-only plans are intentionally uncommitted
                try:
                    rel_resolved = resolved.relative_to(root.resolve()).as_posix()
                except ValueError:
                    rel_resolved = ""
                if rel_resolved.startswith("docs/plans/") and not resolved.exists():
                    continue
                if not resolved.exists():
                    rel_md = md.relative_to(root).as_posix()
                    errors.append(f"{rel_md}:{line_no}: broken link -> {target}")
    return errors


def check_crate_owners(root: Path, crates: list[str]) -> list[str]:
    errors: list[str] = []
    agents_md = root / "AGENTS.md"
    codeowners = root / ".github" / "CODEOWNERS"

    if agents_md.is_file():
        text = agents_md.read_text(encoding="utf-8", errors="replace")
        for crate in crates:
            # Expect a markdown table row mentioning `crate` and an @owner handle
            found = False
            for line in text.splitlines():
                if f"`{crate}`" in line and "@" in line:
                    found = True
                    break
            if not found:
                errors.append(f"AGENTS.md: crate `{crate}` missing from ownership table or has no @owner")
    elif codeowners.is_file():
        text = codeowners.read_text(encoding="utf-8", errors="replace")
        if "@" not in text:
            errors.append(".github/CODEOWNERS: no @owner entries found")
    else:
        arch = root / "docs" / "architecture.md"
        if not arch.is_file():
            errors.append("No AGENTS.md, .github/CODEOWNERS, or docs/architecture.md found to verify crate ownership")
        else:
            text = arch.read_text(encoding="utf-8", errors="replace")
            for crate in crates:
                if crate not in text:
                    errors.append(f"docs/architecture.md: crate `{crate}` not documented")
    return errors


def main() -> int:
    root = ROOT
    if len(sys.argv) > 2 and sys.argv[1] == "--root":
        root = Path(sys.argv[2]).resolve()

    crates = get_workspace_crates(root)
    doc_files = collect_doc_files(root)
    errors = []
    errors.extend(check_links(doc_files, root))
    errors.extend(check_crate_owners(root, crates))

    if errors:
        print("check_docs: FAILED", file=sys.stderr)
        for err in errors:
            print(f"  - {err}", file=sys.stderr)
        return 1

    print(f"check_docs: OK ({len(doc_files)} docs checked, {len(crates)} crates mapped)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
