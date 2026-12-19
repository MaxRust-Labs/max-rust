#!/usr/bin/env python3
"""2-of-3 regression confirmation evaluator (BM-04).

Policy:
  1. Correctness failures (or dataset checksum mismatches) ALWAYS block immediately (exit 1).
  2. Before BM-03 calibration approval (`thresholds.approved != true`), timing/allocation
     deltas are strictly informational (`status = "informational"`, exit 0).
  3. After approval:
     - Each independent paired run is checked against `rel_threshold` AND `min_abs_delta`
       (zero baselines fall back to `abs_delta >= min_abs_delta`).
     - A breach on run 1 requests two independent re-runs (`status = "needs_retest"`, exit 2).
     - **2 of 3** runs breaching in the SAME direction confirm regression (`status = "regression_confirmed"`, exit 1).
     - Incomplete run sets (missing metrics or <3 runs when first breached) stay pending
       (`status = "incomplete"`, exit 2) — never silently green!
"""

from __future__ import annotations

import argparse
import json
import sys
from pathlib import Path
from typing import Any

SCRIPT_DIR = Path(__file__).resolve().parent
sys.path.insert(0, str(SCRIPT_DIR))

from common import write_json  # noqa: E402


def metric_breach_direction(info: dict[str, Any], cfg: dict[str, Any]) -> str | None:
    """Return 'worse', 'better', or None for a single metric observation."""
    if info.get("status") == "missing_on_side":
        return "missing"
    abs_delta = float(info["abs_delta"])
    rel_delta = info.get("rel_delta")
    min_abs = float(cfg["min_abs_delta"])
    rel_thr = float(cfg["rel_threshold"])
    zero_base = bool(info.get("zero_baseline", False)) or rel_delta is None

    if abs(abs_delta) < min_abs:
        return None
    if not zero_base and abs(float(rel_delta)) < rel_thr:
        return None

    direction_rule = cfg.get("direction", "higher_is_worse")
    if direction_rule == "lower_is_worse":
        return "worse" if abs_delta < 0 else "better"
    return "worse" if abs_delta > 0 else "better"


def extract_metric_map(report: dict[str, Any]) -> dict[str, dict[str, Any]]:
    combined: dict[str, dict[str, Any]] = {}
    for k, v in report.get("metrics", {}).items():
        combined[k] = v
    for k, v in report.get("alloc_metrics", {}).items():
        combined[k] = v
    return combined


def evaluate_runs(reports: list[dict[str, Any]], thresholds: dict[str, Any]) -> tuple[dict[str, Any], int]:
    if not reports:
        return (
            {
                "status": "incomplete",
                "exit_code": 2,
                "reason": "No benchmark reports provided.",
                "correctness_failures": [],
                "confirmed_regressions": [],
                "pending_metrics": [],
                "runs_evaluated": 0,
            },
            2,
        )

    # Gate 1: Correctness always blocks immediately, even before calibration.
    correctness_failures: list[str] = []
    for idx, rep in enumerate(reports, start=1):
        if not rep.get("base_correct", False):
            correctness_failures.append(f"run#{idx}: base correctness check failed")
        if not rep.get("head_correct", False):
            correctness_failures.append(f"run#{idx}: head correctness check failed")
        if not rep.get("dataset_checksums_match", False):
            correctness_failures.append(f"run#{idx}: dataset checksum mismatch between base and head")

    if correctness_failures:
        return (
            {
                "status": "blocked_correctness",
                "exit_code": 1,
                "reason": "Correctness or checksum check failed — blocks immediately.",
                "correctness_failures": correctness_failures,
                "confirmed_regressions": [],
                "pending_metrics": [],
                "runs_evaluated": len(reports),
            },
            1,
        )

    # Gate 2: Unapproved thresholds remain informational.
    if not bool(thresholds.get("approved", False)):
        return (
            {
                "status": "informational",
                "exit_code": 0,
                "reason": "Thresholds are not yet approved (BM-03 calibration pending); deltas are informational only.",
                "correctness_failures": [],
                "confirmed_regressions": [],
                "pending_metrics": [],
                "runs_evaluated": len(reports),
            },
            0,
        )

    # Gate 3: Approved 2-of-3 same-direction regression confirmation.
    run_maps = [extract_metric_map(r) for r in reports[:3]]
    confirmed: list[dict[str, Any]] = []
    pending: list[dict[str, Any]] = []
    per_metric_history: dict[str, list[str | None]] = {}

    for metric, cfg in sorted(thresholds.get("metrics", {}).items()):
        directions: list[str | None] = []
        missing_any = False
        for rmap in run_maps:
            if metric not in rmap:
                directions.append("missing")
                missing_any = True
            else:
                d = metric_breach_direction(rmap[metric], cfg)
                if d == "missing":
                    missing_any = True
                directions.append(d)
        per_metric_history[metric] = directions

        if missing_any:
            pending.append({"metric": metric, "directions": directions, "reason": "missing_metric"})
            continue

        worse_count = sum(1 for d in directions if d == "worse")
        if worse_count >= 2:
            confirmed.append({"metric": metric, "directions": directions, "worse_count": worse_count})
        elif worse_count == 1 and len(run_maps) < 3:
            pending.append(
                {
                    "metric": metric,
                    "directions": directions,
                    "reason": "initial_breach_requires_retest",
                }
            )

    if confirmed:
        return (
            {
                "status": "regression_confirmed",
                "exit_code": 1,
                "reason": f"{len(confirmed)} metric(s) breached threshold in >=2 of 3 runs in the same direction.",
                "correctness_failures": [],
                "confirmed_regressions": confirmed,
                "pending_metrics": pending,
                "per_metric_history": per_metric_history,
                "runs_evaluated": len(run_maps),
            },
            1,
        )

    if pending:
        has_initial_breach = any(p["reason"] == "initial_breach_requires_retest" for p in pending)
        status = "needs_retest" if has_initial_breach else "incomplete"
        return (
            {
                "status": status,
                "exit_code": 2,
                "reason": "Incomplete or awaiting 2 independent confirmation re-runs (never treated as green).",
                "correctness_failures": [],
                "confirmed_regressions": [],
                "pending_metrics": pending,
                "per_metric_history": per_metric_history,
                "runs_evaluated": len(run_maps),
            },
            2,
        )

    return (
        {
            "status": "pass",
            "exit_code": 0,
            "reason": "All correctness checks and approved performance thresholds passed.",
            "correctness_failures": [],
            "confirmed_regressions": [],
            "pending_metrics": [],
            "per_metric_history": per_metric_history,
            "runs_evaluated": len(run_maps),
        },
        0,
    )


def main() -> int:
    parser = argparse.ArgumentParser(description="Evaluate 2-of-3 benchmark regression confirmation (BM-04).")
    parser.add_argument("--report", action="append", required=True, type=Path, help="Paired report.json (1..3 runs).")
    parser.add_argument("--thresholds", required=True, type=Path, help="Path to thresholds.json.")
    parser.add_argument("--output", type=Path, default=None, help="Optional JSON decision output.")
    args = parser.parse_args()

    reports = [json.loads(p.read_text(encoding="utf-8")) for p in args.report]
    thresholds = json.loads(args.thresholds.read_text(encoding="utf-8"))
    decision, code = evaluate_runs(reports, thresholds)
    print(json.dumps(decision, indent=2, ensure_ascii=False))
    if args.output:
        write_json(args.output, decision)
    return code


if __name__ == "__main__":
    raise SystemExit(main())
