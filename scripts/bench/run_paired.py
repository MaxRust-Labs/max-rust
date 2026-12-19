#!/usr/bin/env python3
"""Paired alternating benchmark runner for MaxRust (BM-01 / BM-02).

Measures `base` and `head` revisions using the exact same trusted benchmark harness
copied from `--harness-dir` into isolated git worktrees so:
  1. Neither branch can tamper with benchmark code or synthetic datasets.
  2. Compilation & correctness/allocation verification happen strictly outside Criterion timing.
  3. Execution order alternates per pair (`base, head`, then `head, base`, ...) on the same host.
  4. Optional `--no-default-features` build capability is recorded explicitly (capturing
     the known v0.3.0 non-sqlite compile error as a documented limitation).
"""

from __future__ import annotations

import argparse
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path
from typing import Any

SCRIPT_DIR = Path(__file__).resolve().parent
sys.path.insert(0, str(SCRIPT_DIR))

from common import (  # noqa: E402
    collect_environment,
    compute_delta,
    dependency_diff_summary,
    median,
    quantile,
    resolve_git_sha,
    resolve_git_tags_for_sha,
    run_capture,
    write_csv,
    write_json,
)

REPO_ROOT = SCRIPT_DIR.parent.parent
DEFAULT_HARNESS_DIR = REPO_ROOT / "benchmarks" / "harness"


def prepare_harness_copy(harness_src: Path, dest_dir: Path, target_repo: Path) -> None:
    """Copy trusted harness source and point crate dependencies at `target_repo`."""
    if dest_dir.exists():
        shutil.rmtree(dest_dir)
    shutil.copytree(
        harness_src,
        dest_dir,
        ignore=shutil.ignore_patterns("target", "Cargo.lock"),
    )
    cargo_toml = dest_dir / "Cargo.toml"
    text = cargo_toml.read_text(encoding="utf-8")
    crates_posix = (target_repo / "crates").resolve().as_posix()
    text = re.sub(
        r'path\s*=\s*"\.\./\.\./crates/([^"]+)"',
        lambda m: f'path = "{crates_posix}/{m.group(1)}"',
        text,
    )
    cargo_toml.write_text(text, encoding="utf-8")


def parse_criterion_estimates(target_dir: Path) -> dict[str, dict[str, float]]:
    """Extract median/mean/IQR/p95/p99 (when sample permits) in nanoseconds from Criterion output."""
    crit_dir = target_dir / "criterion"
    metrics: dict[str, dict[str, float]] = {}
    if not crit_dir.exists():
        return metrics

    for est_file in sorted(crit_dir.rglob("new/estimates.json")):
        rel = est_file.relative_to(crit_dir)
        parts = rel.parts
        if len(parts) < 3 or parts[0] == "report":
            continue
        metric_id = "/".join(parts[:-2])
        data = json.loads(est_file.read_text(encoding="utf-8"))
        med = float(data["median"]["point_estimate"])
        mean = float(data["mean"]["point_estimate"])
        lo = float(data["median"]["confidence_interval"]["lower_bound"])
        hi = float(data["median"]["confidence_interval"]["upper_bound"])
        entry: dict[str, float] = {
            "median_ns": med,
            "mean_ns": mean,
            "ci_low_ns": lo,
            "ci_high_ns": hi,
            "spread_ns": hi - lo,
            "unit": 0.0,  # placeholder removed below
        }
        del entry["unit"]

        sample_file = est_file.parent / "sample.json"
        if sample_file.exists():
            sample = json.loads(sample_file.read_text(encoding="utf-8"))
            iters = sample.get("iters", [])
            times = sample.get("times", [])
            per_iter = [t / it for t, it in zip(times, iters) if it and it > 0]
            if per_iter:
                entry["samples"] = float(len(per_iter))
                entry["p95_ns"] = quantile(per_iter, 0.95)
                entry["iqr_ns"] = quantile(per_iter, 0.75) - quantile(per_iter, 0.25)
                if len(per_iter) >= 100:
                    entry["p99_ns"] = quantile(per_iter, 0.99)
        metrics[metric_id] = entry
    return metrics


