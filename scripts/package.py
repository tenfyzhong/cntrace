#!/usr/bin/env python3

import argparse
import gzip
import hashlib
import json
from pathlib import Path
import re
import shutil
import subprocess
import tarfile
import tempfile
import textwrap
import tomllib
import zipfile


REPOSITORY = "tenfyzhong/cntrace"
FORMULA = "tenfyzhong/tap/cntrace"
TAP_FORMULA_PATH = "Library/Taps/tenfyzhong/homebrew-tap/Formula/cntrace.rb"
ROOT = Path(__file__).resolve().parent.parent
DOCUMENTS = ("README.md", "README.zh-CN.md", "LICENSE", "THIRD_PARTY.md")
COMPLETIONS = {
    "completions/cntrace.bash": ("bash", "cntrace"),
    "completions/_cntrace": ("zsh", "_cntrace"),
    "completions/cntrace.fish": ("fish", "cntrace.fish"),
}
TARGETS = {
    "x86_64-unknown-linux-gnu": ("linux-x86_64", "tar.gz"),
    "aarch64-unknown-linux-gnu": ("linux-arm64", "tar.gz"),
    "x86_64-apple-darwin": ("macos-x86_64", "tar.gz"),
    "aarch64-apple-darwin": ("macos-arm64", "tar.gz"),
    "x86_64-pc-windows-msvc": ("windows-x86_64", "zip"),
    "aarch64-pc-windows-msvc": ("windows-arm64", "zip"),
}
BOTTLE_TAGS = (
    "sequoia", "arm64_sequoia", "tahoe", "arm64_tahoe", "arm64_golden_gate",
    "x86_64_linux", "arm64_linux",
)
BOTTLE_MANIFEST = "cntrace-bottles.json"
CHECKSUMS = "SHA256SUMS"


def stable_version(version):
    if not re.fullmatch(r"(0|[1-9][0-9]*)(\.(0|[1-9][0-9]*)){2}", version):
        raise ValueError("Expected a stable version tag in X.Y.Z form")
    return version


def check_version(version, manifest):
    stable_version(version)
    with manifest.open("rb") as handle:
        cargo_version = tomllib.load(handle)["package"]["version"]
    if version != cargo_version:
        raise ValueError(f"Version {version} does not match Cargo version {cargo_version}")


def archive_name(version, target):
    stable_version(version)
    if target not in TARGETS:
        raise ValueError(f"Unsupported release target: {target}")
    platform, extension = TARGETS[target]
    return f"cntrace-{version}-{platform}.{extension}"


def create_archive(version, target, binary, output, source_root=ROOT):
    name = archive_name(version, target)
    is_zip = name.endswith(".zip")
    executable = "cntrace.exe" if is_zip else "cntrace"
    files = [(executable, binary, 0o755)]
    files.extend((name, source_root / name, 0o644) for name in (*DOCUMENTS, *COMPLETIONS))
    for _, path, _ in files:
        if not path.is_file():
            raise FileNotFoundError(path)

    output.mkdir(parents=True, exist_ok=True)
    result = output / name
    # Use a temporary sibling so a failed write cannot expose a partial archive.
    with tempfile.TemporaryDirectory(dir=output) as temporary:
        archive = Path(temporary) / name
        if is_zip:
            with zipfile.ZipFile(archive, "w") as destination:
                for member, path, mode in files:
                    info = zipfile.ZipInfo(member)
                    info.create_system = 3
                    info.external_attr = (0o100000 | mode) << 16
                    info.compress_type = zipfile.ZIP_DEFLATED
                    with path.open("rb") as source, destination.open(info, "w") as entry:
                        shutil.copyfileobj(source, entry)
        else:
            with archive.open("wb") as stream:
                with gzip.GzipFile(filename="", fileobj=stream, mode="wb", mtime=0) as compressed:
                    with tarfile.open(fileobj=compressed, mode="w|") as destination:
                        for member, path, mode in files:
                            info = tarfile.TarInfo(member)
                            info.size = path.stat().st_size
                            info.mode = mode
                            with path.open("rb") as source:
                                destination.addfile(info, source)
        archive.replace(result)
    return result


def sha256(path):
    with path.open("rb") as handle:
        return hashlib.file_digest(handle, "sha256").hexdigest()


def require_hex(value, length, description):
    if not isinstance(value, str) or not re.fullmatch(f"[0-9a-f]{{{length}}}", value):
        raise ValueError(f"Invalid {description}")
    return value


def require_revision(revision):
    # Both SHA-1 and SHA-256 repositories use full lowercase Git object IDs.
    if not isinstance(revision, str) or not re.fullmatch(r"[0-9a-f]{40}(?:[0-9a-f]{24})?", revision):
        raise ValueError("Invalid source commit")


