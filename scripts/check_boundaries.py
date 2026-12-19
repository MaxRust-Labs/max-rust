#!/usr/bin/env python3
"""Architectural boundary, baseline hygiene, feature, and test-integrity checks for MaxRust."""

from __future__ import annotations

import argparse
import json
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
BASELINE_PATH = ROOT / ".github" / "policy" / "baseline.json"

PATTERNS: dict[str, re.Pattern[str]] = {
    "unwrap": re.compile(r"\.unwrap\("),
    "expect": re.compile(r"\.expect\("),
    "panic": re.compile(r"\bpanic!\("),
    "allow": re.compile(r"#\[allow\("),
    "std_mutex": re.compile(r"std::sync::Mutex"),
    "std_rwlock": re.compile(r"std::sync::RwLock"),
    "let_discard": re.compile(r"let _ ="),
}

FORBIDDEN_TRACKED_PATTERNS: list[re.Pattern[str]] = [
    re.compile(r"\.session\.json$", re.IGNORECASE),
    re.compile(r"\.(db|db-shm|db-wal|sqlite|sqlite3)$", re.IGNORECASE),
    re.compile(r"(^|/)\.env(\..+)?$", re.IGNORECASE),
]

TEST_ATTR_RE = re.compile(r"^\s*#\[(tokio::)?test(\([^\)]*\))?\]")
IGNORE_ATTR_RE = re.compile(r"^\s*#\[ignore(\b|\()")


def load_metadata(root: Path) -> tuple[dict[str, list[str]], dict[str, list[str]]]:
    raw = subprocess.check_output(
        ["cargo", "metadata", "--format-version", "1", "--no-deps"],
        cwd=root,
        text=True,
    )
    meta = json.loads(raw)
    members = set(meta["workspace_members"])
    ws_names = sorted(p["name"] for p in meta["packages"] if p["id"] in members)
    deps: dict[str, list[str]] = {}
    features: dict[str, list[str]] = {}
    for pkg in meta["packages"]:
        if pkg["id"] not in members:
            continue
        ws_deps = sorted(
            {
                d["name"]
                for d in pkg["dependencies"]
                if d["name"] in ws_names and d.get("kind") in (None, "normal")
            }
        )
        deps[pkg["name"]] = ws_deps
        features[pkg["name"]] = sorted(pkg["features"].keys())
    return dict(sorted(deps.items())), dict(sorted(features.items()))


def scan_prod_patterns(root: Path) -> dict[str, dict[str, int]]:
    crates_dir = root / "crates"
    result: dict[str, dict[str, int]] = {}
    if not crates_dir.is_dir():
        return result

    for rs in sorted(crates_dir.rglob("*.rs")):
        rel_parts = rs.relative_to(crates_dir).parts
        if "src" not in rel_parts or "tests" in rel_parts or "examples" in rel_parts:
            continue
        lines = rs.read_text(encoding="utf-8", errors="replace").splitlines()
        counts: dict[str, int] = {}
        for line in lines:
            if re.search(r"#\[cfg\(test\)\]", line):
                break
            stripped = line.lstrip()
            if stripped.startswith("//"):
                continue
            for key, rx in PATTERNS.items():
                hits = len(rx.findall(line))
                if hits:
                    counts[key] = counts.get(key, 0) + hits
        if counts:
            rel_key = rs.relative_to(root).as_posix()
            result[rel_key] = dict(sorted(counts.items()))
    return result


def build_baseline(root: Path) -> dict:
    deps, features = load_metadata(root)
    prod = scan_prod_patterns(root)
    head_sha = ""
    try:
        head_sha = subprocess.check_output(
            ["git", "rev-parse", "HEAD"], cwd=root, text=True
        ).strip()
    except subprocess.CalledProcessError:
        pass
    return {
        "schema_version": 1,
        "generated_from_sha": head_sha,
        "workspace_deps": deps,
        "workspace_features": features,
        "prod_patterns": prod,
    }


def check_forbidden_tracked_files(root: Path) -> list[str]:
    errors: list[str] = []
    try:
        out = subprocess.check_output(["git", "ls-files"], cwd=root, text=True)
    except subprocess.CalledProcessError:
        return errors
    for line in out.splitlines():
        path = line.strip()
        for rx in FORBIDDEN_TRACKED_PATTERNS:
            if rx.search(path):
                errors.append(f"forbidden tracked file (possible secret/session/DB): {path}")
                break
    return errors


def check_deps_and_features(
    deps: dict[str, list[str]],
    features: dict[str, list[str]],
    baseline: dict,
) -> list[str]:
    errors: list[str] = []
    allowed_deps: dict[str, list[str]] = baseline.get("workspace_deps", {})
    allowed_feats: dict[str, list[str]] = baseline.get("workspace_features", {})

    for crate, cur_deps in deps.items():
        if crate not in allowed_deps:
            errors.append(f"new workspace crate `{crate}` requires baseline/owner approval")
            continue
        allowed = set(allowed_deps[crate])
        for dep in cur_deps:
            if dep == "max-client" and crate != "max-client":
                errors.append(f"forbidden reverse dependency: `{crate}` -> `max-client`")
            elif dep not in allowed:
                errors.append(f"new internal dependency: `{crate}` -> `{dep}` (not in baseline)")

    for crate, base_feats in allowed_feats.items():
        cur_feats = set(features.get(crate, []))
        removed = sorted(set(base_feats) - cur_feats)
        if removed:
            errors.append(f"removed Cargo features in `{crate}`: {', '.join(removed)}")
        added = sorted(cur_feats - set(base_feats))
        if added:
            print(f"INFO: added Cargo features in `{crate}` (verify owner approval if public): {', '.join(added)}")
    return errors


