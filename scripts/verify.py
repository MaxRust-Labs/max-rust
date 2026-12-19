#!/usr/bin/env python3
"""Unified local verification runner mirroring MaxRust CI checks."""

from __future__ import annotations

import argparse
import shutil
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent


def run_step(label: str, cmd: list[str]) -> bool:
    print(f"\n==> {label}")
    print("   $", " ".join(cmd))
    try:
        res = subprocess.run(cmd, cwd=ROOT, check=False)
    except FileNotFoundError as exc:
        print(f"FAIL ({label}): executable not found: {exc}", file=sys.stderr)
        return False
    if res.returncode != 0:
        print(f"FAIL ({label}): exit code {res.returncode}", file=sys.stderr)
        return False
    print(f"OK ({label})")
    return True


def main() -> int:
    parser = argparse.ArgumentParser(description="Run local checks mirroring CI.")
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--quick", action="store_true", help="Docs, boundaries, fmt, unit tests.")
    mode.add_argument("--full", action="store_true", help="All CI-equivalent checks (incl. optional features).")
    mode.add_argument("--no-sqlite", action="store_true", help="Verify builds without sqlite feature.")
    args = parser.parse_args()

    py = sys.executable
    steps: list[tuple[str, list[str]]] = []

    if args.no_sqlite:
        steps = [
            ("Check no-default-features (no SQLite)", ["cargo", "check", "--locked", "-p", "max-client", "--no-default-features"]),
            ("Check default features (no SQLite)", ["cargo", "check", "--locked", "-p", "max-client"]),
            ("Test default features (no SQLite)", ["cargo", "test", "--locked", "-p", "max-client"]),
        ]
    elif args.full:
        steps = [
            ("Check docs and crate owners", [py, "scripts/check_docs.py"]),
            ("Check boundaries and baseline", [py, "scripts/check_boundaries.py", "--mode", "local"]),
            ("Governance script unit tests", [py, "-m", "unittest", "discover", "-s", "scripts/tests", "-v"]),
            ("Rustfmt check", ["cargo", "fmt", "--all", "--", "--check"]),
            ("Workspace tests", ["cargo", "test", "--locked", "--workspace"]),
            ("Public docs", ["cargo", "doc", "--locked", "--workspace", "--no-deps"]),
            ("Examples check", ["cargo", "check", "--locked", "--workspace", "--examples"]),
            ("No-SQLite check", ["cargo", "check", "--locked", "-p", "max-client", "--no-default-features"]),
            ("Clippy workspace", ["cargo", "clippy", "--locked", "--workspace", "--all-targets", "--", "-D", "warnings"]),
            (
                "Clippy optional features",
                [
                    "cargo",
                    "clippy",
                    "--locked",
                    "-p",
                    "max-client",
                    "--features",
                    "sqlite,media,media-encode,proxy,e2ee",
                    "--all-targets",
                    "--",
                    "-D",
                    "warnings",
                ],
            ),
        ]
        if shutil.which("ffmpeg"):
            steps.append(
                (
                    "Optional features tests (with FFmpeg)",
                    ["cargo", "test", "--locked", "-p", "max-client", "--features", "sqlite,media,media-encode,proxy,e2ee"],
                )
            )
        else:
            print("WARN: ffmpeg not found on PATH; skipping media-encode test execution (will run in CI).")
            steps.append(
                (
                    "Optional features check (without FFmpeg run)",
                    ["cargo", "check", "--locked", "-p", "max-client", "--features", "sqlite,media,media-encode,proxy,e2ee"],
                )
            )
    else:
        # Default / --quick
        steps = [
            ("Check docs and crate owners", [py, "scripts/check_docs.py"]),
            ("Check boundaries and baseline", [py, "scripts/check_boundaries.py", "--mode", "local"]),
            ("Governance script unit tests", [py, "-m", "unittest", "discover", "-s", "scripts/tests", "-v"]),
            ("Rustfmt check", ["cargo", "fmt", "--all", "--", "--check"]),
            ("Workspace tests", ["cargo", "test", "--locked", "--workspace"]),
        ]

    failed: list[str] = []
    for label, cmd in steps:
        if not run_step(label, cmd):
            failed.append(label)

    print("\n=== SUMMARY ===")
    if failed:
        print(f"FAILED ({len(failed)}/{len(steps)}): {', '.join(failed)}", file=sys.stderr)
        return 1
    print(f"ALL PASSED ({len(steps)}/{len(steps)})")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