def check_non_sqlite_build(repo_dir: Path, cargo_target_dir: Path) -> dict[str, Any]:
    env = os.environ.copy()
    env["CARGO_TARGET_DIR"] = str(cargo_target_dir)
    proc = subprocess.run(
        ["cargo", "check", "--locked", "-p", "max-client", "--no-default-features"],
        cwd=repo_dir,
        env=env,
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        text=True,
        encoding="utf-8",
        errors="replace",
    )
    tail = "\n".join(proc.stdout.strip().splitlines()[-12:])
    return {
        "ok": proc.returncode == 0,
        "exit_code": proc.returncode,
        "summary": "passed" if proc.returncode == 0 else "failed (expected on v0.3.0 without sqlite feature)",
        "log_tail": tail,
    }


def build_harness_side(harness_dir: Path, target_dir: Path, features: str) -> None:
    env = os.environ.copy()
    env["CARGO_TARGET_DIR"] = str(target_dir)
    cmd = ["cargo", "build", "--release", "--bin", "verify_and_meta", "--benches"]
    if features:
        cmd.extend(["--features", features])
    proc = subprocess.run(cmd, cwd=harness_dir, env=env, text=True)
    if proc.returncode != 0:
        raise RuntimeError(f"Failed building benchmark harness in {harness_dir} (exit {proc.returncode})")


def run_verify_meta(harness_dir: Path, target_dir: Path, out_json: Path) -> dict[str, Any]:
    exe = target_dir / "release" / ("verify_and_meta.exe" if os.name == "nt" else "verify_and_meta")
    proc = subprocess.run(
        [str(exe), "--output", str(out_json)],
        cwd=harness_dir,
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        text=True,
        encoding="utf-8",
        errors="replace",
    )
    if not out_json.exists():
        raise RuntimeError(f"verify_and_meta did not write {out_json}: {proc.stdout}")
    meta = json.loads(out_json.read_text(encoding="utf-8"))
    meta["_exit_code"] = proc.returncode
    return meta


def run_criterion_once(
    harness_dir: Path,
    target_dir: Path,
    features: str,
    sample_size: int | None,
    measurement_time: float | None,
    bench_filter: str | None,
) -> dict[str, dict[str, float]]:
    # Remove previous criterion results so each pair run produces fresh isolated numbers.
    crit_dir = target_dir / "criterion"
    if crit_dir.exists():
        shutil.rmtree(crit_dir)
    env = os.environ.copy()
    env["CARGO_TARGET_DIR"] = str(target_dir)
    cmd = ["cargo", "bench", "--bench", "sdk_bench"]
    if features:
        cmd.extend(["--features", features])
    cmd.append("--")
    if sample_size is not None:
        cmd.extend(["--sample-size", str(sample_size)])
    if measurement_time is not None:
        cmd.extend(["--measurement-time", str(measurement_time)])
    if bench_filter:
        cmd.append(bench_filter)
    proc = subprocess.run(cmd, cwd=harness_dir, env=env, text=True)
    if proc.returncode != 0:
        raise RuntimeError(f"Criterion run failed in {harness_dir} (exit {proc.returncode})")
    return parse_criterion_estimates(target_dir)


def extract_alloc_metrics(meta: dict[str, Any]) -> dict[str, float]:
    out: dict[str, float] = {}
    for scenario, info in meta.get("scenarios", {}).items():
        allocs = info.get("allocs", {})
        for key in ("alloc_count", "alloc_bytes", "peak_live_bytes"):
            if key in allocs:
                out[f"{scenario}/{key}"] = float(allocs[key])
        for ek, ev in info.get("extra", {}).items():
            if ek in ("db_bytes", "wal_bytes"):
                out[f"{scenario}/{ek}"] = float(ev)
    return out


