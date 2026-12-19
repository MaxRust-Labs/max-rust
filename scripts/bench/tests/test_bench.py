"""Unit tests for MaxRust benchmark calibration, confirmation, and history tools (BM-03..BM-05)."""

from __future__ import annotations

import json
import sys
import tempfile
import unittest
from pathlib import Path

BENCH_SCRIPTS = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(BENCH_SCRIPTS))

import calibrate  # noqa: E402
import confirm_regression  # noqa: E402
import history  # noqa: E402


def make_report(
    base_sha: str,
    head_sha: str,
    rel_delta: float = 0.0,
    abs_delta: float = 0.0,
    base_med: float = 1000.0,
    zero_base: bool = False,
    head_correct: bool = True,
    checksum_match: bool = True,
    metric: str = "B01_protocol/decode_100_notifs",
    include_metric: bool = True,
    tags: list[str] | None = None,
    features: str = "sqlite",
    harness_version: str = "1.0.0",
) -> dict:
    metrics = {}
    if include_metric:
        metrics[metric] = {
            "kind": "latency_ns",
            "unit": "ns",
            "base_median": base_med,
            "head_median": base_med + abs_delta,
            "base_iqr": 10.0,
            "head_iqr": 12.0,
            "base_p95": base_med * 1.05,
            "head_p95": (base_med + abs_delta) * 1.05,
            "abs_delta": abs_delta,
            "rel_delta": None if zero_base else rel_delta,
            "zero_baseline": zero_base,
            "pairs": 1,
        }
    return {
        "schema_version": 1,
        "harness_version": harness_version,
        "seed": "0x4D41585F424D3031",
        "base_sha": base_sha,
        "head_sha": head_sha,
        "base_tags": [],
        "head_tags": tags or [],
        "profile": "release",
        "features": features,
        "environment": {
            "timestamp": "2026-12-19T12:00:00Z",
            "os": "Linux 6.x",
            "os_family": "linux",
            "cpu_model": "test-cpu",
            "runner_class": "ci",
            "rustc": "rustc 1.99.1",
        },
        "base_correct": True,
        "head_correct": head_correct,
        "dataset_checksums_match": checksum_match,
        "metrics": metrics,
        "alloc_metrics": {},
        "raw_pairs": [],
    }


APPROVED_THRESHOLDS = {
    "schema_version": 1,
    "approved": True,
    "metrics": {
        "B01_protocol/decode_100_notifs": {
            "kind": "latency_ns",
            "rel_threshold": 0.10,
            "min_abs_delta": 500.0,
            "direction": "higher_is_worse",
        }
    },
}


class TestCalibration(unittest.TestCase):
    def test_rejects_mismatched_shas(self) -> None:
        rep = make_report("aaa", "bbb")
        with self.assertRaises(ValueError):
            calibrate.collect_self_pairs([rep])

    def test_proposes_thresholds_above_noise_and_catches_injections(self) -> None:
        raw_pairs = []
        for i in range(20):
            jitter = 1.0 + ((i % 5) - 2) * 0.01  # +-2% noise
            raw_pairs.append(
                {
                    "pair": i + 1,
                    "order": ["base", "head"] if i % 2 == 0 else ["head", "base"],
                    "base": {"timings": {"B01_protocol/decode_100_notifs": {"median_ns": 100_000.0}}},
                    "head": {"timings": {"B01_protocol/decode_100_notifs": {"median_ns": 100_000.0 * jitter}}},
                }
            )
        rep = make_report("aaa", "aaa")
        rep["raw_pairs"] = raw_pairs
        rep["alloc_metrics"] = {"B01_protocol/alloc_bytes": {"base": 4096.0, "head": 4096.0}}
        samples = calibrate.collect_self_pairs([rep])
        thr = calibrate.propose_thresholds(samples)
        self.assertFalse(thr["approved"])
        lat = thr["metrics"]["B01_protocol/decode_100_notifs"]
        self.assertGreaterEqual(lat["rel_threshold"], 0.05)
        self.assertGreater(lat["rel_threshold"], lat["noise_p95_rel"])
        inj = calibrate.check_synthetic_injections(thr)
        self.assertTrue(inj["all_triggered"])


