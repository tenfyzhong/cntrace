import json
import os
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest.mock import patch

import tap_pr


def git(directory, *args):
    return subprocess.run(
        ["git", "-C", str(directory), *args], check=True, capture_output=True, text=True,
    ).stdout.strip()


class TapPullRequestTest(unittest.TestCase):
    tag = "0.1.1"
    branch = "automation/cntrace-0.1.1"
    branch_ref = f"refs/heads/{branch}"
    source = 'url "https://example.test/cntrace-0.1.1.tar.gz"\n'

    def setUp(self):
        isolated_config = patch.dict(os.environ, {"GIT_CONFIG_GLOBAL": os.devnull, "GIT_CONFIG_NOSYSTEM": "1"})
        isolated_config.start()
        self.addCleanup(isolated_config.stop)
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        root = Path(temporary.name)
        self.origin = root / "origin"
        self.tap = root / "tap"
        git(root, "init", "--bare", "--initial-branch=main", str(self.origin))
        git(root, "clone", str(self.origin), str(self.tap))
        git(self.tap, "config", "user.name", "Tap Test")
        git(self.tap, "config", "user.email", "tap@example.test")
        (self.tap / "README.md").write_text("Tap README\n", encoding="utf-8")
        git(self.tap, "add", "README.md")
        git(self.tap, "commit", "-m", "Initialize tap")
        git(self.tap, "push", "origin", "main")
        self.formula = self.tap / tap_pr.FORMULA
        self.formula.parent.mkdir()
        self.formula.write_text(self.source, encoding="utf-8")
        self.prs = []
        self.calls = []
        mock = patch.object(tap_pr, "gh", side_effect=self.fake_gh)
        mock.start()
        self.addCleanup(mock.stop)

    def fake_gh(self, *args, input_text=None):
        self.calls.append((args, input_text))
        if args[:2] == ("pr", "list"):
            return json.dumps(self.prs)
        if args[:2] == ("pr", "create"):
            self.prs.append({
                "number": 42, "state": "OPEN", "headRefOid": self.remote_head(),
                "isCrossRepository": False, "autoMergeRequest": None,
            })
            return "https://github.com/tenfyzhong/homebrew-tap/pull/42"
        if args[:2] == ("pr", "merge"):
            self.prs[0]["autoMergeRequest"] = {"mergeMethod": "SQUASH"}
            return ""
        self.fail(f"Unexpected GitHub CLI call: {args}")

    def remote_head(self):
        return git(self.origin, "rev-parse", self.branch_ref)

    def test_creates_signed_off_formula_only_commit_then_creates_and_merges_pr(self):
        (self.tap / "README.md").write_text("Unrelated local edit\n", encoding="utf-8")
        tap_pr.publish(self.tap, self.tag)
        revision = self.remote_head()
        self.assertEqual(git(self.origin, "diff", "--name-only", "main", revision), tap_pr.FORMULA)
        self.assertIn("Signed-off-by:", git(self.origin, "log", "-1", "--format=%B", revision))
        self.assertEqual((self.tap / "README.md").read_text(encoding="utf-8"), "Unrelated local edit\n")
        self.assertEqual([args[:2] for args, _ in self.calls], [("pr", "list"), ("pr", "create"), ("pr", "merge")])
        self.assertIn("--body-file", self.calls[1][0])
        self.assertIn("releases/tag/0.1.1", self.calls[1][1])
        self.assertIn("--auto", self.calls[2][0])
        self.assertIn("--squash", self.calls[2][0])
        self.assertEqual(self.calls[2][0][-2:], ("--match-head-commit", revision))

    def test_retry_does_not_push_duplicate_commit_or_create_duplicate_pr(self):
        tap_pr.publish(self.tap, self.tag)
        previous = self.remote_head()
        self.calls.clear()
        tap_pr.publish(self.tap, self.tag)
        self.assertEqual(self.remote_head(), previous)
        self.assertEqual([args[:2] for args, _ in self.calls], [("pr", "list")])

    def test_reuses_existing_branch_before_pr_creation(self):
        tap_pr.publish(self.tap, self.tag)
        previous = self.remote_head()
        self.prs.clear()
        self.calls.clear()
        tap_pr.publish(self.tap, self.tag)
        self.assertEqual(self.remote_head(), previous)
        self.assertEqual([args[:2] for args, _ in self.calls], [("pr", "list"), ("pr", "create"), ("pr", "merge")])

    def test_updates_existing_formula_branch_by_fast_forward(self):
        tap_pr.publish(self.tap, self.tag)
        previous = self.remote_head()
        self.formula.write_text(self.source + "# Verified bottles\n", encoding="utf-8")
        self.calls.clear()
        tap_pr.publish(self.tap, self.tag)
        revision = self.remote_head()
        self.assertNotEqual(revision, previous)
        self.assertEqual(git(self.origin, "rev-parse", revision + "^"), previous)
        self.assertEqual([args[:2] for args, _ in self.calls], [("pr", "list"), ("pr", "merge")])

    def test_refuses_closed_pr_and_branch_with_unrelated_changes(self):
        self.prs.append({"number": 42, "state": "CLOSED", "isCrossRepository": False})
        with self.assertRaisesRegex(ValueError, "closed"):
            tap_pr.publish(self.tap, self.tag)
        self.prs.clear()
        (self.tap / "README.md").write_text("Unexpected branch content\n", encoding="utf-8")
        git(self.tap, "commit", "-am", "Change README")
        git(self.tap, "push", "origin", f"HEAD:{self.branch_ref}")
        previous = self.remote_head()
        with self.assertRaisesRegex(ValueError, "outside"):
            tap_pr.publish(self.tap, self.tag)
        self.assertEqual(self.remote_head(), previous)

    def test_skips_when_main_already_has_exact_formula(self):
        git(self.tap, "add", tap_pr.FORMULA)
        git(self.tap, "commit", "-m", "Install formula")
        git(self.tap, "push", "origin", "main")
        tap_pr.publish(self.tap, self.tag)
        self.assertEqual(self.calls, [])


if __name__ == "__main__":
    unittest.main()
