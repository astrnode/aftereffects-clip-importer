import contextlib
from http.client import HTTPConnection
import io
import json
from pathlib import Path
import runpy
import tempfile
from threading import Thread
import unittest
from unittest.mock import patch
import zipfile

from PIL import Image

from clipbridge.document import ClipDocument
from clipbridge.export import export_package, portable_name, unique_name
from clipbridge.format import ClipError
from clipbridge.render import Renderer
from clipbridge import viewer
from tools import prepare_csp_references
from tests.fixtures.generate_clip import make_clip


FIXTURE = Path(__file__).resolve().parents[1] / "fixtures" / "synthetic-timeline.clip"


class ClipIntegrationTests(unittest.TestCase):
    def setUp(self):
        workspace = tempfile.TemporaryDirectory()
        self.addCleanup(workspace.cleanup)
        self.root = Path(workspace.name)

    def test_reads_the_timeline_renders_and_exports_editable_cels(self):
        with ClipDocument(FIXTURE) as document:
            metadata = document.metadata()
            self.assertEqual(metadata["canvas"], [24, 20])
            self.assertEqual(metadata["crop"], (4, 4, 20, 16))
            self.assertEqual(metadata["tracks"][0]["exposures"], [
                {"cel": 3, "start": 0, "end": 2}, {"cel": 4, "start": 2, "end": 4},
            ])
            renderer = Renderer(document, crop=True)
            self.assertEqual(renderer.asset(3).getpixel((0, 0)), (30, 40, 70, 180))
            self.assertEqual(renderer.asset(4).getpixel((0, 0)), (200, 70, 40, 96))
            self.assertIs(renderer.asset(4), renderer.asset(4))
            self.assertEqual(renderer.frame(2).size, (16, 12))
            self.assertIsNone(renderer.frame(4, only=2).getbbox())
            with self.assertRaisesRegex(ClipError, "outside"):
                renderer.frame(6)
            self.assertTrue(renderer.asset(6).getbbox())
            self.assertTrue(any("approximate round brush" in warning for warning in document.warnings))

            package = self.root / "package"
            manifest = export_package(document, package, crop=True)
            self.assertTrue((package / "Import into After Effects.jsx").is_file())
            self.assertEqual(manifest["size"], [16, 12])
            with Image.open(package / manifest["tracks"][0]["cels"][1]["file"]) as image:
                self.assertEqual(image.getpixel((0, 0)), (200, 70, 40, 96))
            with self.assertRaisesRegex(ClipError, "already exists"):
                export_package(document, package)
            with self.assertRaisesRegex(ClipError, "parent does not exist"):
                export_package(document, self.root / "missing" / "package")

    def test_reference_preparation_narrows_the_tracks_and_preserves_the_original(self):
        before = FIXTURE.read_bytes()
        output = self.root / "references"
        argv = ["prepare_csp_references.py", str(FIXTURE), str(output)]
        with patch("sys.argv", argv), contextlib.redirect_stdout(io.StringIO()) as stdout:
            prepare_csp_references.main()
        self.assertIn("Copy", stdout.getvalue())
        self.assertEqual(FIXTURE.read_bytes(), before)
        mapping = json.loads((output / "layer-reference-source.layers-proposed.json").read_text())
        self.assertEqual(mapping["layers"][0]["hierarchy"], ["A", "01"])
        with ClipDocument(output / "cel-reference-source.clip") as view:
            self.assertEqual([track["name"] for track in view.entries], ["A"])
        with ClipDocument(output / "layer-reference-source.clip") as view:
            self.assertEqual([track["name"] for track in view.entries], ["LayerReferences"])
            self.assertEqual(len(view.entries[0]["cels"]), len(mapping["layers"]))
        with patch("sys.argv", argv), contextlib.redirect_stderr(io.StringIO()) as stderr:
            with self.assertRaises(SystemExit) as error:
                prepare_csp_references.main()
        self.assertEqual(error.exception.code, 1)
        self.assertIn("already exists", stderr.getvalue())

    def test_missing_timeline_crop_and_layer_tree_report_the_right_errors(self):
        with self.assertRaisesRegex(ClipError, "no timeline with ID 97"):
            ClipDocument(FIXTURE, timeline_id=97)
        cases = [
            ("DELETE FROM Canvas", "no canvas"),
            ("UPDATE Canvas SET CanvasWidth = 0", "canvas dimensions"),
            ("UPDATE Canvas SET CanvasRootFolder = 99", "root layer is missing"),
            ("DELETE FROM TimeLine", "no animation timeline"),
            ("UPDATE TimeLine SET FrameRate = 'bad'", "invalid timeline timing"),
            ("UPDATE TimeLine SET EndFrame = StartFrame", "duration or frame rate"),
            ("UPDATE Track SET TrackNextIndex = 1 WHERE MainId = 1", "track chain"),
            ("UPDATE Layer SET LayerNextIndex = 3 WHERE MainId = 4", "layer tree reference"),
            ("UPDATE Layer SET AnimationFolder = 0", "no animation folders"),
        ]
        for sql, message in cases:
            with self.subTest(sql=sql):
                path = self.root / "modified.clip"
                make_clip(path, lambda db: db.execute(sql))
                with self.assertRaisesRegex(ClipError, message):
                    ClipDocument(path)

        path = self.root / "no-crop.clip"
        make_clip(path, lambda db: db.execute("UPDATE Canvas SET CropFrameWidth = 0"))
        with ClipDocument(path) as document:
            with self.assertRaisesRegex(ClipError, "no animation output frame"):
                document.viewport(True)

    def test_cli_inspect_frame_export_and_cancelled_file_write(self):
        def run_cli(*arguments):
            with (
                patch("sys.argv", ["clipbridge", *arguments]),
                contextlib.redirect_stdout(io.StringIO()) as stdout,
                contextlib.redirect_stderr(io.StringIO()) as stderr,
                self.assertRaises(SystemExit) as result,
            ):
                runpy.run_module("clipbridge", run_name="__main__")
            return result.exception.code, stdout.getvalue(), stderr.getvalue()

        code, stdout, _ = run_cli("inspect", str(FIXTURE), "--timeline", "2")
        self.assertEqual(code, 0)
        self.assertEqual(json.loads(stdout)["timelineId"], 2)

        drawing = self.root / "frame.png"
        code, _, warnings = run_cli("frame", str(FIXTURE), str(drawing), "--frame", "0", "--crop")
        self.assertEqual(code, 0)
        self.assertIn("Audio tracks are omitted", warnings)
        with Image.open(drawing) as image:
            self.assertEqual(image.size, (16, 12))
        self.assertEqual(run_cli("export", str(FIXTURE), str(self.root / "export"))[0], 0)
        with patch.object(Image.Image, "save", side_effect=OSError("Disk full")):
            cancelled = self.root / "cancelled.png"
            code, _, stderr = run_cli("frame", str(FIXTURE), str(cancelled))
        self.assertEqual(code, 1)
        self.assertIn("Disk full", stderr)
        self.assertFalse(cancelled.exists())
        with patch.object(viewer, "serve") as serve:
            self.assertEqual(run_cli("view", "--port", "8123", "--no-browser")[0], 0)
        serve.assert_called_once_with(8123, True)

    def test_portable_names_and_case_insensitive_collisions(self):
        self.assertEqual(portable_name("CON.png"), "_CON.png")
        self.assertEqual(portable_name(" ... "), "Untitled")
        self.assertLessEqual(len(portable_name("絵" * 50).encode()), 100)
        names = {"cel", "cel-5"}
        self.assertEqual(unique_name("Cel", 5, names), "Cel-5-2")