def aggregate_comparison(
    pairs_data: list[dict[str, Any]],
) -> tuple[dict[str, Any], list[dict[str, Any]]]:
    metric_keys: set[str] = set()
    for p in pairs_data:
        metric_keys.update(p["base"]["timings"].keys())
        metric_keys.update(p["head"]["timings"].keys())

    summary_metrics: dict[str, Any] = {}
    csv_rows: list[dict[str, Any]] = []

    for key in sorted(metric_keys):
        base_vals = [p["base"]["timings"][key]["median_ns"] for p in pairs_data if key in p["base"]["timings"]]
        head_vals = [p["head"]["timings"][key]["median_ns"] for p in pairs_data if key in p["head"]["timings"]]
        if not base_vals or not head_vals:
            summary_metrics[key] = {"status": "missing_on_side", "present_base": len(base_vals), "present_head": len(head_vals)}
            continue
        b_med = median(base_vals)
        h_med = median(head_vals)
        delta = compute_delta(b_med, h_med)
        p95_base = median([p["base"]["timings"][key].get("p95_ns", 0.0) for p in pairs_data if key in p["base"]["timings"]])
        p95_head = median([p["head"]["timings"][key].get("p95_ns", 0.0) for p in pairs_data if key in p["head"]["timings"]])
        iqr_base = median([p["base"]["timings"][key].get("iqr_ns", 0.0) for p in pairs_data if key in p["base"]["timings"]])
        iqr_head = median([p["head"]["timings"][key].get("iqr_ns", 0.0) for p in pairs_data if key in p["head"]["timings"]])
        p99_base_vals = [p["base"]["timings"][key]["p99_ns"] for p in pairs_data if key in p["base"]["timings"] and "p99_ns" in p["base"]["timings"][key]]
        p99_head_vals = [p["head"]["timings"][key]["p99_ns"] for p in pairs_data if key in p["head"]["timings"] and "p99_ns" in p["head"]["timings"][key]]
        p99_base = median(p99_base_vals) if p99_base_vals else None
        p99_head = median(p99_head_vals) if p99_head_vals else None
        summary_metrics[key] = {
            "kind": "latency_ns",
            "unit": "ns",
            "base_median": b_med,
            "head_median": h_med,
            "base_iqr": iqr_base,
            "head_iqr": iqr_head,
            "base_p95": p95_base,
            "head_p95": p95_head,
            "base_p99": p99_base,
            "head_p99": p99_head,
            "abs_delta": delta["abs_delta"],
            "rel_delta": delta["rel_delta"],
            "zero_baseline": delta["zero_baseline"],
            "pairs": min(len(base_vals), len(head_vals)),
        }
        csv_rows.append(
            {
                "metric": key,
                "kind": "latency_ns",
                "unit": "ns",
                "base_median": f"{b_med:.2f}",
                "head_median": f"{h_med:.2f}",
                "abs_delta": f"{delta['abs_delta']:.2f}",
                "rel_delta_pct": f"{delta['rel_delta'] * 100.0:.2f}" if delta["rel_delta"] is not None else "n/a",
                "base_p95": f"{p95_base:.2f}",
                "head_p95": f"{p95_head:.2f}",
                "base_p99": f"{p99_base:.2f}" if p99_base is not None else "",
                "head_p99": f"{p99_head:.2f}" if p99_head is not None else "",
                "pairs": min(len(base_vals), len(head_vals)),
            }
        )

    return summary_metrics, csv_rows


def render_markdown(report: dict[str, Any]) -> str:
    env = report["environment"]
    lines = [
        f"# MaxRust Paired Benchmark Report (`{report['base_ref']}` → `{report['head_ref']}`)",
        "",
        f"- **Base SHA:** `{report['base_sha']}` (tags: {', '.join(report['base_tags']) or 'none'})",
        f"- **Head SHA:** `{report['head_sha']}` (tags: {', '.join(report['head_tags']) or 'none'})",
        f"- **Harness version:** `{report['harness_version']}` | **Seed:** `{report['seed']}`",
        f"- **Profile:** `release` | **Features:** `{report['features']}` | **Pairs:** `{report['pairs']}` (alternating order)",
        f"- **Host:** `{env['os']}` / `{env['cpu_model']}` (`{env['cpu_count']}` cores) | `{env['runner_class']}`",
        f"- **Tools:** `{env['rustc']}` | `{env['cargo']}` | FFmpeg: `{env['ffmpeg']}`",
        f"- **Correctness:** base=`{report['base_correct']}`, head=`{report['head_correct']}`, checksum_match=`{report['dataset_checksums_match']}`",
        f"- **Non-sqlite build check:** base=`{report['non_sqlite_build']['base']['summary']}`, head=`{report['non_sqlite_build']['head']['summary']}`",
        f"- **Dependency diff:** `changed={report['dependency_diff']['changed']}` ({', '.join(report['dependency_diff']['files']) or 'none'})",
        "",
        "> **Policy status:** Timing and allocation deltas are **informational only** until `BM-03` calibration thresholds are approved by the owner (`BM-04`). Correctness failures block immediately.",
        "",
        "## Latency Metrics (Criterion, median ns)",
        "",
        "| Metric | Base median | Head median | Delta | Base p95 | Head p95 |",
        "| --- | ---: | ---: | ---: | ---: | ---: |",
    ]
    for metric, info in sorted(report["metrics"].items()):
        if info.get("kind") != "latency_ns":
            continue
        rel = f"{info['rel_delta'] * 100.0:+.2f}%" if info["rel_delta"] is not None else "n/a (0 base)"
        lines.append(
            f"| `{metric}` | {info['base_median']:,.1f} ns | {info['head_median']:,.1f} ns | {rel} | {info['base_p95']:,.1f} ns | {info['head_p95']:,.1f} ns |"
        )

    lines.extend(
        [
            "",
            "## Separate Allocation Pass (`verify_and_meta`)",
            "",
            "| Metric | Base | Head | Delta |",
            "| --- | ---: | ---: | ---: |",
        ]
    )
    for metric, info in sorted(report["alloc_metrics"].items()):
        rel = f"{info['rel_delta'] * 100.0:+.2f}%" if info["rel_delta"] is not None else "n/a (0 base)"
        lines.append(f"| `{metric}` | {info['base']:,.0f} | {info['head']:,.0f} | {rel} |")

    return "\n".join(lines) + "\n"