class TestConfirmRegression(unittest.TestCase):
    def test_correctness_blocks_immediately_even_when_unapproved(self) -> None:
        unapproved = {"approved": False, "metrics": {}}
        rep = make_report("a", "b", head_correct=False)
        decision, code = confirm_regression.evaluate_runs([rep], unapproved)
        self.assertEqual(decision["status"], "blocked_correctness")
        self.assertEqual(code, 1)

    def test_unapproved_timing_is_informational(self) -> None:
        unapproved = {"approved": False, "metrics": APPROVED_THRESHOLDS["metrics"]}
        rep = make_report("a", "b", rel_delta=0.80, abs_delta=5000.0)
        decision, code = confirm_regression.evaluate_runs([rep], unapproved)
        self.assertEqual(decision["status"], "informational")
        self.assertEqual(code, 0)

    def test_single_breach_requests_retest(self) -> None:
        r1 = make_report("a", "b", rel_delta=0.25, abs_delta=2000.0)
        decision, code = confirm_regression.evaluate_runs([r1], APPROVED_THRESHOLDS)
        self.assertEqual(decision["status"], "needs_retest")
        self.assertEqual(code, 2)

    def test_two_of_three_same_direction_confirms_regression(self) -> None:
        r1 = make_report("a", "b", rel_delta=0.25, abs_delta=2000.0)
        r2 = make_report("a", "b", rel_delta=0.01, abs_delta=50.0)
        r3 = make_report("a", "b", rel_delta=0.20, abs_delta=1800.0)
        decision, code = confirm_regression.evaluate_runs([r1, r2, r3], APPROVED_THRESHOLDS)
        self.assertEqual(decision["status"], "regression_confirmed")
        self.assertEqual(code, 1)

    def test_opposite_direction_does_not_confirm_regression(self) -> None:
        r1 = make_report("a", "b", rel_delta=0.25, abs_delta=2000.0)
        r2 = make_report("a", "b", rel_delta=-0.25, abs_delta=-2000.0)
        r3 = make_report("a", "b", rel_delta=0.02, abs_delta=100.0)
        decision, code = confirm_regression.evaluate_runs([r1, r2, r3], APPROVED_THRESHOLDS)
        self.assertEqual(decision["status"], "pass")
        self.assertEqual(code, 0)

    def test_missing_metric_stays_incomplete(self) -> None:
        r1 = make_report("a", "b", include_metric=False)
        decision, code = confirm_regression.evaluate_runs([r1], APPROVED_THRESHOLDS)
        self.assertEqual(decision["status"], "incomplete")
        self.assertEqual(code, 2)

    def test_zero_baseline_uses_abs_delta(self) -> None:
        r1 = make_report("a", "b", base_med=0.0, abs_delta=800.0, zero_base=True)
        r2 = make_report("a", "b", base_med=0.0, abs_delta=900.0, zero_base=True)
        r3 = make_report("a", "b", base_med=0.0, abs_delta=10.0, zero_base=True)
        decision, code = confirm_regression.evaluate_runs([r1, r2, r3], APPROVED_THRESHOLDS)
        self.assertEqual(decision["status"], "regression_confirmed")
        self.assertEqual(code, 1)


class TestHistory(unittest.TestCase):
    def test_partitions_separate_profiles_and_render_svg(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            t = Path(tmp)
            hist = t / "runs.jsonl"
            r_tag = make_report("111", "aaa", tags=["v0.3.0"], features="sqlite", base_med=1000.0, abs_delta=0.0)
            r_tag["head_ref"] = "v0.3.0"
            r_main = make_report("aaa", "bbb", features="sqlite", base_med=1000.0, abs_delta=100.0)
            r_main["head_ref"] = "main"
            r_main["metrics"]["B01_protocol/decode_100_notifs"]["head_p99"] = 1234.5
            r_head = make_report("bbb", "ccc", tags=["v0.3.1"], features="sqlite", base_med=1100.0, abs_delta=100.0)
            r_head["head_ref"] = "v0.3.1"
            r_head["metrics"]["B01_protocol/decode_100_notifs"]["head_p99"] = 1400.0
            history.append_history(hist, r_tag)
            history.append_history(hist, r_main)
            history.append_history(hist, r_head)
            history.append_history(hist, make_report("bbb", "ccc", features="full"))
            paths = history.render_charts_and_index(hist, t / "charts")
            svgs = [p for p in paths if p.suffix == ".svg"]
            self.assertEqual(len(svgs), 2)
            idx_text = (t / "charts" / "HISTORY.md").read_text(encoding="utf-8")
            self.assertIn("linux|release|ci|sqlite|1.0.0", idx_text)
            self.assertIn("linux|release|ci|full|1.0.0", idx_text)
            self.assertIn("vs main `+9.09%`", idx_text)
            self.assertIn("vs prev tag `+20.00%`", idx_text)
            self.assertIn("p99 `1,400.0 ns`", idx_text)
            svg_text = svgs[0].read_text(encoding="utf-8")
            self.assertTrue(svg_text.startswith("<svg"))


if __name__ == "__main__":
    unittest.main()