class ViewerIntegrationTests(unittest.TestCase):
    def setUp(self):
        workspace = tempfile.TemporaryDirectory()
        self.addCleanup(workspace.cleanup)
        self.root = Path(workspace.name)
        self.server = viewer.ViewerServer(0, self.root)
        self.addCleanup(self.close_server)
        self.thread = Thread(target=self.server.serve_forever, daemon=True)
        self.thread.start()

    def close_server(self):
        self.server.shutdown()
        self.server.server_close()
        self.thread.join(2)
        if self.server.document:
            self.server.document.container.close()

    def request(self, method, path, body=None, **headers):
        request_headers = {"X-Aftereffects-Clip-Importer": self.server.token, **headers}
        with contextlib.closing(HTTPConnection("127.0.0.1", self.server.server_port, timeout=4)) as conn:
            conn.request(method, path, body, request_headers)
            response = conn.getresponse()
            return response.status, response.read()

    def test_serves_local_assets_and_the_open_preview_export_round_trip(self):
        self.assertIn(b"After Effects Clip Importer", self.request("GET", "/")[1])
        for asset in ("/viewer.js", "/index.css", "/icon.png", "/panel-right.svg", "/dropdown-chevron.svg",
                      "/image-sequence-tooltip.png", "/individual-images-tooltip.png"):
            with self.subTest(asset=asset):
                status, content = self.request("GET", asset)
                self.assertEqual(status, 200)
                self.assertTrue(content)
        self.assertEqual(self.request("GET", "/api/document"), (200, b"null"))
        self.assertEqual(self.request("GET", "/api/frame")[0], 404)
        source = FIXTURE.read_bytes()
        status, body = self.request("POST", "/api/open", source, **{"X-Clip-Name": "Example.clip"})
        self.assertEqual(status, 200)
        self.assertEqual(json.loads(body)["name"], "Example")
        first_upload = self.server.source.parent

        for path, size in [("/api/frame?frame=2&crop=1", (16, 12)), ("/api/cel?id=3", (24, 20))]:
            with self.subTest(path=path):
                status, content = self.request("GET", path)
                self.assertEqual(status, 200)
                with Image.open(io.BytesIO(content)) as image:
                    self.assertEqual(image.size, size)
        self.assertEqual(self.request("GET", "/api/cel?id=80")[0], 400)
        self.assertEqual(self.request("GET", "/api/unknown")[0], 404)

        status, content = self.request("POST", "/api/export?crop=1")
        self.assertEqual(status, 200)
        with zipfile.ZipFile(io.BytesIO(content)) as package:
            self.assertIn("Example/Import into After Effects.jsx", package.namelist())
            manifest = json.loads(package.read("Example/manifest.json"))
            self.assertEqual(manifest["size"], [16, 12])
            self.assertEqual(manifest["importFormat"], "individualImages")
            self.assertEqual([track["name"] for track in manifest["tracks"]], ["A", "Paper", "Ink"])
            self.assertNotIn("sequence", manifest["tracks"][0])
        status, content = self.request("POST", "/api/export?importFormat=imageSequence")
        self.assertEqual(status, 200)
        with zipfile.ZipFile(io.BytesIO(content)) as package:
            manifest = json.loads(package.read("Example/manifest.json"))
            self.assertEqual(manifest["importFormat"], "imageSequence")
            animation, *static = manifest["tracks"]
            self.assertEqual(animation["sequence"], {})
            self.assertEqual(
                [cel["file"] for cel in animation["cels"]],
                ["footage/A/frame-000000.png", "footage/A/frame-000001.png"],
            )
            for cel in animation["cels"]:
                self.assertIn("Example/" + cel["file"], package.namelist())
            self.assertTrue(all("sequence" not in track for track in static))
        self.assertEqual(self.request("POST", "/api/export?importFormat=unknown")[0], 400)
        status, content = self.request("POST", "/api/export?importScope=everything")
        self.assertEqual(status, 200)
        with zipfile.ZipFile(io.BytesIO(content)) as package:
            manifest = json.loads(package.read("Example/manifest.json"))
            hidden = manifest["tracks"][-1]
            self.assertEqual((hidden["name"], hidden["visible"]), ("Hidden", False))
            self.assertIn("Example/" + hidden["cels"][0]["file"], package.namelist())
        status, content = self.request("POST", "/api/timeline?id=2")
        self.assertEqual(status, 200)
        self.assertEqual(json.loads(content)["timelineId"], 2)
        self.assertEqual(self.request("POST", "/api/open", source)[0], 200)
        self.assertFalse(first_upload.exists())

    def test_invalid_requests_have_clear_errors_and_leave_no_partial_upload(self):
        self.assertEqual(self.request("GET", "/api/document", Host="example.invalid")[0], 403)
        self.assertEqual(self.request("GET", "/api/document", **{"X-Aftereffects-Clip-Importer": "unrelated"})[0], 403)
        self.assertEqual(self.request("POST", "/api/open", b"")[0], 400)
        self.assertEqual(self.request("POST", "/api/open", b"data", **{"X-Clip-Name": "wrong.png"})[0], 400)
        self.assertEqual(self.request("POST", "/api/open", b"not a CLIP document")[0], 400)
        self.assertEqual(list(self.root.iterdir()), [])

    def test_serve_opens_only_the_local_url_and_handles_interrupt(self):
        with patch.object(viewer.ViewerServer, "serve_forever", side_effect=KeyboardInterrupt), \
             patch.object(viewer.webbrowser, "open") as launch, contextlib.redirect_stdout(io.StringIO()) as log:
            viewer.serve()
        self.assertIn("http://127.0.0.1:", log.getvalue())
        self.assertTrue(launch.call_args.args[0].startswith("http://127.0.0.1:"))

    def test_serve_reports_missing_frontend_build(self):
        with patch.object(viewer, "ASSETS", self.root):
            with self.assertRaisesRegex(ValueError, "npm run build:web"):
                viewer.serve(no_browser=True)