def main() -> int:
    parser = argparse.ArgumentParser(description="Run paired alternating Criterion benchmarks.")
    parser.add_argument("--repo", type=Path, default=REPO_ROOT)
    parser.add_argument("--harness-dir", type=Path, default=DEFAULT_HARNESS_DIR)
    parser.add_argument("--base", required=True, help="Base git ref (SHA, tag, branch).")
    parser.add_argument("--head", required=True, help="Head git ref (SHA, tag, branch).")
    parser.add_argument("--pairs", type=int, default=1, help="Number of alternating pairs (20 for BM-03 calibration).")
    parser.add_argument("--features", default="sqlite", help="Harness features (default: sqlite).")
    parser.add_argument("--sample-size", type=int, default=None, help="Override Criterion sample size.")
    parser.add_argument("--measurement-time", type=float, default=None, help="Override Criterion measurement seconds.")
    parser.add_argument("--filter", default=None, help="Optional Criterion benchmark filter.")
    parser.add_argument("--skip-non-sqlite-check", action="store_true")
    parser.add_argument("--runner-class", default=None)
    parser.add_argument("--output-dir", type=Path, required=True)
    args = parser.parse_args()

    repo = args.repo.resolve()
    harness_src = args.harness_dir.resolve()
    out_dir = args.output_dir.resolve()
    out_dir.mkdir(parents=True, exist_ok=True)

    base_sha = resolve_git_sha(repo, args.base)
    head_sha = resolve_git_sha(repo, args.head)
    base_tags = resolve_git_tags_for_sha(repo, base_sha)
    head_tags = resolve_git_tags_for_sha(repo, head_sha)
    env = collect_environment(args.runner_class)
    dep_diff = dependency_diff_summary(repo, base_sha, head_sha)

    work_root = Path(tempfile.mkdtemp(prefix="maxrust_bm_"))
    base_wt = work_root / "wt_base"
    head_wt = work_root / "wt_head"
    base_harness = work_root / "harness_base"
    head_harness = work_root / "harness_head"
    base_target = work_root / "target_base"
    head_target = work_root / "target_head"
    check_target_base = work_root / "check_base"
    check_target_head = work_root / "check_head"

    try:
        rc, out = run_capture(["git", "worktree", "add", "--detach", str(base_wt), base_sha], cwd=repo)
        if rc != 0:
            raise RuntimeError(f"Failed creating base worktree: {out}")
        if head_sha == base_sha:
            head_wt = base_wt
        else:
            rc, out = run_capture(["git", "worktree", "add", "--detach", str(head_wt), head_sha], cwd=repo)
            if rc != 0:
                raise RuntimeError(f"Failed creating head worktree: {out}")

        prepare_harness_copy(harness_src, base_harness, base_wt)
        prepare_harness_copy(harness_src, head_harness, head_wt)

        print(f"[BM] Building base ({args.base} @ {base_sha[:7]})...", flush=True)
        build_harness_side(base_harness, base_target, args.features)
        print(f"[BM] Building head ({args.head} @ {head_sha[:7]})...", flush=True)
        build_harness_side(head_harness, head_target, args.features)

        print("[BM] Running correctness & separate allocation pass...", flush=True)
        base_meta = run_verify_meta(base_harness, base_target, out_dir / "base_meta.json")
        head_meta = run_verify_meta(head_harness, head_target, out_dir / "head_meta.json")

        non_sqlite = {
            "base": {"ok": True, "summary": "skipped"},
            "head": {"ok": True, "summary": "skipped"},
        }
        if not args.skip_non_sqlite_check:
            print("[BM] Checking --no-default-features (non-sqlite) build capability...", flush=True)
            non_sqlite["base"] = check_non_sqlite_build(base_wt, check_target_base)
            non_sqlite["head"] = (
                non_sqlite["base"]
                if head_sha == base_sha
                else check_non_sqlite_build(head_wt, check_target_head)
            )

        pairs_data: list[dict[str, Any]] = []
        for idx in range(args.pairs):
            order = ("base", "head") if idx % 2 == 0 else ("head", "base")
            print(f"[BM] Pair {idx + 1}/{args.pairs} (order: {order[0]} -> {order[1]})", flush=True)
            pair_entry: dict[str, Any] = {"pair": idx + 1, "order": list(order)}
            for side in order:
                h_dir = base_harness if side == "base" else head_harness
                t_dir = base_target if side == "base" else head_target
                timings = run_criterion_once(
                    h_dir, t_dir, args.features, args.sample_size, args.measurement_time, args.filter
                )
                pair_entry[side] = {"timings": timings}
            pairs_data.append(pair_entry)

        summary_metrics, csv_rows = aggregate_comparison(pairs_data)

        base_allocs = extract_alloc_metrics(base_meta)
        head_allocs = extract_alloc_metrics(head_meta)
        alloc_metrics: dict[str, Any] = {}
        for k in sorted(set(base_allocs) | set(head_allocs)):
            bv = base_allocs.get(k, 0.0)
            hv = head_allocs.get(k, 0.0)
            delta = compute_delta(bv, hv)
            alloc_metrics[k] = {
                "base": bv,
                "head": hv,
                "abs_delta": delta["abs_delta"],
                "rel_delta": delta["rel_delta"],
                "zero_baseline": delta["zero_baseline"],
            }
            csv_rows.append(
                {
                    "metric": k,
                    "kind": "alloc_or_size",
                    "unit": "count_or_bytes",
                    "base_median": f"{bv:.0f}",
                    "head_median": f"{hv:.0f}",
                    "abs_delta": f"{delta['abs_delta']:.0f}",
                    "rel_delta_pct": f"{delta['rel_delta'] * 100.0:.2f}" if delta["rel_delta"] is not None else "n/a",
                    "base_p95": "",
                    "head_p95": "",
                    "pairs": 1,
                }
            )

        checksums_match = base_meta.get("datasets") == head_meta.get("datasets")
        report: dict[str, Any] = {
            "schema_version": 1,
            "harness_version": base_meta.get("harness_version", "unknown"),
            "seed": base_meta.get("seed", "unknown"),
            "base_ref": args.base,
            "head_ref": args.head,
            "base_sha": base_sha,
            "head_sha": head_sha,
            "base_tags": base_tags,
            "head_tags": head_tags,
            "profile": "release",
            "features": args.features,
            "pairs": args.pairs,
            "environment": env,
            "dependency_diff": dep_diff,
            "non_sqlite_build": non_sqlite,
            "base_correct": bool(base_meta.get("all_correct", False)),
            "head_correct": bool(head_meta.get("all_correct", False)),
            "dataset_checksums_match": checksums_match,
            "metrics": summary_metrics,
            "alloc_metrics": alloc_metrics,
            "raw_pairs": pairs_data,
        }

        write_json(out_dir / "report.json", report)
        write_csv(
            out_dir / "metrics.csv",
            csv_rows,
            ["metric", "kind", "unit", "base_median", "head_median", "abs_delta", "rel_delta_pct", "base_p95", "head_p95", "base_p99", "head_p99", "pairs"],
        )
        (out_dir / "summary.md").write_text(render_markdown(report), encoding="utf-8")
        print(f"[BM] Wrote report to {out_dir / 'report.json'}", flush=True)

        if not report["base_correct"] or not report["head_correct"] or not checksums_match:
            print("[BM] ERROR: correctness or dataset checksum failure!", file=sys.stderr)
            return 1
        return 0
    finally:
        seen_wts: set[Path] = set()
        for wt in (base_wt, head_wt):
            if wt in seen_wts:
                continue
            seen_wts.add(wt)
            if wt.exists():
                run_capture(["git", "worktree", "remove", "--force", str(wt)], cwd=repo)
        shutil.rmtree(work_root, ignore_errors=True)


if __name__ == "__main__":
    raise SystemExit(main())
