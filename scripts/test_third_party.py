from pathlib import Path
import tempfile
import unittest

import third_party


class LicenseTests(unittest.TestCase):
    def test_shell_generator_is_in_the_published_notices(self):
        notice = third_party.NOTICE.read_text(encoding="utf-8")
        self.assertTrue(any(line.startswith("| [clap_complete ") for line in notice.splitlines()))

    def test_normalizes_indentation_before_markdown_rendering(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "LICENSE"
            path.write_text("License\n\tSource  \n", encoding="utf-8")
            self.assertEqual(third_party.license_text(path), "License\n    Source")

    def test_collects_license_notice_and_explicit_license_file(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "LICENSE-MIT").write_text("MIT text", encoding="utf-8")
            (root / "NOTICE").write_text("A copyright notice", encoding="utf-8")
            (root / "custom.txt").write_text("Extra terms", encoding="utf-8")
            (root / "README.md").write_text("README", encoding="utf-8")
            package = dict(
                name="test", version="1.0.0", manifest_path=str(root / "Cargo.toml"),
                license_file="custom.txt",
            )
            self.assertEqual(
                third_party.license_files(package),
                [root / "LICENSE-MIT", root / "NOTICE", root / "custom.txt"],
            )

    def test_missing_terms_are_reported(self):
        with tempfile.TemporaryDirectory() as directory:
            package = dict(
                name="missing", version="1.0.0", license_file=None,
                manifest_path=str(Path(directory) / "Cargo.toml"),
            )
            with self.assertRaisesRegex(ValueError, "missing 1.0.0"):
                third_party.license_files(package)

    def test_package_ids_ignore_duplicate_decorations(self):
        lines = ["cntrace v0.1.0 (source)", "serde_derive v1.2.3 (proc-macro) (*)"]
        self.assertEqual(
            third_party.package_keys("\n".join(lines)),
            {("cntrace", "0.1.0"), ("serde_derive", "1.2.3")},
        )


if __name__ == "__main__":
    unittest.main()
