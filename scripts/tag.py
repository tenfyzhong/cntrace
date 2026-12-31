"""Validate main and push a cntrace release tag."""

import argparse
import json
import re
import subprocess
import sys
import tomllib
from pathlib import Path


REPOSITORY = "tenfyzhong/cntrace"
OFFICIAL_REMOTE = re.compile(
    r"(?:https://github\.com/|ssh://git@github\.com/|git@github\.com:)"
    r"tenfyzhong/cntrace(?:\.git)?/?",
    re.IGNORECASE,
)
RELEASE_VERSION = re.compile(r"(?:0|[1-9][0-9]*)(?:\.(?:0|[1-9][0-9]*)){2}")


class ReleaseError(Exception):
    """A release prerequisite could not be verified."""


def verify_ci(commit, execute):
    runs = json.loads(execute(
        "gh", "api", "--method", "GET",
        f"repos/{REPOSITORY}/actions/workflows/test.yml/runs",
        "-f", f"head_sha={commit}", "-f", "branch=main", "-f", "event=push",
        "-f", "per_page=1",
    ))["workflow_runs"]
    if not runs:
        raise ReleaseError(f"No main CI run found for {commit}.")
    run = runs[0]
    if (run["head_sha"], run["head_branch"], run["event"], run["status"], run["conclusion"]) != (
        commit, "main", "push", "completed", "success",
    ):
        raise ReleaseError(f"The latest main CI run for {commit} must succeed.")
    jobs = json.loads(execute(
        "gh", "api", "--method", "GET",
        f"repos/{REPOSITORY}/actions/runs/{run['id']}/attempts/{run['run_attempt']}/jobs",
        "-f", "per_page=100",
    ))["jobs"]
    gates = [job for job in jobs if job["name"] == "CI Gate"]
    if len(gates) != 1 or (gates[0]["status"], gates[0]["conclusion"]) != ("completed", "success"):
        raise ReleaseError("CI Gate must pass before a release.")


def prepare_release(repository, version, execute, *, dry_run):
    if not RELEASE_VERSION.fullmatch(version):
        raise ReleaseError("VERSION must be a plain release version such as 0.1.0.")
    with (repository / "Cargo.toml").open("rb") as manifest:
        cargo_version = tomllib.load(manifest)["package"]["version"]
    if version != cargo_version:
        raise ReleaseError(f"VERSION {version} does not match Cargo.toml version {cargo_version}.")
    if execute("git", "symbolic-ref", "--quiet", "--short", "HEAD") != "main":
        raise ReleaseError("Run the release from the main branch.")
    if execute("git", "status", "--porcelain", "--untracked-files=all"):
        raise ReleaseError("The main worktree must be clean before a release.")
    remote = execute("git", "remote", "get-url", "origin")
    push_remote = execute("git", "remote", "get-url", "--push", "--all", "origin")
    if not OFFICIAL_REMOTE.fullmatch(remote) or not OFFICIAL_REMOTE.fullmatch(push_remote):
        raise ReleaseError(f"Origin must fetch and push only to github.com/{REPOSITORY}.")

    commit = execute("git", "rev-parse", "HEAD")
    remote_main = execute("git", "ls-remote", "--refs", "origin", "refs/heads/main")
    if remote_main != f"{commit}\trefs/heads/main":
        raise ReleaseError("Local main must match origin main before a release.")

    tag_ref = f"refs/tags/{version}"
    if execute("git", "ls-remote", "--refs", "origin", tag_ref):
        raise ReleaseError(f"Tag {version} already exists on origin. Check its release workflow on GitHub.")
    verify_ci(commit, execute)

    local_tag = execute("git", "tag", "--list", version)
    if local_tag:
        try:
            tag_and_commit = execute("git", "rev-parse", f"{tag_ref}^{{tag}}", f"{tag_ref}^{{commit}}")
        except subprocess.CalledProcessError as error:
            raise ReleaseError(f"Local tag {version} must be an annotated release tag.") from error
        if tag_and_commit.splitlines()[-1] != commit:
            raise ReleaseError(f"Local tag {version} points to a different commit.")
    if not dry_run:
        if not local_tag:
            execute("git", "tag", "--annotate", version, commit, "--message", f"Release {version}")
        execute("git", "push", "--no-follow-tags", "origin", f"{tag_ref}:{tag_ref}")
    return commit


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--version", required=True)
    parser.add_argument("--dry-run", action="store_true", help="Check release prerequisites without writing refs.")
    args = parser.parse_args()
    repository = Path(__file__).resolve().parent.parent

    def execute(*command):
        return subprocess.run(
            command, cwd=repository, check=True, stdout=subprocess.PIPE, text=True,
        ).stdout.strip()

    try:
        commit = prepare_release(repository, args.version, execute, dry_run=args.dry_run)
    except (ReleaseError, OSError, subprocess.CalledProcessError, ValueError, KeyError) as error:
        print(f"Release failed: {error}", file=sys.stderr)
        return 1

    if args.dry_run:
        print(f"Release {args.version} can tag {commit}.")
    else:
        print(f"Pushed {args.version} for {commit}. Watch the Release workflow on GitHub.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