def render_completions(root):
    # The formula must be self-contained even if the tagged source predates
    # these packaging files. Single-quoted heredocs preserve shell syntax.
    blocks = []
    for name, (shell, filename) in COMPLETIONS.items():
        script = (root / name).read_text(encoding="utf-8")
        marker = f"CNTRACE_{shell.upper()}"
        if not script.strip() or any(line.strip() == marker for line in script.splitlines()):
            raise ValueError(f"Invalid completion file: {name}")
        blocks.append(
            f"""    ({shell}_completion/"{filename}").write <<~'{marker}'\n"""
            + textwrap.indent(script.rstrip("\n"), "      ")
            + f"\n    {marker}"
        )
    return "\n".join(blocks)


def render_formula(version, source_sha256, completion_root=ROOT):
    stable_version(version)
    require_hex(source_sha256, 64, "source archive SHA-256")
    path = ROOT / ".github" / "homebrew" / "cntrace.rb.in"
    return (
        path.read_text(encoding="utf-8")
        .replace("@VERSION@", version)
        .replace("@SOURCE_SHA256@", source_sha256)
        .replace("@COMPLETIONS@", render_completions(completion_root))
    )


def bottle_root(version):
    return f"https://github.com/{REPOSITORY}/releases/download/{stable_version(version)}"


def verify_bottle(raw, version, platform, directory):
    suffix = f"{version}.{platform}.bottle.tar.gz"
    filename = f"cntrace-{suffix}"
    try:
        if set(raw) != {FORMULA}:
            raise ValueError(f"Unexpected formula in bottle metadata for {platform}")
        formula = raw[FORMULA]["formula"]
        bottle = raw[FORMULA]["bottle"]
        tags = bottle["tags"]
        spec = tags[platform]
        if (
            formula["name"] != "cntrace"
            or formula["path"] != TAP_FORMULA_PATH
            or formula["pkg_version"] != version
            or bottle["root_url"] != bottle_root(version)
            or bottle["rebuild"] != 0
            or set(tags) != {platform}
            or spec["filename"] != filename
            or spec["local_filename"] != f"cntrace--{suffix}"
        ):
            raise ValueError(f"Unexpected bottle metadata for {platform}")
        expected_sha = require_hex(spec["sha256"], 64, "bottle SHA-256")
    except (KeyError, TypeError) as error:
        raise ValueError(f"Malformed bottle metadata for {platform}") from error
    path = directory / filename
    if sha256(path) != expected_sha:
        raise ValueError(f"Checksum mismatch for {filename}")
    return path


def save_json(path, content):
    path.write_text(json.dumps(content, indent=2, sort_keys=True) + "\n", encoding="utf-8")


def prepare_release(version, revision, source_sha256, directory):
    stable_version(version)
    require_revision(revision)
    require_hex(source_sha256, 64, "source archive SHA-256")
    files = [directory / archive_name(version, target) for target in TARGETS]
    metadata = {}
    for platform in BOTTLE_TAGS:
        path = directory / f"cntrace--{version}.{platform}.bottle.json"
        metadata[platform] = json.loads(path.read_text(encoding="utf-8"))
        files.append(verify_bottle(metadata[platform], version, platform, directory))
    for file in files:
        if file.stat().st_size == 0:
            raise ValueError(f"Empty release asset: {file.name}")
    manifest = directory / BOTTLE_MANIFEST
    save_json(manifest, {
        "version": version, "revision": revision, "source_sha256": source_sha256, "bottles": metadata,
    })
    files.append(manifest)
    checksums = directory / CHECKSUMS
    checksums.write_bytes("".join(
        f"{sha256(file)}  {file.name}\n" for file in sorted(files)
    ).encode("ascii"))
    return files + [checksums]


def read_published_bottles(version, revision, directory):
    require_revision(revision)
    raw = json.loads((directory / BOTTLE_MANIFEST).read_text(encoding="utf-8"))
    if raw.get("version") != version or raw.get("revision") != revision:
        raise ValueError("The bottle manifest does not match the release tag and commit")
    source_sha256 = require_hex(raw.get("source_sha256"), 64, "source archive SHA-256")
    if set(raw.get("bottles", {})) != set(BOTTLE_TAGS):
        raise ValueError("The bottle manifest does not contain the expected platform set")
    metadata = {}
    for platform in BOTTLE_TAGS:
        metadata[platform] = raw["bottles"][platform]
        verify_bottle(metadata[platform], version, platform, directory)
    return source_sha256, metadata


def missing_release_assets(files, uploaded):
    remaining = {file.name: file for file in files}
    for asset in uploaded:
        name = asset["name"]
        if name not in remaining:
            raise ValueError(f"Unexpected existing release asset: {name}")
        file = remaining.pop(name)
        if asset["state"] != "uploaded" or asset["digest"] != f"sha256:{sha256(file)}":
            raise ValueError(f"Existing release asset differs: {name}")
    return list(remaining.values())


