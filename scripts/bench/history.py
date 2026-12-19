#!/usr/bin/env python3
"""Benchmark history store and dependency-free SVG trend/chart generator (BM-05).

Stores historical results partitioned strictly by:
  `(os_family, profile, runner_class, features, harness_version)`
so incompatible profiles, machines, or benchmark versions are NEVER mixed.
"""

from __future__ import annotations

import argparse
import html
import json
import sys
from pathlib import Path
from typing import Any

SCRIPT_DIR = Path(__file__).resolve().parent
sys.path.insert(0, str(SCRIPT_DIR))


def partition_key(record: dict[str, Any]) -> str:
    return "|".join(
        [
            str(record.get("os_family", "unknown")),
            str(record.get("profile", "release")),
            str(record.get("runner_class", "local")),
            str(record.get("features", "")),
            str(record.get("harness_version", "unknown")),
        ]
    )


def report_to_record(report: dict[str, Any]) -> dict[str, Any]:
    env = report.get("environment", {})
    metrics: dict[str, dict[str, float]] = {}
    for k, v in report.get("metrics", {}).items():
        if v.get("kind") == "latency_ns":
            entry = {
                "median_ns": float(v["head_median"]),
                "iqr_ns": float(v.get("head_iqr", 0.0)),
                "p95_ns": float(v.get("head_p95", 0.0)),
            }
            if v.get("head_p99") is not None:
                entry["p99_ns"] = float(v["head_p99"])
            metrics[k] = entry
    return {
        "timestamp": env.get("timestamp", ""),
        "sha": report.get("head_sha", ""),
        "ref": report.get("head_ref", ""),
        "tags": report.get("head_tags", []),
        "base_sha": report.get("base_sha", ""),
        "base_tags": report.get("base_tags", []),
        "os": env.get("os", "unknown"),
        "os_family": env.get("os_family", "unknown"),
        "cpu_model": env.get("cpu_model", "unknown"),
        "runner_class": env.get("runner_class", "local"),
        "profile": report.get("profile", "release"),
        "features": report.get("features", ""),
        "harness_version": report.get("harness_version", "unknown"),
        "seed": report.get("seed", ""),
        "rustc": env.get("rustc", ""),
        "all_correct": bool(report.get("head_correct", False)),
        "metrics": metrics,
    }


def append_history(history_file: Path, report: dict[str, Any]) -> dict[str, Any]:
    history_file.parent.mkdir(parents=True, exist_ok=True)
    record = report_to_record(report)
    record["partition"] = partition_key(record)
    with history_file.open("a", encoding="utf-8") as fh:
        fh.write(json.dumps(record, ensure_ascii=False) + "\n")
    return record


def load_history(history_file: Path) -> list[dict[str, Any]]:
    if not history_file.exists():
        return []
    records: list[dict[str, Any]] = []
    for line in history_file.read_text(encoding="utf-8").splitlines():
        line = line.strip()
        if line:
            records.append(json.loads(line))
    return records


def render_svg_chart(title: str, points: list[tuple[str, float, float]]) -> str:
    """Render a standalone SVG polyline + IQR error-bar chart for `(label, median_ns, iqr_ns)`."""
    width, height = 760, 260
    pad_l, pad_r, pad_t, pad_b = 70, 28, 38, 56
    plot_w = width - pad_l - pad_r
    plot_h = height - pad_t - pad_b

    max_val = max((m + iqr * 0.5 for _, m, iqr in points), default=1.0)
    if max_val <= 0:
        max_val = 1.0
    max_val *= 1.12

    def x_pos(idx: int) -> float:
        if len(points) == 1:
            return pad_l + plot_w / 2.0
        return pad_l + plot_w * (idx / (len(points) - 1))

    def y_pos(val: float) -> float:
        return pad_t + plot_h * (1.0 - max(0.0, val) / max_val)

    poly = " ".join(f"{x_pos(i):.1f},{y_pos(m):.1f}" for i, (_, m, _) in enumerate(points))
    parts = [
        f'<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}" viewBox="0 0 {width} {height}">',
        '<rect width="100%" height="100%" fill="#0f172a" rx="8"/>',
        f'<text x="{pad_l}" y="24" fill="#f8fafc" font-family="ui-sans-serif,system-ui,sans-serif" font-size="14" font-weight="600">{html.escape(title)}</text>',
    ]
    for step in range(5):
        val = max_val * (step / 4.0)
        y = y_pos(val)
        parts.append(f'<line x1="{pad_l}" y1="{y:.1f}" x2="{width - pad_r}" y2="{y:.1f}" stroke="#1e293b" stroke-width="1"/>')
        parts.append(f'<text x="{pad_l - 8}" y="{y + 4:.1f}" text-anchor="end" fill="#94a3b8" font-family="monospace" font-size="10">{val:,.0f}</text>')

    if len(points) > 1:
        parts.append(f'<polyline fill="none" stroke="#38bdf8" stroke-width="2.2" points="{poly}"/>')

    for i, (label, med, spread) in enumerate(points):
        x = x_pos(i)
        y = y_pos(med)
        y_lo = y_pos(med - spread * 0.5)
        y_hi = y_pos(med + spread * 0.5)
        parts.append(f'<line x1="{x:.1f}" y1="{y_lo:.1f}" x2="{x:.1f}" y2="{y_hi:.1f}" stroke="#7dd3fc" stroke-width="1.4"/>')
        parts.append(f'<circle cx="{x:.1f}" cy="{y:.1f}" r="4" fill="#38bdf8" stroke="#0f172a" stroke-width="1.2"/>')
        parts.append(f'<text x="{x:.1f}" y="{height - 26}" text-anchor="middle" fill="#cbd5e1" font-family="monospace" font-size="10">{html.escape(label)}</text>')

    parts.append('<text x="16" y="140" transform="rotate(-90 16 140)" text-anchor="middle" fill="#94a3b8" font-family="ui-sans-serif,sans-serif" font-size="10">median ns (with IQR bar)</text>')
    parts.append("</svg>\n")
    return "\n".join(parts)


