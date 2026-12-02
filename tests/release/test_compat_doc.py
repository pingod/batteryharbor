"""The compatibility document is public data, so it is checked like data.

Two failure modes are silent under review: a record id typed by hand that points at nothing,
and a record that claims hardware verification while the document never lists it. The second
one actually shipped -- two devices were marked `model:` in data/devices/ and missing from the
README's test table.
"""

import pathlib
import shutil
import subprocess
import tempfile
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[2]
CHECKER = ROOT / "scripts" / "compat_doc.py"


class CompatibilityDocumentTests(unittest.TestCase):
    def setUp(self):
        self.tmp = pathlib.Path(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, self.tmp, ignore_errors=True)
        shutil.copytree(ROOT / "data" / "devices", self.tmp / "data" / "devices")
        (self.tmp / "docs").mkdir()
        shutil.copy(ROOT / "docs" / "COMPATIBILITY.md", self.tmp / "docs" / "COMPATIBILITY.md")
        # The headline numbers live with the macOS reference now; copy them where the checker
        # looks for them.
        (self.tmp / "macos").mkdir()
        shutil.copy(ROOT / "macos" / "README.md", self.tmp / "macos" / "README.md")
        shutil.copy(ROOT / "macos" / "README.en.md", self.tmp / "macos" / "README.en.md")
        (self.tmp / "scripts").mkdir()
        shutil.copy(CHECKER, self.tmp / "scripts" / "compat_doc.py")
        shutil.copy(ROOT / "scripts" / "device_registry.py", self.tmp / "scripts" / "device_registry.py")

    def check(self):
        return subprocess.run(["python3", str(self.tmp / "scripts" / "compat_doc.py"), "--check"],
                              capture_output=True, text=True)

    def rewrite(self, old, new):
        target = self.tmp / "docs" / "COMPATIBILITY.md"
        text = target.read_text(encoding="utf-8")
        self.assertIn(old, text, "the document does not contain the text this test rewrites")
        target.write_text(text.replace(old, new, 1), encoding="utf-8")

    def drop_row(self, needle):
        target = self.tmp / "docs" / "COMPATIBILITY.md"
        kept = [line for line in target.read_text(encoding="utf-8").splitlines()
                if needle not in line]
        target.write_text("\n".join(kept) + "\n", encoding="utf-8")

    def test_the_committed_document_is_consistent(self):
        result = subprocess.run(["python3", str(CHECKER), "--check"], capture_output=True, text=True)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("19 protocols", result.stdout)

    def test_a_model_verified_record_missing_from_the_tables_fails(self):
        self.drop_row("| PMO80 | `36b0:3002` |")
        result = self.check()
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("pmo.pmo80", result.stderr)
        self.assertIn("missing from", result.stderr)

    def test_an_unknown_record_id_fails(self):
        self.rewrite("`compx.atk-a9`", "`compx.atk-a8`")
        result = self.check()
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("compx.atk-a8", result.stderr)
        self.assertIn("not a record", result.stderr)

    def test_a_protocol_family_without_a_row_fails(self):
        self.drop_row("| Razer HyperSpeed |")
        result = self.check()
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("protocol `razer`", result.stderr)

    def test_a_wrong_record_count_for_a_family_fails(self):
        self.rewrite("| Razer HyperSpeed | `razer` | 18 |", "| Razer HyperSpeed | `razer` | 17 |")
        result = self.check()
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("says 17 records for razer", result.stderr)

    def test_a_stale_headline_number_fails(self):
        self.rewrite("**62** 条识别规则", "**61** 条识别规则")
        result = self.check()
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("the stats line says 61", result.stderr)

    def test_a_stale_english_readme_number_fails(self):
        target = self.tmp / "macos" / "README.en.md"
        text = target.read_text(encoding="utf-8")
        self.assertIn("**13** test reports", text, "the English README no longer repeats the count")
        target.write_text(text.replace("**13** test reports", "**12** test reports", 1), encoding="utf-8")
        result = self.check()
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("macos/README.en.md says 12", result.stderr)

    def test_a_stale_readme_number_fails(self):
        target = self.tmp / "macos" / "README.md"
        text = target.read_text(encoding="utf-8")
        self.assertIn("13 组实测", text, "README no longer repeats the report count")
        target.write_text(text.replace("13 组实测", "12 组实测", 1), encoding="utf-8")
        result = self.check()
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("macos/README.md says 12", result.stderr)


if __name__ == "__main__":
    unittest.main()
