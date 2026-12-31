import gzip
import hashlib
import json
from pathlib import Path
import tarfile
import tempfile
import textwrap
import unittest
import zipfile

import package


RELEASE_DOCUMENTS = ("README.md", "README.zh-CN.md", "LICENSE", "THIRD_PARTY.md")
SHELL_FILES = {
    "completions/cntrace.bash": ("bash_completion", "cntrace"),
    "completions/_cntrace": ("zsh_completion", "_cntrace"),
    "completions/cntrace.fish": ("fish_completion", "cntrace.fish"),
}


class ReleasePackageTest(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)
        self.output = self.root / "dist"
        self.output.mkdir()
        for name in RELEASE_DOCUMENTS:
            (self.root / name).write_text(f"Contents of {name}\n", encoding="utf-8")
        (self.root / "completions").mkdir()
        for name in SHELL_FILES:
            (self.root / name).write_text(f"# {name}\n  echo '${{value}}'\n", encoding="utf-8")
        self.binary = self.root / "compiled-binary"
        self.binary.write_bytes(b"fake compiled binary")

    def test_tar_archive_contains_executable_and_licenses_and_is_reproducible(self):
        name = package.archive_name("0.1.0", "aarch64-apple-darwin")
        self.assertEqual(name, "cntrace-0.1.0-macos-arm64.tar.gz")
        result = package.create_archive(
            "0.1.0", "aarch64-apple-darwin", self.binary, self.output, self.root
        )
        self.assertEqual(result, self.output / name)
        before = result.read_bytes()
        self.binary.touch()
        package.create_archive("0.1.0", "aarch64-apple-darwin", self.binary, self.output, self.root)
        self.assertEqual(result.read_bytes(), before)
        self.assertTrue(gzip.decompress(before))
        with tarfile.open(result, "r:gz") as archive:
            self.assertEqual(archive.getnames(), ["cntrace", *RELEASE_DOCUMENTS, *SHELL_FILES])
            for name in SHELL_FILES:
                self.assertEqual(archive.extractfile(name).read(), (self.root / name).read_bytes())
            self.assertEqual(archive.getmember("cntrace").mode, 0o755)
            self.assertEqual(archive.extractfile("cntrace").read(), self.binary.read_bytes())

    def test_windows_archive_contains_exe_and_licenses(self):
        result = package.create_archive(
            "0.1.0", "aarch64-pc-windows-msvc", self.binary, self.output, self.root
        )
        self.assertEqual(result.name, "cntrace-0.1.0-windows-arm64.zip")
        with zipfile.ZipFile(result) as archive:
            self.assertEqual(archive.namelist(), ["cntrace.exe", *RELEASE_DOCUMENTS, *SHELL_FILES])
            for name in SHELL_FILES:
                self.assertEqual(archive.read(name), (self.root / name).read_bytes())
            self.assertEqual(archive.read("cntrace.exe"), self.binary.read_bytes())

    def test_all_release_archives_include_both_unmodified_readmes(self):
        readme_names = ("README.md", "README.zh-CN.md")
        expected = {name: (self.root / name).read_bytes() for name in readme_names}
        for target in package.TARGETS:
            with self.subTest(target=target):
                result = package.create_archive("0.1.0", target, self.binary, self.output, self.root)
                if result.suffix == ".zip":
                    with zipfile.ZipFile(result) as archive:
                        actual = {name: archive.read(name) for name in readme_names}
                else:
                    with tarfile.open(result, "r:gz") as archive:
                        actual = {name: archive.extractfile(name).read() for name in readme_names}
                self.assertEqual(actual, expected)

    def test_version_must_equal_cargo_manifest(self):
        manifest = self.root / "Cargo.toml"
        manifest.write_text('[package]\nname = "cntrace"\nversion = "0.1.0"\n', encoding="utf-8")
        package.check_version("0.1.0", manifest)
        for version in ("v0.1.0", "00.1.0", "0.2.0", "0.1.0-rc.1"):
            with self.subTest(version=version), self.assertRaises(ValueError):
                package.check_version(version, manifest)

    def test_nonrelease_target_is_rejected(self):
        with self.assertRaises(ValueError):
            package.archive_name("0.1.0", "wasm32-unknown-unknown")

    def test_missing_readme_fails_before_archive_is_written(self):
        for name in ("README.md", "README.zh-CN.md"):
            with self.subTest(name=name):
                path = self.root / name
                original = path.read_bytes()
                path.unlink()
                with self.assertRaises(FileNotFoundError) as error:
                    package.create_archive("0.1.0", "x86_64-apple-darwin", self.binary, self.output, self.root)
                path.write_bytes(original)
                self.assertEqual(error.exception.args, (path,))
                self.assertEqual(list(self.output.iterdir()), [])

    def test_formula_rejects_non_hex_hash(self):
        result = package.render_formula("0.1.0", "a" * 64)
        self.assertIn('/archive/refs/tags/0.1.0.tar.gz"', result)
        self.assertIn('sha256 "' + "a" * 64 + '"', result)
        self.assertNotIn("@VERSION@", result)
        self.assertIn('system "cargo", "install", *std_cargo_args', result)
        for checksum in ("a" * 63, "z" * 64, "0\"\n#"):
            with self.subTest(checksum=checksum), self.assertRaises(ValueError):
                package.render_formula("0.1.0", checksum)

    def test_formula_installs_the_exact_generated_completions(self):
        result = package.render_formula("0.1.0", "a" * 64, completion_root=self.root)
        for name, (directory, filename) in SHELL_FILES.items():
            marker = f"CNTRACE_{directory.split('_')[0].upper()}"
            start = f"""({directory}/"{filename}").write <<~'{marker}'\n"""
            self.assertIn(start, result)
            content = result.split(start, 1)[1].split(f"    {marker}\n", 1)[0]
            self.assertEqual(textwrap.dedent(content), (self.root / name).read_text(encoding="utf-8"))
        for name in SHELL_FILES:
            (self.root / name).write_text("    CNTRACE_BASH\n    CNTRACE_ZSH\n    CNTRACE_FISH\n")
            with self.assertRaises(ValueError):
                package.render_formula("0.1.0", "a" * 64, completion_root=self.root)
            (self.root / name).write_text("restored\n")

    def test_formula_installs_both_user_guides_when_present_in_source(self):
        result = package.render_formula("0.1.1", "a" * 64)
        self.assertIn('doc.install "README.md"', result)
        self.assertIn('doc.install "README.zh-CN.md" if File.exist?("README.zh-CN.md")', result)

    def test_intel_bottle_uses_installed_rust_without_changing_source_install_requirements(self):
        result = package.render_formula("0.1.0", "a" * 64)
        self.assertIn('depends_on "rust" => :build', result)
        self.assertIn('ENV.prepend_path "PATH", formula_opt_bin("rust") if OS.mac? && Hardware::CPU.intel?', result)
        self.assertLess(result.index('ENV.prepend_path'), result.index('system "cargo"'))