def gh_json(arguments, missing_ok=False):
    result = subprocess.run(["gh", *arguments], capture_output=True, text=True, check=False)
    if result.returncode != 0:
        if missing_ok and "HTTP 404" in result.stderr:
            return None
        raise ValueError(result.stderr.strip())
    return json.loads(result.stdout)


def publish_release(version, revision, files):
    tag_commit = gh_json(["api", f"repos/{REPOSITORY}/commits/refs/tags/{version}"])["sha"]
    if tag_commit != revision:
        raise ValueError("The release tag no longer points to the tested commit")
    endpoint = f"repos/{REPOSITORY}/releases/tags/{version}"
    release = gh_json(["api", endpoint], missing_ok=True)
    if release is None:
        # A tag lookup can omit drafts. Match a previously interrupted release by tag.
        releases = gh_json(["api", "--paginate", "--slurp", f"repos/{REPOSITORY}/releases"])
        release = next((item for page in releases for item in page if item["tag_name"] == version), None)
    if release is None:
        subprocess.run(["gh", "release", "create", version, "--repo", REPOSITORY,
                        "--verify-tag", "--draft", "--generate-notes", "--title", version], check=True)
        release = gh_json(["release", "view", version, "--repo", REPOSITORY,
                           "--json", "databaseId,isDraft,isPrerelease,assets"])
        if not release["isDraft"] or release["isPrerelease"]:
            raise ValueError("Expected a draft stable release")
        release_id = release["databaseId"]
    else:
        if release["prerelease"]:
            raise ValueError("Expected a stable release")
        missing = missing_release_assets(files, release["assets"])
        if not release["draft"]:
            if missing:
                raise ValueError("Published release is missing expected assets")
            return
        release_id = release["id"]

    release_endpoint = f"repos/{REPOSITORY}/releases/{release_id}"
    draft = gh_json(["api", release_endpoint])
    missing = missing_release_assets(files, draft["assets"])
    if missing:
        subprocess.run(["gh", "release", "upload", version, "--repo", REPOSITORY,
                        *map(str, missing)], check=True)
    verified = gh_json(["api", release_endpoint])
    if missing_release_assets(files, verified["assets"]):
        raise ValueError("Some release assets were not uploaded")
    subprocess.run(["gh", "release", "edit", version, "--repo", REPOSITORY, "--draft=false"], check=True)


def cli():
    parser = argparse.ArgumentParser(description="Build and verify cntrace release assets")
    commands = parser.add_subparsers(dest="command", required=True)
    archive = commands.add_parser("archive")
    archive.add_argument("--version", required=True)
    archive.add_argument("--target", required=True, choices=TARGETS)
    archive.add_argument("--binary", required=True, type=Path)
    archive.add_argument("--output", required=True, type=Path)
    version = commands.add_parser("check-version")
    version.add_argument("--version", required=True)
    formula = commands.add_parser("formula")
    formula.add_argument("--version", required=True)
    formula.add_argument("--source-sha256", required=True)
    formula.add_argument("--output", required=True, type=Path)
    publish = commands.add_parser("publish")
    publish.add_argument("--version", required=True)
    publish.add_argument("--revision", required=True)
    publish.add_argument("--source-sha256", required=True)
    publish.add_argument("--directory", required=True, type=Path)
    unpack = commands.add_parser("unpack-bottles")
    unpack.add_argument("--version", required=True)
    unpack.add_argument("--revision", required=True)
    unpack.add_argument("--directory", required=True, type=Path)
    unpack.add_argument("--output", required=True, type=Path)
    args = parser.parse_args()

    try:
        match args.command:
            case "archive":
                check_version(args.version, ROOT / "Cargo.toml")
                print(create_archive(args.version, args.target, args.binary, args.output))
            case "check-version":
                check_version(args.version, ROOT / "Cargo.toml")
            case "formula":
                args.output.write_text(render_formula(args.version, args.source_sha256), encoding="utf-8")
            case "publish":
                files = prepare_release(args.version, args.revision, args.source_sha256, args.directory)
                publish_release(args.version, args.revision, files)
            case "unpack-bottles":
                source_sha256, metadata = read_published_bottles(args.version, args.revision, args.directory)
                args.output.mkdir(parents=True, exist_ok=True)
                for platform, content in metadata.items():
                    save_json(args.output / f"{platform}.bottle.json", content)
                print(source_sha256)
    except (OSError, ValueError, subprocess.CalledProcessError) as error:
        parser.exit(status=1, message=f"{error}\n")


if __name__ == "__main__":
    cli()
