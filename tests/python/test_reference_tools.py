import contextlib
import io
import json
from pathlib import Path
import sqlite3
import struct
import tempfile
import unittest
from types import SimpleNamespace
from unittest.mock import patch

from PIL import Image

from clipbridge.format import Container
from tools import compare_layers, prepare_csp_references


class PixelComparisonTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)

    def png(self, path, pixels):
        path.parent.mkdir(parents=True, exist_ok=True)
        image = Image.new("RGBA", (len(pixels), 1))
        image.putdata(pixels)
        image.save(path)

    def test_cli_matches_native_cel_names_and_writes_the_json_report(self):
        candidate = self.root / "candidate"
        reference = self.root / "reference"
        pixels = [(70, 80, 90, 255), (255, 255, 255, 0)]
        self.png(candidate / "footage/A-01.png", pixels)
        self.png(reference / "A/A_001.png", pixels)
        (candidate / "manifest.json").write_text(json.dumps({"tracks": [{
            "name": "A", "cels": [{"name": "1", "file": "footage/A-01.png"}],
        }]}), encoding="utf-8")
        report_path = self.root / "report.json"

        argv = ["compare_layers.py", str(reference), str(candidate), "--json", str(report_path)]
        with patch("sys.argv", argv), contextlib.redirect_stdout(io.StringIO()) as stdout:
            self.assertEqual(compare_layers.main(), 0)

        report = json.loads(report_path.read_text(encoding="utf-8"))
        self.assertIn("1/1 exact RGBA layers", stdout.getvalue())
        self.assertEqual(report["layers"][0]["identity"], ["A", "1"])
        self.assertEqual(report["summary"]["unmatched_reference_files"], 0)

    def test_reports_rgb_changes_under_transparency_and_missing_references(self):
        ref, actual = self.root / "ref.png", self.root / "actual.png"
        self.png(ref, [(10, 20, 30, 255), (255, 255, 255, 0)])
        self.png(actual, [(10, 20, 30, 255), (0, 0, 0, 0)])
        report = compare_layers.compare(
            {("A", "1"): ref},
            {("A", "1"): actual, ("A", "2"): self.root / "missing.png"},
            [],
        )
        self.assertEqual(report["summary"]["status_counts"], {"different": 1, "missing_reference": 1})
        self.assertEqual(report["summary"]["different_fully_transparent_rgb_pixels"], 1)
        self.assertEqual(report["summary"]["different_visible_rgba_pixels"], 0)


class ReferenceCopyTests(unittest.TestCase):
    def test_reference_copy_replaces_sqlite_content_and_preserves_the_source(self):
        with tempfile.TemporaryDirectory() as temporary, contextlib.closing(sqlite3.connect(":memory:")) as database:
            root = Path(temporary)
            source = root / "original.clip"
            output = root / "reference.clip"
            database.execute("CREATE TABLE Drawing (name TEXT)")
            database.execute("INSERT INTO Drawing VALUES ('original')")
            database.commit()
            payload = database.serialize()
            header = b"CSFCHUNK" + struct.pack(">QQ", 24 + 16 + len(payload) + 16, 24)
            chunks = b"CHNKSQLi" + struct.pack(">Q", len(payload)) + payload + b"CHNKFoot" + struct.pack(">Q", 0)
            source.write_bytes(header + chunks)

            with contextlib.closing(Container(source)) as container:
                document = SimpleNamespace(container=container)
                with contextlib.closing(prepare_csp_references.database_for(document)) as copy:
                    copy.execute("UPDATE Drawing SET name = 'reference'")
                    prepare_csp_references.write_copy(document, copy, output)

            self.assertEqual(source.read_bytes(), header + chunks)
            with contextlib.closing(Container(output)) as container:
                with contextlib.closing(container.open_database()) as copy:
                    self.assertEqual(copy.execute("SELECT name FROM Drawing").fetchone()["name"], "reference")