class ReleaseManifestTest(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.directory = Path(temporary.name)
        self.version = "0.1.0"
        self.revision = "a" * 40
        self.source_sha256 = "b" * 64
        for target in package.TARGETS:
            name = package.archive_name(self.version, target)
            (self.directory / name).write_bytes(name.encode())
        for platform in package.BOTTLE_TAGS:
            name = f"cntrace-{self.version}.{platform}.bottle.tar.gz"
            local_name = f"cntrace--{self.version}.{platform}.bottle.tar.gz"
            (self.directory / name).write_bytes(name.encode())
            raw_metadata = {
                "tenfyzhong/tap/cntrace": {
                    "formula": {
                        "name": "cntrace", "pkg_version": self.version, "path": package.TAP_FORMULA_PATH,
                    },
                    "bottle": {
                        "root_url": package.bottle_root(self.version),
                        "rebuild": 0,
                        "tags": {
                            platform: {
                                "filename": name,
                                "local_filename": local_name,
                                "cellar": ":any_skip_relocation",
                                "sha256": hashlib.sha256(name.encode()).hexdigest(),
                            }
                        },
                    },
                }
            }
            path = self.directory / f"cntrace--{self.version}.{platform}.bottle.json"
            path.write_text(json.dumps(raw_metadata), encoding="utf-8")

    def test_manifest_accepts_only_full_git_object_names(self):
        for length in range(70):
            revision = "c" * length
            with self.subTest(length=length):
                if length in (40, 64):
                    package.prepare_release(self.version, revision, self.source_sha256, self.directory)
                    package.read_published_bottles(self.version, revision, self.directory)
                else:
                    with self.assertRaises(ValueError):
                        package.prepare_release(self.version, revision, self.source_sha256, self.directory)
        for revision in ("z" * 40, "A" * 64, "c" * 63 + "\n"):
            with self.assertRaises(ValueError):
                package.prepare_release(self.version, revision, self.source_sha256, self.directory)

    def test_all_release_assets_have_digests(self):
        files = package.prepare_release(self.version, self.revision, self.source_sha256, self.directory)
        self.assertEqual(len(files), 15)
        sums = (self.directory / "SHA256SUMS").read_text(encoding="ascii").splitlines()
        self.assertEqual(len(sums), 14)
        for row in sums:
            digest, name = row.split("  ")
            self.assertEqual(digest, package.sha256(self.directory / name))
        result = package.read_published_bottles(self.version, self.revision, self.directory)
        self.assertEqual(result[0], self.source_sha256)
        self.assertEqual(list(result[1]), list(package.BOTTLE_TAGS))

    def test_wrong_bottle_metadata_is_rejected(self):
        path = self.directory / f"cntrace--{self.version}.arm64_golden_gate.bottle.json"
        original = path.read_text(encoding="utf-8")
        for before, after in (
            ('"pkg_version": "0.1.0"', '"pkg_version": "0.0.0"'),
            ('"rebuild": 0', '"rebuild": 1'),
            (package.TAP_FORMULA_PATH, "Library/Taps/other/homebrew-tap/Formula/cntrace.rb"),
            ('https://github.com', 'https://example.org'),
            ('"arm64_golden_gate":', '"arm64_tahoe":'),
            ('"filename": "cntrace-', '"filename": "../cntrace-'),
        ):
            with self.subTest(before=before), self.assertRaises(ValueError):
                path.write_text(original.replace(before, after), encoding="utf-8")
                package.prepare_release(self.version, self.revision, self.source_sha256, self.directory)

    def test_missing_and_altered_bottles_fail_publication(self):
        name = self.directory / f"cntrace-{self.version}.x86_64_linux.bottle.tar.gz"
        name.unlink()
        with self.assertRaises(FileNotFoundError):
            package.prepare_release(self.version, self.revision, self.source_sha256, self.directory)
        name.write_bytes(b"corrupt")
        with self.assertRaises(ValueError):
            package.prepare_release(self.version, self.revision, self.source_sha256, self.directory)

    def test_tap_update_rejects_altered_bottles_and_commit(self):
        package.prepare_release(self.version, self.revision, self.source_sha256, self.directory)
        with self.assertRaises(ValueError):
            package.read_published_bottles(self.version, "c" * 40, self.directory)
        name = self.directory / f"cntrace-{self.version}.x86_64_linux.bottle.tar.gz"
        name.write_bytes(b"tampered after publishing")
        with self.assertRaises(ValueError):
            package.read_published_bottles(self.version, self.revision, self.directory)

    def test_check_existing_release_allows_only_matching_assets(self):
        files = package.prepare_release(self.version, self.revision, self.source_sha256, self.directory)
        first = files[0]
        uploaded = [{"name": first.name, "digest": f"sha256:{package.sha256(first)}", "state": "uploaded"}]
        self.assertEqual(package.missing_release_assets(files, uploaded), files[1:])
        with self.assertRaises(ValueError):
            package.missing_release_assets(files, [{**uploaded[0], "digest": "sha256:" + "1" * 64}])
        with self.assertRaises(ValueError):
            package.missing_release_assets(files, [{**uploaded[0], "name": "extra.txt"}])


if __name__ == "__main__":
    unittest.main()
