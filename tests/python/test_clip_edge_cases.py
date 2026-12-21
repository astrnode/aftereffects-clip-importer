import contextlib
import io
from pathlib import Path
import tempfile
import unittest
from unittest.mock import Mock, patch

from clipbridge.document import ClipDocument
from clipbridge.export import export_package
from clipbridge.format import ClipError
from clipbridge.render import Renderer, merge
from clipbridge import viewer
from tests.fixtures.generate_clip import Node, make_clip, mixer, placement


FIXTURE = Path(__file__).resolve().parents[1] / "fixtures" / "synthetic-timeline.clip"


class DocumentAndRenderTests(unittest.TestCase):
    def setUp(self):
        workspace = tempfile.TemporaryDirectory()
        self.addCleanup(workspace.cleanup)
        self.root = Path(workspace.name)

    def test_parent_placement_constrains_exposures_and_warns_about_folder_effects(self):
        def wrap_animation(db):
            db.executescript("""
                UPDATE Layer SET LayerFirstChildIndex = 8 WHERE MainId = 1;
                UPDATE Layer SET LayerNextIndex = 0 WHERE MainId = 2;
                INSERT INTO Layer VALUES (8, 1, 'Parent', 0, 5, 2, 1, 256, 8, 1, 0, 0,
                                          'parent', 0, 0, 0, 0, 0, 0, 0, 0);
                UPDATE Track SET TrackNextIndex = 3 WHERE MainId = 2;
            """)
            action = mixer(Node("Root", children=(placement(start=5, end=10),)))
            db.execute("INSERT INTO Track VALUES (3, 0, 2000, 'parent', ?, ?)", (action, len(action)))

        path = self.root / "nested.clip"
        make_clip(path, wrap_animation)
        with ClipDocument(path) as document:
            animation = document.entries[0]
            self.assertEqual(animation["exposures"], [{"cel": 4, "start": 2, "end": 4}])
            self.assertIn("Parent: effects on a parent folder are omitted.", document.warnings)

    def test_rejects_too_many_nested_layers(self):
        def nest_layers(db):
            db.execute("UPDATE Layer SET LayerFirstChildIndex = 10 WHERE MainId = 1")
            db.executemany(
                "INSERT INTO Layer (MainId, CanvasId, LayerFirstChildIndex) VALUES (?, 1, ?)",
                [(layer, layer + 1) for layer in range(10, 76)],
            )

        path = self.root / "deep.clip"
        make_clip(path, nest_layers)
        with self.assertRaisesRegex(ClipError, "nesting is too deep"):
            ClipDocument(path)

    def test_cached_group_clipping_and_pass_through(self):
        with ClipDocument(FIXTURE) as document:
            renderer = Renderer(document)
            first, second, group = (document.layers[i] for i in (3, 4, 2))
            group.update(LayerRenderMipmap=1, LayerOpacity=256)
            second.update(LayerClip=1, LayerLayerMaskMipmap=1)
            first.update(LayerVisibility=0)
            self.assertEqual(renderer._layer(2).getpixel((0, 0)), (30, 40, 70, 180))

            first.update(LayerVisibility=1, LayerComposite=99)
            clipped = renderer._layer(2).getpixel((0, 0))
            self.assertTrue(180 < clipped[3] < 255)
            self.assertIn("01: blend mode 99 is rendered as Normal.", document.warnings)

            group.update(LayerComposite=30)
            result = renderer.blank()
            renderer._draw_children(result, [2])
            self.assertEqual(result.getpixel((0, 0)), clipped)
            before = result.copy()
            merge(result, renderer.blank(), 0)
            self.assertEqual(result.tobytes(), before.tobytes())

    def test_reports_missing_render_data_and_bounds_the_cel_cache(self):
        with ClipDocument(FIXTURE) as document:
            renderer = Renderer(document)
            with self.assertRaisesRegex(ClipError, "invalid render mipmap"):
                renderer._offscreen(dict(document.layers[3], LayerRenderMipmap=999))
            document.mip_info[1]["ThisScale"] = 50
            self.assertEqual(renderer._offscreen(document.layers[3]), (None, False))
            document.mip_info[1]["ThisScale"] = 100
            document.offscreens[1]["Attribute"] = None
            self.assertEqual(renderer._offscreen(document.layers[3]), (None, False))
            document.layers[3]["LayerType"] = 4096
            self.assertIsNone(renderer.asset(3).getbbox())
            self.assertIn("01: layer rendering data is unavailable.", document.warnings)
            for layer in range(10, 27):
                document.layers[layer] = dict(document.layers[3])
                document.children[layer] = []
                renderer.asset(layer)
            self.assertEqual(list(renderer.cache), list(range(11, 27)))

    def test_empty_tracks_and_export_rollback(self):
        path = self.root / "empty.clip"
        make_clip(path, lambda db: db.execute("UPDATE Layer SET LayerFirstChildIndex=0 WHERE MainId=2"))
        with ClipDocument(path) as document:
            manifest = export_package(document, self.root / "empty")
            self.assertFalse(manifest["tracks"][0]["cels"])
            destination = self.root / "interrupted"
            with patch.object(Path, "rename", side_effect=OSError("disk full")):
                with self.assertRaisesRegex(OSError, "disk full"):
                    export_package(document, destination)
            self.assertFalse(destination.exists())


class ViewerTransportTests(unittest.TestCase):
    def test_response_names_downloads_and_handles_disconnected_clients(self):
        request = viewer.ViewerRequest.__new__(viewer.ViewerRequest)
        request.wfile = io.BytesIO()
        request.send_response = Mock()
        request.send_header = Mock()
        request.end_headers = Mock()
        request._respond(b"example", "text/plain", filename="clip.txt")
        request.send_header.assert_any_call("Content-Disposition", 'attachment; filename="clip.txt"')
        self.assertEqual(request.wfile.getvalue(), b"example")

        with tempfile.TemporaryDirectory() as folder, viewer.ViewerServer(0, Path(folder)) as server:
            request.server = server
            request.path = "/api/document"
            request.headers = {"Host": f"127.0.0.1:{server.server_port}", "X-Aftereffects-Clip-Importer": server.token}
            with patch.object(request, "_api", side_effect=BrokenPipeError):
                request._handle("GET")
            with patch.object(request, "_api", side_effect=ClipError("bad request")), \
                 patch.object(request, "_json", side_effect=ConnectionResetError) as error:
                request._handle("GET")
            error.assert_called_once_with({"error": "bad request"}, 400)

            request.headers["Content-Length"] = "20"
            request.connection = Mock()
            request.rfile = io.BytesIO(b"incomplete")
            with self.assertRaisesRegex(ClipError, "upload ended early"):
                request._api("POST", "/api/open", {})
            self.assertEqual(list(Path(folder).iterdir()), [])

    def test_server_releases_an_open_document_on_shutdown(self):
        opened = []

        def stop_after_opening(server):
            server.open(FIXTURE)
            opened.append(server.document.container)
            raise KeyboardInterrupt

        with patch.object(viewer.ViewerServer, "serve_forever", stop_after_opening), \
             contextlib.redirect_stdout(io.StringIO()):
            viewer.serve(no_browser=True)
        self.assertTrue(opened[0].file.closed)
