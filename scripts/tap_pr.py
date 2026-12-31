#!/usr/bin/env python3

import argparse
import json
import os
from pathlib import Path
import re
import subprocess
import tempfile

from package import stable_version


TAP_REPO = "tenfyzhong/homebrew-tap"
FORMULA = "Formula/cntrace.rb"


def run(*args, input_text=None, allowed=(0,)):
    result = subprocess.run(args, input=input_text, text=True, capture_output=True, check=False)
    if result.returncode not in allowed:
        raise ValueError(result.stderr.strip() or f"{args[0]} exited with status {result.returncode}")
    return result


def git(directory, *args):
    return run("git", "-C", str(directory), *args).stdout.strip()


def gh(*args, input_text=None):
    return run("gh", *args, "--repo", TAP_REPO, input_text=input_text).stdout.strip()


def fetch(tap, ref):
    git(tap, "fetch", "--quiet", "--no-tags", "origin", ref)
    return git(tap, "rev-parse", "FETCH_HEAD")


def formula_blob(tap, revision):
    return git(tap, "ls-tree", "--format=%(objectname)", revision, "--", FORMULA)


def push_formula(tap, parent, ref, version):
    with tempfile.TemporaryDirectory(prefix="cntrace-tap-") as temporary:
        checkout = Path(temporary)
        git(tap, "clone", "--quiet", "--shared", "--no-checkout", ".", str(checkout))
        git(checkout, "switch", "--quiet", "--detach", parent)
        formula = checkout / FORMULA
        formula.parent.mkdir(parents=True, exist_ok=True)
        formula.write_bytes((tap / FORMULA).read_bytes())
        git(checkout, "add", "--", FORMULA)
        git(checkout, "-c", "user.name=github-actions[bot]", "-c",
            "user.email=41898282+github-actions[bot]@users.noreply.github.com",
            "-c", "commit.gpgsign=false", "commit", "--signoff", "-m", f"Update cntrace to {version}")
        revision = git(checkout, "rev-parse", "HEAD")
        remote = git(tap, "remote", "get-url", "--push", "origin")
        # Limit authentication to this push. The helper reads GH_TOKEN from the environment.
        git(checkout, "-c", "credential.helper=", "-c", "credential.helper=!gh auth git-credential",
            "push", "--no-follow-tags", remote, f"HEAD:{ref}")
    return revision


def publish(tap, version):
    stable_version(version)
    branch = f"automation/cntrace-{version}"
    ref = f"refs/heads/{branch}"
    desired = git(tap, "hash-object", "--", FORMULA)
    base = fetch(tap, "refs/heads/main")
    current = formula_blob(tap, base)
    if current == desired:
        print("The tap already contains the requested formula.")
        return
    if current != formula_blob(tap, "HEAD"):
        raise ValueError("The tap formula changed on main during the release. Rerun the Homebrew workflow.")

    prs = json.loads(gh("pr", "list", "--base", "main", "--head", branch, "--state", "all",
                        "--json", "number,state,headRefOid,isCrossRepository,autoMergeRequest"))
    matching = [pr for pr in prs if not pr["isCrossRepository"]]
    open_pr = next((pr for pr in matching if pr["state"] == "OPEN"), None)
    if not open_pr and matching:
        raise ValueError("The tap pull request for this release was already closed or merged.")

    lookup = run("git", "-C", str(tap), "ls-remote", "--exit-code", "--refs", "origin", ref, allowed=(0, 2))
    parent = base if lookup.returncode == 2 else fetch(tap, ref)
    changed_paths = git(tap, "diff", "--name-only", "--no-renames", "-z", f"{base}...{parent}").split("\0")
    if any(path and path != FORMULA for path in changed_paths):
        raise ValueError("The tap automation branch contains changes outside the cntrace formula.")

    revision = parent if formula_blob(tap, parent) == desired else push_formula(tap, parent, ref, version)
    if open_pr:
        url = str(open_pr["number"])
        if open_pr["headRefOid"] == revision and open_pr["autoMergeRequest"] is not None:
            print(f"Tap pull request #{url} already has auto-merge enabled.")
            return
    else:
        title = f"Update cntrace to {version}"
        body = (
            f"Install [cntrace {version}](https://github.com/tenfyzhong/cntrace/releases/tag/{version}).\n\n"
            "The release workflow built and verified native Homebrew bottles for all seven supported platforms.\n"
        )
        url = gh("pr", "create", "--base", "main", "--head", branch, "--title", title,
                 "--body-file", "-", input_text=body)
        if not re.fullmatch(r"https://github\.com/tenfyzhong/homebrew-tap/pull/[0-9]+", url):
            raise ValueError("GitHub CLI did not return the created tap pull request URL.")
        print(url)
    gh("pr", "merge", url, "--auto", "--squash", "--match-head-commit", revision)


def main():
    parser = argparse.ArgumentParser(description="Open and auto-merge the cntrace Homebrew tap pull request")
    parser.add_argument("--tap", type=Path, required=True)
    parser.add_argument("--version", required=True)
    args = parser.parse_args()
    if not os.environ.get("GH_TOKEN"):
        parser.exit(1, "Set HOMEBREW_TAP_TOKEN for this repository and retry the Homebrew workflow.\n")
    try:
        publish(args.tap.resolve(), args.version)
    except (OSError, ValueError) as error:
        parser.exit(1, f"{error}\n")


if __name__ == "__main__":
    main()
