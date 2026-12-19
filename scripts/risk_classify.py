#!/usr/bin/env python3
"""Classify PR risk (normal vs critical) strictly from trusted base-branch rules.

Never reads or trusts PR labels. Handles renames (checking both old and new paths),
deletions, test removals, #[ignore], schema edits, and fails closed on errors.
"""

from __future__ import annotations

import argparse
import json
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
TEST_ATTR_RE = re.compile(r"^\s*#\[(tokio::)?test(\([^\)]*\))?\]")
ASSERT_RE = re.compile(r"\bassert(_eq|_ne|!)?\b")


def is_critical_path(path: str, rules: dict) -> str | None:
    norm = path.replace("\\", "/")
    while norm.startswith("./"):
        norm = norm[2:]
    norm = norm.lstrip("/")
    if norm in rules.get("critical_exact_paths", []):
        return f"critical exact path: {norm}"
    for prefix in rules.get("critical_path_prefixes", []):
        if norm.startswith(prefix):
            return f"critical path prefix `{prefix}`: {norm}"
    lower = norm.lower()
    for sub in rules.get("critical_path_substrings", []):
        if sub.lower() in lower:
            return f"critical path token `{sub}`: {norm}"
    return None


def parse_name_status(output: str) -> list[tuple[str, list[str]]]:
    entries: list[tuple[str, list[str]]] = []
    for raw in output.splitlines():
        line = raw.strip()
        if not line:
            continue
        parts = line.split("\t")
        status = parts[0]
        paths = parts[1:]
        entries.append((status, paths))
    return entries


def analyze_diff(name_status: list[tuple[str, list[str]]], patch_text: str, rules: dict) -> dict:
    reasons: list[str] = []
    changed_files: list[str] = []

    for status, paths in name_status:
        for p in paths:
            if p not in changed_files:
                changed_files.append(p)
            hit = is_critical_path(p, rules)
            if hit:
                reasons.append(f"[{status}] {hit}")

    added_patterns = [
        (item["name"], re.compile(item["regex"]))
        for item in rules.get("critical_added_line_patterns", [])
    ]
    removed_patterns = [
        (item["name"], re.compile(item["regex"]))
        for item in rules.get("critical_removed_line_patterns", [])
    ]

    old_file = ""
    current_file = ""
    removed_tests: dict[str, int] = {}
    added_tests: dict[str, int] = {}
    removed_asserts: dict[str, int] = {}
    added_asserts: dict[str, int] = {}

    for line in patch_text.splitlines():
        if line.startswith("diff --git "):
            old_file = ""
            current_file = ""
            continue
        if line.startswith("--- a/"):
            old_file = line[6:].strip()
            continue
        if line.startswith("--- /dev/null"):
            old_file = ""
            continue
        if line.startswith("+++ b/"):
            current_file = line[6:].strip()
            continue
        if line.startswith("+++ /dev/null"):
            # Deleted file: attribute all removed lines to the source path.
            current_file = old_file
            continue
        if line.startswith("+++ ") or line.startswith("--- ") or line.startswith("@@ "):
            continue
        is_rust = current_file.endswith(".rs")
        if line.startswith("+"):
            content = line[1:]
            for name, rx in added_patterns:
                if rx.search(content):
                    msg = f"[+{name}] {current_file}: {content.strip()[:120]}"
                    if msg not in reasons:
                        reasons.append(msg)
            if is_rust:
                if TEST_ATTR_RE.match(content):
                    added_tests[current_file] = added_tests.get(current_file, 0) + 1
                if ASSERT_RE.search(content):
                    added_asserts[current_file] = added_asserts.get(current_file, 0) + 1
        elif line.startswith("-"):
            content = line[1:]
            for name, rx in removed_patterns:
                if rx.search(content):
                    msg = f"[-{name}] {current_file}: {content.strip()[:120]}"
                    if msg not in reasons:
                        reasons.append(msg)
            if is_rust:
                if TEST_ATTR_RE.match(content):
                    removed_tests[current_file] = removed_tests.get(current_file, 0) + 1
                if ASSERT_RE.search(content):
                    removed_asserts[current_file] = removed_asserts.get(current_file, 0) + 1

    if rules.get("detect_net_test_removal", True):
        for path, rem in removed_tests.items():
            add = added_tests.get(path, 0)
            if rem > add:
                reasons.append(f"[net_test_removal] {path}: -{rem} / +{add} test attributes")
        for path, rem in removed_asserts.items():
            add = added_asserts.get(path, 0)
            if rem > add:
                reasons.append(f"[net_assert_removal] {path}: -{rem} / +{add} assert lines")

    risk = "critical" if reasons else "normal"
    return {
        "risk": risk,
        "changed_files": changed_files,
        "reasons": reasons,
    }


def main() -> int:
    parser = argparse.ArgumentParser(description="Classify PR risk from base-branch rules.")
    parser.add_argument("--root", type=Path, default=ROOT)
    parser.add_argument("--base", required=True, help="Base commit SHA.")
    parser.add_argument("--head", required=True, help="Head commit SHA.")
    parser.add_argument("--rules", type=Path, required=True, help="Path to trusted risk-rules.json from base branch.")
    parser.add_argument("--output", type=Path, default=None, help="Optional path to write JSON result.")
    args = parser.parse_args()

    try:
        rules = json.loads(args.rules.read_text(encoding="utf-8"))
        ns_out = subprocess.check_output(
            ["git", "diff", "--name-status", "-M", f"{args.base}..{args.head}"],
            cwd=args.root,
            text=True,
            errors="replace",
        )
        patch_out = subprocess.check_output(
            ["git", "diff", "-U0", "-M", f"{args.base}..{args.head}"],
            cwd=args.root,
            text=True,
            errors="replace",
        )
        result = analyze_diff(parse_name_status(ns_out), patch_out, rules)
    except Exception as exc:  # fail closed on any unexpected error
        result = {
            "risk": "critical",
            "changed_files": [],
            "reasons": [f"[fail_closed] classifier error: {exc}"],
        }

    encoded = json.dumps(result, indent=2, ensure_ascii=False)
    print(encoded)
    if args.output:
        args.output.write_text(encoded + "\n", encoding="utf-8")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
