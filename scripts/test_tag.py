import json
import tempfile
import unittest
from pathlib import Path
from unittest.mock import Mock

from tag import ReleaseError, prepare_release


COMMIT = "a" * 40
VERSION = "0.1.0"
TAG = f"refs/tags/{VERSION}"
REMOTE = "git@github.com:tenfyzhong/cntrace.git"
RUNS = (
    "gh", "api", "--method", "GET",
    "repos/tenfyzhong/cntrace/actions/workflows/test.yml/runs",
    "-f", f"head_sha={COMMIT}", "-f", "branch=main", "-f", "event=push",
    "-f", "per_page=1",
)
JOBS = (
    "gh", "api", "--method", "GET",
    "repos/tenfyzhong/cntrace/actions/runs/123/attempts/2/jobs",
    "-f", "per_page=100",
)
TAG_REMOTE = ("git", "ls-remote", "--refs", "origin", TAG)


class PrepareReleaseTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.repository = Path(temp.name)
        (self.repository / "Cargo.toml").write_text(
            '[package]\nname = "cntrace"\nversion = "0.1.0"\n', encoding="utf-8"
        )
        self.run_info = dict(
            id=123,
            run_attempt=2,
            head_sha=COMMIT,
            head_branch="main",
            event="push",
            conclusion="success",
            status="completed",
        )
        self.gate = dict(name="CI Gate", status="completed", conclusion="success")
        self.commands = {
            ("git", "symbolic-ref", "--quiet", "--short", "HEAD"): "main",
            ("git", "status", "--porcelain", "--untracked-files=all"): "",
            ("git", "remote", "get-url", "origin"): REMOTE,
            ("git", "remote", "get-url", "--push", "--all", "origin"): REMOTE,
            ("git", "rev-parse", "HEAD"): COMMIT,
            ("git", "ls-remote", "--refs", "origin", "refs/heads/main"):
                f"{COMMIT}\trefs/heads/main",
            TAG_REMOTE: "",
            ("git", "tag", "--list", VERSION): "",
            ("git", "tag", "--annotate", VERSION, COMMIT, "--message", f"Release {VERSION}"): "",
            ("git", "push", "--no-follow-tags", "origin", f"{TAG}:{TAG}"): "",
        }
        self.execute = Mock(side_effect=self.run_command)

    def run_command(self, *command):
        if command == RUNS:
            return json.dumps({"workflow_runs": [self.run_info]})
        if command == JOBS:
            return json.dumps({"jobs": [self.gate]})
        return self.commands[command]

    def validate(self, version=VERSION, *, dry_run=False):
        return prepare_release(self.repository, version, self.execute, dry_run=dry_run)

    def assert_no_push(self):
        self.assertTrue(all(call.args[:2] != ("git", "push") for call in self.execute.call_args_list))

    def test_only_accepts_untagged_release_version_matching_cargo(self):
        for name in ("v0.1.0", "00.1.0", "0.1.0-rc.1", "0.1.1", "0.1.0\nfoo"):
            with self.subTest(name=name), self.assertRaises(ReleaseError):
                self.validate(name)
        self.execute.assert_not_called()

    def test_requires_clean_main_with_up_to_date_origin(self):
        for command, output in (
            (("git", "symbolic-ref", "--quiet", "--short", "HEAD"), "feat/cntrace"),
            (("git", "status", "--porcelain", "--untracked-files=all"), "?? private.txt"),
            (("git", "remote", "get-url", "--push", "--all", "origin"), "git@github.com:example/fork.git"),
            (("git", "ls-remote", "--refs", "origin", "refs/heads/main"), "b" * 40 + "\trefs/heads/main"),
        ):
            with self.subTest(command=command):
                original = self.commands[command]
                self.commands[command] = output
                with self.assertRaises(ReleaseError):
                    self.validate()
                self.commands[command] = original
        self.assert_no_push()

    def test_release_requires_successful_push_ci_and_gate_on_exact_commit(self):
        for record, field, value in (
            (self.run_info, "head_sha", "b" * 40),
            (self.run_info, "event", "pull_request"),
            (self.run_info, "status", "in_progress"),
            (self.run_info, "conclusion", "failure"),
            (self.gate, "name", "Test"),
            (self.gate, "conclusion", "skipped"),
        ):
            with self.subTest(field=field, value=value):
                original = record[field]
                record[field] = value
                with self.assertRaises(ReleaseError):
                    self.validate()
                record[field] = original
        self.assert_no_push()

    def test_dry_run_performs_no_writes(self):
        self.assertEqual(self.validate(dry_run=True), COMMIT)
        self.assert_no_push()
        self.assertTrue(all("--annotate" not in call.args for call in self.execute.call_args_list))

    def test_creates_and_pushes_only_an_annotated_release_tag(self):
        self.assertEqual(self.validate(), COMMIT)
        self.execute.assert_any_call("git", "tag", "--annotate", VERSION, COMMIT, "--message", f"Release {VERSION}")
        self.execute.assert_called_with("git", "push", "--no-follow-tags", "origin", f"{TAG}:{TAG}")

    def test_refuses_existing_remote_tag(self):
        self.commands[TAG_REMOTE] = f"{COMMIT}\t{TAG}"
        with self.assertRaises(ReleaseError):
            self.validate()
        self.assert_no_push()

    def test_reuses_a_matching_annotated_tag_after_a_failed_push(self):
        self.set_local_tag(COMMIT)
        self.validate()
        self.assertTrue(all("--annotate" not in call.args for call in self.execute.call_args_list))
        self.execute.assert_called_with("git", "push", "--no-follow-tags", "origin", f"{TAG}:{TAG}")

    def test_refuses_to_reuse_a_tag_for_another_commit(self):
        self.set_local_tag("c" * 40)
        with self.assertRaises(ReleaseError):
            self.validate()
        self.assert_no_push()

    def set_local_tag(self, commit):
        self.commands[("git", "tag", "--list", VERSION)] = VERSION
        self.commands[("git", "rev-parse", f"{TAG}^{{tag}}", f"{TAG}^{{commit}}")] = f"{'b' * 40}\n{commit}"


if __name__ == "__main__":
    unittest.main()