def render_charts_and_index(history_file: Path, out_dir: Path) -> list[Path]:
    records = load_history(history_file)
    by_partition: dict[str, list[dict[str, Any]]] = {}
    for rec in records:
        by_partition.setdefault(rec.get("partition") or partition_key(rec), []).append(rec)

    out_dir.mkdir(parents=True, exist_ok=True)
    generated: list[Path] = []
    md_lines = [
        "# MaxRust Benchmark History (`BM-05`)",
        "",
        "Each partition isolates `(os_family, profile, runner_class, features, harness_version)` — incompatible series are never mixed.",
        "",
    ]

    for pkey, recs in sorted(by_partition.items()):
        safe_part = pkey.replace("|", "_").replace(",", "+").replace("/", "-")
        md_lines.append(f"## Partition: `{pkey}`")
        md_lines.append("")
        metrics: set[str] = set()
        for r in recs:
            metrics.update(r.get("metrics", {}).keys())

        md_lines.append("| SHA | Tag | Timestamp | Metrics |")
        md_lines.append("| --- | --- | --- | --- |")
        for r in recs:
            tag = ",".join(r.get("tags", [])) or "-"
            md_lines.append(f"| `{r['sha'][:7]}` | {tag} | {r['timestamp']} | {len(r.get('metrics', {}))} |")
        md_lines.append("")

        for metric in sorted(metrics):
            pts: list[tuple[str, float, float]] = []
            for r in recs:
                m = r.get("metrics", {}).get(metric)
                if not m:
                    continue
                label = (r.get("tags") or [r["sha"][:7]])[0]
                pts.append((label, float(m["median_ns"]), float(m.get("iqr_ns", 0.0))))
            if not pts:
                continue
            safe_metric = metric.replace("/", "__")
            svg_path = out_dir / f"{safe_part}__{safe_metric}.svg"
            svg_path.write_text(render_svg_chart(f"{metric} ({pkey})", pts), encoding="utf-8")
            generated.append(svg_path)

            # Latest record summary vs latest `main` ref and previous tagged record in same partition.
            latest_rec = recs[-1]
            latest_m = latest_rec.get("metrics", {}).get(metric)
            main_rec = next((r for r in reversed(recs[:-1]) if r.get("ref") == "main"), None)
            prev_tag_rec = next((r for r in reversed(recs[:-1]) if r.get("tags")), None)

            def _fmt_delta(cur: float | None, ref_rec: dict[str, Any] | None) -> str:
                if cur is None or ref_rec is None:
                    return "n/a"
                ref_m = ref_rec.get("metrics", {}).get(metric)
                if not ref_m or float(ref_m["median_ns"]) == 0.0:
                    return "n/a"
                pct = ((cur - float(ref_m["median_ns"])) / abs(float(ref_m["median_ns"]))) * 100.0
                return f"{pct:+.2f}%"

            if latest_m:
                cur_med = float(latest_m["median_ns"])
                p99_str = f"{float(latest_m['p99_ns']):,.1f} ns" if "p99_ns" in latest_m else "n/a"
                d_main = _fmt_delta(cur_med, main_rec)
                d_tag = _fmt_delta(cur_med, prev_tag_rec)
                md_lines.append(
                    f"- `{metric}`: [{svg_path.name}]({svg_path.name}) — "
                    f"median `{cur_med:,.1f} ns`, IQR `{float(latest_m.get('iqr_ns', 0.0)):,.1f} ns`, "
                    f"p95 `{float(latest_m.get('p95_ns', 0.0)):,.1f} ns`, p99 `{p99_str}`, "
                    f"vs main `{d_main}`, vs prev tag `{d_tag}`"
                )
            else:
                md_lines.append(f"- `{metric}`: [{svg_path.name}]({svg_path.name})")
        md_lines.append("")

    index_path = out_dir / "HISTORY.md"
    index_path.write_text("\n".join(md_lines), encoding="utf-8")
    generated.append(index_path)
    return generated


def main() -> int:
    parser = argparse.ArgumentParser(description="Append benchmark runs and render SVG history charts (BM-05).")
    sub = parser.add_subparsers(dest="cmd", required=True)

    p_add = sub.add_parser("append")
    p_add.add_argument("--history", required=True, type=Path)
    p_add.add_argument("--report", required=True, type=Path)

    p_render = sub.add_parser("render")
    p_render.add_argument("--history", required=True, type=Path)
    p_render.add_argument("--output-dir", required=True, type=Path)

    args = parser.parse_args()
    if args.cmd == "append":
        rep = json.loads(args.report.read_text(encoding="utf-8"))
        rec = append_history(args.history, rep)
        print(f"Appended {rec['sha'][:7]} to {args.history} (partition={rec['partition']})")
    else:
        paths = render_charts_and_index(args.history, args.output_dir)
        print(f"Generated {len(paths)} history artifact(s) in {args.output_dir}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
