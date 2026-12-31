"""Generate the notice bundled with cntrace binaries from the locked dependencies."""

import argparse
import json
from pathlib import Path
import subprocess

from package import ROOT, TARGETS


NOTICE = ROOT / "THIRD_PARTY.md"
TRIPPY_LICENSE = ROOT / "vendor" / "trippy-core" / "LICENSE"
LICENSE_DIR = ROOT / "scripts" / "licenses"
MISSING_LICENSES = {
    ("block2", "0.6.2"): LICENSE_DIR / "objc2-MIT.txt",
    ("dispatch2", "0.3.1"): LICENSE_DIR / "objc2-MIT.txt",
    ("objc2", "0.6.5"): LICENSE_DIR / "objc2-MIT.txt",
    ("objc2-core-foundation", "0.3.2"): LICENSE_DIR / "objc2-MIT.txt",
    ("objc2-encode", "4.1.0"): LICENSE_DIR / "objc2-MIT.txt",
    ("objc2-system-configuration", "0.3.2"): LICENSE_DIR / "objc2-MIT.txt",
    ("trippy-packet", "0.13.0"): TRIPPY_LICENSE,
    ("trippy-privilege", "0.13.0"): TRIPPY_LICENSE,
}
LICENSE_PREFIXES = ("LICENSE", "LICENCE", "COPYRIGHT", "NOTICE", "COPYING", "UNLICENSE")


def cargo(*args):
    return subprocess.check_output(["cargo", *args], cwd=ROOT, encoding="utf-8")


def package_keys(tree):
    keys = set()
    for line in tree.splitlines():
        name, version, *_ = line.split()
        keys.add((name, version.removeprefix("v")))
    return keys


def license_files(package):
    crate = Path(package["manifest_path"]).parent
    files = {path for path in crate.iterdir()
             if path.is_file() and path.name.upper().startswith(LICENSE_PREFIXES)}
    if package["license_file"]:
        files.add(crate / package["license_file"])
    if not files:
        key = (package["name"], package["version"])
        if fallback := MISSING_LICENSES.get(key):
            files.add(fallback)
        else:
            raise ValueError(f"No license text found for {key[0]} {key[1]}")
    return sorted(files)


def license_text(path):
    return "\n".join(line.expandtabs(4).rstrip() for line in path.read_text(encoding="utf-8-sig").splitlines()).strip()


def render():
    keys = set()
    for target in TARGETS:
        keys.update(package_keys(cargo(
            "tree", "--locked", "--target", target, "--edges", "normal,build", "--prefix", "none",
        )))
    packages = json.loads(cargo("metadata", "--locked", "--format-version", "1"))["packages"]
    # The generator is a development dependency whose shell templates ship in releases.
    keys.update((p["name"], p["version"]) for p in packages if p["name"] == "clap_complete")
    keys = {key for key in keys if key[0] != "cntrace"}
    packages = sorted(
        (package for package in packages if (package["name"], package["version"]) in keys),
        key=lambda package: (package["name"], package["version"]),
    )
    if len(packages) != len(keys):
        raise ValueError("Cargo tree and metadata disagree on the dependency set")

    snapshots = sorted((ROOT / "data").glob("dbip-*.mmdb.gz"))
    contributions = (
        "Copyright 2022 [Trippy Contributors](https://github.com/fujiapple852/trippy/graphs/contributors)."
    )
    sections = [
        "# Third-party notices",
        "<!-- Regenerate with python3 scripts/third_party.py. -->",
        "The cntrace code is distributed under the MIT license in the accompanying "
        "[LICENSE](LICENSE). The components below retain their respective licenses.",
        "## IP Geolocation by DB-IP",
        "[DB-IP](https://db-ip.com) provides the embedded [DB-IP Lite](https://db-ip.com/db/lite.php) "
        "databases under the [Creative Commons Attribution 4.0 International license]"
        "(https://creativecommons.org/licenses/by/4.0/). The original database contents are embedded "
        "without modification.",
        "\n".join(f"- [{path.name}](https://download.db-ip.com/free/{path.name})" for path in snapshots),
        "## Trippy",
        contributions + " cntrace includes a modified copy of "
        "[trippy-core 0.13.0](https://github.com/fujiapple852/trippy/tree/0.13.0), "
        "with interface binding and repeated probes at a single TTL. The Apache 2.0 license is reproduced below.",
        "## Rust library",
        "The binaries are built with the Rust standard library. For bundled library components and "
        "their terms, see `COPYRIGHT-library.html` in the Rust toolchain used to build the binary. "
        "The [Rust copyright documentation](https://github.com/rust-lang/rust/blob/main/COPYRIGHT) "
        "describes this report. The Rust Project Contributors' MIT notice is reproduced below.",
        "## Cargo dependency licenses",
        "This inventory covers the locked normal and build dependencies for the release targets "
        "and the clap_complete generator used for the bundled shell scripts. "
        "It includes options declared by each crate and the accompanying license or notice files. "
        "See the [objc2 license declaration](https://github.com/madsmtm/objc2/blob/"
        "7b1abfd750a2cacaea71d6a56ecfb83cb7de560b/LICENSE.md) for the objc2 crates.",
    ]
    texts = {}

    def text_id(path):
        return texts.setdefault(license_text(path), len(texts) + 1)

    text_id(TRIPPY_LICENSE)
    text_id(LICENSE_DIR / "rust-MIT.txt")
    table = ["| Crate | Declared license | Text |", "| --- | --- | --- |"]
    for package in packages:
        name, version = package["name"], package["version"]
        terms = package["license"] or "See license file"
        references = ", ".join(
            f"[{path.name}](#license-text-{text_id(path)})" for path in license_files(package)
        )
        crate = f"[{name} {version}](https://crates.io/crates/{name}/{version})"
        table.append(f"| {crate} | {terms} | {references} |")
    sections.append("\n".join(table))
    sections.append("## License texts")
    for text, number in texts.items():
        sections.append(f"### License text {number}")
        sections.append("\n".join(f"    {line}" if line else "" for line in text.splitlines()))
    return "\n\n".join(sections) + "\n"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true", help="Check that the notice is up to date")
    args = parser.parse_args()
    notice = render()
    if args.check:
        if NOTICE.read_text(encoding="utf-8") != notice:
            parser.exit(1, "Run python3 scripts/third_party.py to refresh THIRD_PARTY.md.\n")
    else:
        NOTICE.write_text(notice, encoding="utf-8", newline="\n")


if __name__ == "__main__":
    main()
