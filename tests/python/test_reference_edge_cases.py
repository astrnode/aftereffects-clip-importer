import contextlib
import io
import json
from pathlib import Path
import runpy
import sqlite3
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

from PIL import Image

from clipbridge.document import ClipDocument
from tests.fixtures.generate_clip import make_clip
from tools import compare_layers, prepare_csp_references


class ReferenceEdgeCases(unittest.TestCase):
    def setUp(self):
        workspace = tempfile.TemporaryDirectory()
        self.addCleanup(workspace.cleanup)
        self.root = Path(workspace.name)

    def inventory(self, contents, *, tracks=()):
        path = self.root / "layers.json"
        path.write_text(json.dumps(contents), encoding="utf-8")
        return compare_layers.inventory(self.root, tracks)

    def test_manifest_requires_one_schema_and_unique_hierarchies(self):
        with self.assertRaisesRegex(ValueError, "Expected one"):
            compare_layers.inventory(self.root, [])
        with self.assertRaisesRegex(ValueError, "Missing tracks or layers"):
            self.inventory({})
        with self.assertRaisesRegex(ValueError, "Missing layer hierarchy"):
            self.inventory({"layers": [{"hierarchy": [], "file": "invalid.png"}]})
        layers = [
            {"hierarchy": ["A", "Folder", "Ink"], "file": "ink.png"},
            {"track": "B", "cel": "01", "file": "drawing.png"},
        ]
        self.assertEqual(self.inventory({"layers": layers}, tracks=["A"]),
                         {("A", "Folder", "Ink"): self.root / "ink.png"})
        with self.assertRaisesRegex(ValueError, "Ambiguous layer B / 01"):
            self.inventory({"layers": [*layers, layers[-1]]})
        with self.assertRaisesRegex(ValueError, "needs a layers.json manifest"):
            compare_layers.native_cels(self.root, {("A", "Folder", "Ink"): self.root / "ink.png"}, [])
        (self.root / "manifest.json").write_text("{}", encoding="utf-8")
        with self.assertRaisesRegex(ValueError, "Expected one"):
            compare_layers.inventory(self.root, [])

    def test_native_files_prefer_literal_names_and_reject_ambiguity(self):
        directory = self.root / "native"
        (directory / "A").mkdir(parents=True)
        (directory / "B").mkdir()
        literal, unmatched = [directory / "A" / name for name in ("01.png", "unmatched.png")]
        for path in (literal, unmatched, directory / "B" / "01.png"):
            path.touch()
        files = {("A", "01"): Path("candidate-one.png"), ("A", "1"): Path("candidate-two.png")}
        self.assertEqual(compare_layers.native_cels(directory, files, ["A"]),
                         ({("A", "01"): literal}, [str(unmatched)]))
        (directory / "A" / "001.png").touch()
        with self.assertRaisesRegex(ValueError, "Ambiguous Clip Studio PNG"):
            compare_layers.native_cels(directory, files, ["A"])

    def test_comparison_command_explains_different_missing_and_unreadable_images(self):
        candidate = self.root / "candidate"
        reference = self.root / "reference"
        (reference / "A").mkdir(parents=True)
        candidate.mkdir()
        cels = [{"name": name, "file": f"{name}.png"} for name in ("mix", "size", "bad", "missing")]
        manifest = {"tracks": [{"name": "A", "cels": cels}, {"name": "B", "cels": []}]}
        (candidate / "manifest.json").write_text(json.dumps(manifest), encoding="utf-8")
        for cel in cels:
            Image.new("RGBA", (2, 2), (100, 0, 0, 255)).save(reference / "A" / cel["file"])
        Image.new("RGBA", (2, 2), (0, 0, 0, 255)).save(candidate / "mix.png")
        Image.new("RGBA", (1, 2), (100, 0, 0, 255)).save(candidate / "size.png")
        (candidate / "bad.png").write_bytes(b"invalid PNG")
        (reference / "A" / "extra.png").touch()

        def command(*args):
            argv = [compare_layers.__file__, str(reference), str(candidate), *args]
            with patch("sys.argv", argv), contextlib.redirect_stdout(io.StringIO()) as stdout, \
                 contextlib.redirect_stderr(io.StringIO()) as stderr, self.assertRaises(SystemExit) as exit_code:
                runpy.run_path(compare_layers.__file__, run_name="__main__")
            return exit_code.exception.code, stdout.getvalue(), stderr.getvalue()

        code, report, _ = command("--track", "A")
        self.assertEqual(code, 1)
        for reason in ("4 differing pixels", "dimension mismatch", "Expected a PNG",
                       "missing_candidate", "Unmatched Clip Studio PNG"):
            self.assertIn(reason, report)
        code, _, error = command("--track", "unknown")
        self.assertEqual(code, 2)
        self.assertIn("No candidate layers match", error)
        (reference / "layers.json").write_text(json.dumps({"layers": []}), encoding="utf-8")
        self.assertIn("missing_reference", command()[1])

    def test_reference_preparation_calls_out_empty_sources_and_closes_failed_database(self):
        bad_db = Mock()
        bad_db.deserialize.side_effect = sqlite3.DatabaseError("invalid database")
        document = SimpleNamespace(container=SimpleNamespace(data=b"corrupt", database=(0, 7)))
        with patch.object(prepare_csp_references.sqlite3, "connect", return_value=bad_db):
            with self.assertRaisesRegex(sqlite3.DatabaseError, "invalid database"):
                prepare_csp_references.database_for(document)
        bad_db.close.assert_called_once_with()

        path = self.root / "empty.clip"
        make_clip(path, lambda db: db.execute("UPDATE Layer SET LayerFirstChildIndex=0 WHERE MainId=2"))
        output = self.root / "output"
        argv = [prepare_csp_references.__file__, str(path), str(output)]
        with patch("sys.argv", argv), contextlib.redirect_stderr(io.StringIO()) as stderr, \
             self.assertRaises(SystemExit) as exit_code:
            runpy.run_path(prepare_csp_references.__file__, run_name="__main__")
        self.assertEqual(exit_code.exception.code, 1)
        self.assertIn("no populated animation folders", stderr.getvalue())

        path = self.root / "no-leaves.clip"
        make_clip(path, lambda db: db.execute("UPDATE Layer SET AnimationFolder=1 WHERE LayerFirstChildIndex=0"))
        with ClipDocument(path) as document:
            with self.assertRaisesRegex(ValueError, "no leaf layers"):
                prepare_csp_references.expose_leaves(document, output / "leaves.clip", output / "layers.json")
