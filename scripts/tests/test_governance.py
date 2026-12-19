"""Unit tests for MaxRust governance scripts (AG-01, AG-05, AG-07)."""

from __future__ import annotations

import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

SCRIPTS_DIR = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(SCRIPTS_DIR))

import check_boundaries  # noqa: E402
import check_docs  # noqa: E402
import risk_classify  # noqa: E402

ROOT = SCRIPTS_DIR.parent
RULES = json.loads((ROOT / ".github" / "policy" / "risk-rules.json").read_text(encoding="utf-8"))


class TestCheckDocs(unittest.TestCase):
    def test_broken_link_detected(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "agent_docs").mkdir()
            doc = root / "agent_docs" / "index.md"
            doc.write_text("See [missing](does_not_exist.md).\n", encoding="utf-8")
            errs = check_docs.check_links([doc], root)
            self.assertEqual(len(errs), 1)
            self.assertIn("does_not_exist.md", errs[0])

    def test_local_only_plan_link_allowed_when_absent(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            doc = root / "README.md"
            doc.write_text("See [plan](docs/plans/0.3.0-0.7.0/README.md).\n", encoding="utf-8")
            errs = check_docs.check_links([doc], root)
            self.assertEqual(errs, [])


class TestCheckBoundaries(unittest.TestCase):
    def test_reverse_dep_to_max_client_blocked(self) -> None:
        baseline = {
            "workspace_deps": {"max-proto": [], "max-client": ["max-proto"]},
            "workspace_features": {"max-proto": [], "max-client": ["default"]},
        }
        deps = {"max-proto": ["max-client"], "max-client": ["max-proto"]}
        feats = {"max-proto": [], "max-client": ["default"]}
        errs = check_boundaries.check_deps_and_features(deps, feats, baseline)
        self.assertTrue(any("reverse dependency" in e for e in errs))

    def test_removed_feature_blocked(self) -> None:
        baseline = {
            "workspace_deps": {"max-client": []},
            "workspace_features": {"max-client": ["default", "sqlite"]},
        }
        errs = check_boundaries.check_deps_and_features(
            {"max-client": []}, {"max-client": ["default"]}, baseline
        )
        self.assertTrue(any("sqlite" in e for e in errs))

    def test_new_prod_unwrap_blocked(self) -> None:
        baseline = {"prod_patterns": {"crates/max-proto/src/frame.rs": {"unwrap": 0}}}
        prod = {"crates/max-proto/src/frame.rs": {"unwrap": 1}}
        errs = check_boundaries.check_prod_patterns(prod, baseline)
        self.assertEqual(len(errs), 1)
        self.assertIn("unwrap", errs[0])


class TestRiskClassify(unittest.TestCase):
    def test_normal_test_addition_is_normal_risk(self) -> None:
        ns = [("M", ["crates/max-client/src/cache.rs"])]
        patch = (
            "+++ b/crates/max-client/src/cache.rs\n"
            "+    #[test]\n"
            "+    fn duplicate_without_unread_does_not_double_count() {\n"
            "+        assert_eq!(1, 1);\n"
            "+    }\n"
        )
        res = risk_classify.analyze_diff(ns, patch, RULES)
        self.assertEqual(res["risk"], "normal")

    def test_added_ignore_is_critical(self) -> None:
        ns = [("M", ["crates/max-client/src/cache.rs"])]
        patch = "+++ b/crates/max-client/src/cache.rs\n+    #[ignore]\n"
        res = risk_classify.analyze_diff(ns, patch, RULES)
        self.assertEqual(res["risk"], "critical")
        self.assertTrue(any("ignored_test" in r for r in res["reasons"]))

    def test_net_test_removal_is_critical(self) -> None:
        ns = [("M", ["crates/max-client/src/cache.rs"])]
        patch = "+++ b/crates/max-client/src/cache.rs\n-    #[test]\n-    fn old_test() {}\n"
        res = risk_classify.analyze_diff(ns, patch, RULES)
        self.assertEqual(res["risk"], "critical")
        self.assertTrue(any("net_test_removal" in r for r in res["reasons"]))

    def test_rename_out_of_critical_path_still_critical(self) -> None:
        ns = [("R100", [".github/policy/risk-rules.json", "docs/moved.json"])]
        res = risk_classify.analyze_diff(ns, "", RULES)
        self.assertEqual(res["risk"], "critical")
        self.assertTrue(any(".github/" in r for r in res["reasons"]))

    def test_ci_edit_is_critical(self) -> None:
        ns = [("M", [".github/workflows/ci.yml"])]
        res = risk_classify.analyze_diff(ns, "", RULES)
        self.assertEqual(res["risk"], "critical")

    def test_sqlite_schema_edit_in_store_is_critical(self) -> None:
        ns = [("M", ["crates/max-client/src/store/sqlite.rs"])]
        patch = '+++ b/crates/max-client/src/store/sqlite.rs\n+"CREATE TABLE IF NOT EXISTS foo (id INT)",\n'
        res = risk_classify.analyze_diff(ns, patch, RULES)
        self.assertEqual(res["risk"], "critical")

    def test_removed_public_struct_field_is_critical(self) -> None:
        ns = [("M", ["crates/max-client/src/api/chats.rs"])]
        patch = (
            "diff --git a/crates/max-client/src/api/chats.rs b/crates/max-client/src/api/chats.rs\n"
            "--- a/crates/max-client/src/api/chats.rs\n"
            "+++ b/crates/max-client/src/api/chats.rs\n"
            "-    pub global_expanded_limit: i32,\n"
        )
        res = risk_classify.analyze_diff(ns, patch, RULES)
        self.assertEqual(res["risk"], "critical")
        self.assertTrue(any("removed_public_field" in r for r in res["reasons"]))

    def test_removed_public_reexport_and_unsafe_fn_are_critical(self) -> None:
        ns = [("M", ["crates/max-client/src/api/chats.rs"])]
        patch = (
            "diff --git a/crates/max-client/src/api/chats.rs b/crates/max-client/src/api/chats.rs\n"
            "--- a/crates/max-client/src/api/chats.rs\n"
            "+++ b/crates/max-client/src/api/chats.rs\n"
            "-pub use crate::foo::Bar;\n"
            "-pub unsafe fn raw_op() {}\n"
        )
        res = risk_classify.analyze_diff(ns, patch, RULES)
        self.assertEqual(res["risk"], "critical")
        self.assertTrue(any("removed_public_item" in r and "Bar" in r for r in res["reasons"]))
        self.assertTrue(any("removed_public_item" in r and "raw_op" in r for r in res["reasons"]))

    def test_deleted_whole_test_file_is_critical(self) -> None:
        ns = [
            ("M", ["README.md"]),
            ("D", ["crates/max-client/tests/regression.rs"]),
        ]
        patch = (
            "diff --git a/README.md b/README.md\n"
            "--- a/README.md\n"
            "+++ b/README.md\n"
            "+doc tweak\n"
            "diff --git a/crates/max-client/tests/regression.rs b/crates/max-client/tests/regression.rs\n"
            "deleted file mode 100644\n"
            "--- a/crates/max-client/tests/regression.rs\n"
            "+++ /dev/null\n"
            "@@ -1,4 +0,0 @@\n"
            "-#[test]\n"
            "-fn regression_case() {\n"
            "-    assert_eq!(1, 1);\n"
            "-}\n"
        )
        res = risk_classify.analyze_diff(ns, patch, RULES)
        self.assertEqual(res["risk"], "critical")
        self.assertTrue(any("net_test_removal" in r and "regression.rs" in r for r in res["reasons"]))

    def test_check_boundaries_detects_deleted_whole_test_file(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            repo = Path(tmp)
            subprocess.check_call(["git", "init", "-q"], cwd=repo)
            subprocess.check_call(["git", "config", "user.email", "t@example.com"], cwd=repo)
            subprocess.check_call(["git", "config", "user.name", "Test"], cwd=repo)
            test_file = repo / "crates" / "max-client" / "tests" / "regression.rs"
            test_file.parent.mkdir(parents=True)
            test_file.write_text("#[test]\nfn regression_case() { assert_eq!(1, 1); }\n", encoding="utf-8")
            (repo / "README.md").write_text("hi\n", encoding="utf-8")
            subprocess.check_call(["git", "add", "."], cwd=repo)
            subprocess.check_call(["git", "commit", "-q", "-m", "base"], cwd=repo)
            base = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=repo, text=True).strip()

            (repo / "README.md").write_text("hi there\n", encoding="utf-8")
            test_file.unlink()
            subprocess.check_call(["git", "add", "-A"], cwd=repo)
            subprocess.check_call(["git", "commit", "-q", "-m", "delete test"], cwd=repo)

            errs, _ = check_boundaries.check_git_diff(repo, base)
            self.assertTrue(any("net test attribute removal" in e and "regression.rs" in e for e in errs))

    def test_cli_end_to_end_on_temp_repo(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            repo = Path(tmp)
            subprocess.check_call(["git", "init", "-q"], cwd=repo)
            subprocess.check_call(["git", "config", "user.email", "t@example.com"], cwd=repo)
            subprocess.check_call(["git", "config", "user.name", "Test"], cwd=repo)
            (repo / "README.md").write_text("hello\n", encoding="utf-8")
            subprocess.check_call(["git", "add", "README.md"], cwd=repo)
            subprocess.check_call(["git", "commit", "-q", "-m", "base"], cwd=repo)
            base = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=repo, text=True).strip()
            (repo / "README.md").write_text("hello world\n", encoding="utf-8")
            subprocess.check_call(["git", "add", "README.md"], cwd=repo)
            subprocess.check_call(["git", "commit", "-q", "-m", "doc"], cwd=repo)
            head = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=repo, text=True).strip()

            out = subprocess.check_output(
                [
                    sys.executable,
                    str(SCRIPTS_DIR / "risk_classify.py"),
                    "--root",
                    str(repo),
                    "--base",
                    base,
                    "--head",
                    head,
                    "--rules",
                    str(ROOT / ".github" / "policy" / "risk-rules.json"),
                ],
                text=True,
            )
            parsed = json.loads(out)
            self.assertEqual(parsed["risk"], "normal")


if __name__ == "__main__":
    unittest.main()
