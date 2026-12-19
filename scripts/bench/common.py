"""Shared metadata, statistics, and IO helpers for MaxRust benchmark scripts (BM-01..BM-05)."""

from __future__ import annotations

import csv
import json
import math
import os
import platform
import subprocess
from datetime import datetime, timezone
from pathlib import Path
from typing import Any


def utc_now_iso() -> str:
    return datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")


def run_capture(cmd: list[str], cwd: Path | None = None) -> tuple[int, str]:
    try:
        proc = subprocess.run(
            cmd,
            cwd=cwd,
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            text=True,
            encoding="utf-8",
            errors="replace",
        )
        return proc.returncode, proc.stdout.strip()
    except OSError as exc:
        return 127, str(exc)


def first_line(text: str) -> str:
    return text.splitlines()[0].strip() if text else "unavailable"


def detect_cpu_model() -> str:
    sys_name = platform.system()
    if sys_name == "Windows":
        rc, out = run_capture(
            ["powershell", "-NoProfile", "-Command", "(Get-CimInstance Win32_Processor | Select-Object -First 1 -ExpandProperty Name)"]
        )
        if rc == 0 and out:
            return first_line(out)
    elif sys_name == "Linux":
        cpuinfo = Path("/proc/cpuinfo")
        if cpuinfo.exists():
            for line in cpuinfo.read_text(encoding="utf-8", errors="replace").splitlines():
                if line.lower().startswith("model name"):
                    return line.split(":", 1)[1].strip()
    elif sys_name == "Darwin":
        rc, out = run_capture(["sysctl", "-n", "machdep.cpu.brand_string"])
        if rc == 0 and out:
            return first_line(out)
    return platform.processor() or platform.machine() or "unknown"


def collect_environment(runner_class: str | None = None) -> dict[str, Any]:
    _, rustc_ver = run_capture(["rustc", "--version"])
    _, cargo_ver = run_capture(["cargo", "--version"])
    ffmpeg_rc, ffmpeg_out = run_capture(["ffmpeg", "-version"])
    ffmpeg_ver = first_line(ffmpeg_out) if ffmpeg_rc == 0 else "not-installed"
    return {
        "timestamp": utc_now_iso(),
        "os": f"{platform.system()} {platform.release()}",
        "os_family": platform.system().lower(),
        "arch": platform.machine(),
        "cpu_model": detect_cpu_model(),
        "cpu_count": os.cpu_count() or 1,
        "runner_class": runner_class or os.environ.get("MAXRUST_RUNNER_CLASS", "local"),
        "rustc": first_line(rustc_ver),
        "cargo": first_line(cargo_ver),
        "ffmpeg": ffmpeg_ver,
        "python": platform.python_version(),
    }


def quantile(values: list[float], q: float) -> float:
    """Linear-interpolated quantile for non-empty float sequence."""
    if not values:
        return 0.0
    xs = sorted(values)
    if len(xs) == 1:
        return xs[0]
    pos = q * (len(xs) - 1)
    lo = math.floor(pos)
    hi = math.ceil(pos)
    if lo == hi:
        return xs[lo]
    frac = pos - lo
    return xs[lo] * (1.0 - frac) + xs[hi] * frac


def median(values: list[float]) -> float:
    return quantile(values, 0.5)


def iqr(values: list[float]) -> float:
    return quantile(values, 0.75) - quantile(values, 0.25)


def compute_delta(base: float, head: float) -> dict[str, float | bool | None]:
    """Compute absolute and relative delta, handling zero baselines safely."""
    abs_delta = head - base
    if base == 0.0:
        return {
            "abs_delta": abs_delta,
            "rel_delta": None,
            "zero_baseline": True,
        }
    return {
        "abs_delta": abs_delta,
        "rel_delta": abs_delta / abs(base),
        "zero_baseline": False,
    }


def write_json(path: Path, data: Any) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(data, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")


def write_csv(path: Path, rows: list[dict[str, Any]], fieldnames: list[str]) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    with path.open("w", newline="", encoding="utf-8") as fh:
        writer = csv.DictWriter(fh, fieldnames=fieldnames)
        writer.writeheader()
        for row in rows:
            writer.writerow({k: row.get(k, "") for k in fieldnames})


def resolve_git_sha(repo_root: Path, ref: str) -> str:
    rc, out = run_capture(["git", "rev-parse", f"{ref}^{{commit}}"], cwd=repo_root)
    if rc != 0:
        raise RuntimeError(f"Unable to resolve git ref '{ref}': {out}")
    return out.strip()


def resolve_git_tags_for_sha(repo_root: Path, sha: str) -> list[str]:
    rc, out = run_capture(["git", "tag", "--points-at", sha], cwd=repo_root)
    if rc != 0 or not out:
        return []
    return [line.strip() for line in out.splitlines() if line.strip()]


def dependency_diff_summary(repo_root: Path, base_sha: str, head_sha: str) -> dict[str, Any]:
    if base_sha == head_sha:
        return {"changed": False, "files": [], "diff_stat": ""}
    rc, stat = run_capture(
        ["git", "diff", "--stat", f"{base_sha}..{head_sha}", "--", "Cargo.toml", "Cargo.lock", "crates/*/Cargo.toml"],
        cwd=repo_root,
    )
    rc2, names = run_capture(
        ["git", "diff", "--name-only", f"{base_sha}..{head_sha}", "--", "Cargo.toml", "Cargo.lock", "crates/*/Cargo.toml"],
        cwd=repo_root,
    )
    files = [l.strip() for l in names.splitlines() if l.strip()] if rc2 == 0 else []
    return {
        "changed": bool(files),
        "files": files,
        "diff_stat": stat if rc == 0 else "",
    }