def check_prod_patterns(prod: dict[str, dict[str, int]], baseline: dict) -> list[str]:
    errors: list[str] = []
    base_prod: dict[str, dict[str, int]] = baseline.get("prod_patterns", {})
    for rel_path, counts in prod.items():
        base_counts = base_prod.get(rel_path, {})
        for key, cur_val in counts.items():
            base_val = base_counts.get(key, 0)
            if cur_val > base_val:
                errors.append(
                    f"{rel_path}: production `{key}` increased from {base_val} to {cur_val}"
                )
    return errors


def check_git_diff(root: Path, base_sha: str) -> tuple[list[str], list[str]]:
    errors: list[str] = []
    warnings: list[str] = []
    try:
        diff_text = subprocess.check_output(
            ["git", "diff", "-U0", f"{base_sha}..HEAD", "--", "crates/", "Cargo.toml", "Cargo.lock"],
            cwd=root,
            text=True,
            errors="replace",
        )
    except subprocess.CalledProcessError as exc:
        return [f"failed to run git diff against {base_sha}: {exc}"], warnings

    old_file = ""
    current_file = ""
    removed_tests: dict[str, int] = {}
    added_tests: dict[str, int] = {}
    for line in diff_text.splitlines():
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
            # Deleted file: attribute removed lines to the original path.
            current_file = old_file
            continue
        if line.startswith("+++ ") or line.startswith("--- ") or line.startswith("@@ "):
            continue
        if current_file in ("Cargo.toml", "Cargo.lock") or current_file.endswith("/Cargo.toml"):
            if line.startswith("+") or line.startswith("-"):
                msg = f"dependency manifest changed: {current_file}"
                if msg not in warnings:
                    warnings.append(msg)
        if not current_file.endswith(".rs"):
            continue
        if line.startswith("+"):
            content = line[1:]
            if IGNORE_ATTR_RE.match(content):
                errors.append(f"{current_file}: added `#[ignore]` requires owner approval")
            if TEST_ATTR_RE.match(content):
                added_tests[current_file] = added_tests.get(current_file, 0) + 1
            if "ResourceProfile" in content or re.search(r"Self::(Compact|Standard|Desktop)\s*=>", content):
                warnings.append(f"{current_file}: ResourceProfile limit line touched")
        elif line.startswith("-"):
            content = line[1:]
            if TEST_ATTR_RE.match(content):
                removed_tests[current_file] = removed_tests.get(current_file, 0) + 1
            if "ResourceProfile" in content or re.search(r"Self::(Compact|Standard|Desktop)\s*=>", content):
                warnings.append(f"{current_file}: ResourceProfile limit line removed/modified")

    for path, rem_count in removed_tests.items():
        add_count = added_tests.get(path, 0)
        if rem_count > add_count:
            errors.append(
                f"{path}: net test attribute removal detected (-{rem_count} / +{add_count}); requires owner approval"
            )
    return errors, warnings


def main() -> int:
    parser = argparse.ArgumentParser(description="Check MaxRust architectural boundaries and baseline.")
    parser.add_argument("--root", type=Path, default=ROOT)
    parser.add_argument("--baseline", type=Path, default=None)
    parser.add_argument("--mode", choices=("local", "ci"), default="local")
    parser.add_argument("--base", default=None, help="Base git SHA for diff checks (used in CI mode).")
    parser.add_argument("--write-baseline", action="store_true", help="Write current state to baseline.json.")
    args = parser.parse_args()

    root = args.root.resolve()
    baseline_path = args.baseline.resolve() if args.baseline else (root / ".github" / "policy" / "baseline.json")

    if args.write_baseline:
        data = build_baseline(root)
        baseline_path.parent.mkdir(parents=True, exist_ok=True)
        baseline_path.write_text(json.dumps(data, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
        print(f"Wrote baseline to {baseline_path}")
        return 0

    if not baseline_path.is_file():
        print(f"check_boundaries: FAILED (baseline missing: {baseline_path})", file=sys.stderr)
        return 1

    baseline = json.loads(baseline_path.read_text(encoding="utf-8"))
    deps, features = load_metadata(root)
    prod = scan_prod_patterns(root)

    errors: list[str] = []
    warnings: list[str] = []
    errors.extend(check_forbidden_tracked_files(root))
    errors.extend(check_deps_and_features(deps, features, baseline))
    errors.extend(check_prod_patterns(prod, baseline))

    if args.mode == "ci" and args.base:
        diff_errors, diff_warnings = check_git_diff(root, args.base)
        errors.extend(diff_errors)
        warnings.extend(diff_warnings)

    for w in warnings:
        print(f"WARN: {w}")

    if errors:
        print("check_boundaries: FAILED", file=sys.stderr)
        for err in errors:
            print(f"  - {err}", file=sys.stderr)
        return 1

    total_unwrap = sum(c.get("unwrap", 0) for c in prod.values())
    print(
        f"check_boundaries: OK ({len(deps)} crates, {len(prod)} prod files in baseline, "
        f"{total_unwrap} baseline prod unwrap)"
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
