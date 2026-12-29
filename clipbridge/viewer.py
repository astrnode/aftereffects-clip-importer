import io
import json
import secrets
import shutil
import sqlite3
import tempfile
import webbrowser
import zipfile
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from threading import Lock
from urllib.parse import parse_qs, unquote, urlsplit

from .document import ClipDocument
from .export import export_package, portable_name
from .format import ClipError
from .render import Renderer


ASSETS = Path(__file__).with_name("web-dist")
MAX_UPLOAD = 2 * 1024**3


class ViewerServer(ThreadingHTTPServer):
    def __init__(self, port, directory):
        super().__init__(("127.0.0.1", port), ViewerRequest)
        self.directory = directory
        self.token = secrets.token_urlsafe(24)
        self.lock = Lock()
        self.source = None
        self.document = None
        self.renderers = {}

    def open(self, source, timeline=None):
        document = ClipDocument(source, timeline)
        if self.document:
            self.document.container.close()
        if self.source and self.source != source:
            shutil.rmtree(self.source.parent)
        self.source = source
        self.document = document
        self.renderers = {}
        return document.metadata()

    def renderer(self, crop):
        if crop not in self.renderers:
            self.renderers[crop] = Renderer(self.document, crop)
        return self.renderers[crop]


class ViewerRequest(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def _respond(self, content, kind, status=200, filename=None):
        self.send_response(status)
        self.send_header("Content-Type", kind)
        self.send_header("Content-Length", len(content))
        self.send_header("Cache-Control", "no-store")
        self.send_header("X-Content-Type-Options", "nosniff")
        self.send_header("Referrer-Policy", "no-referrer")
        self.send_header("Content-Security-Policy", "default-src 'self'; img-src 'self' blob:; style-src 'self' 'unsafe-inline'; object-src 'none'; base-uri 'none'; frame-ancestors 'none'")
        if filename:
            self.send_header("Content-Disposition", f'attachment; filename="{filename}"')
        self.end_headers()
        self.wfile.write(content)

    def _json(self, value, status=200):
        self._respond(json.dumps(value).encode(), "application/json; charset=utf-8", status)

    def do_GET(self):
        self._handle("GET")

    def do_POST(self):
        self._handle("POST")

    def _handle(self, method):
        target = urlsplit(self.path)
        if self.headers.get("Host") != f"127.0.0.1:{self.server.server_port}":
            self._json({"error": "Invalid local viewer address."}, 403)
            return
        static = {"/": ("index.html", "text/html"), "/index.css": ("index.css", "text/css"),
                  "/viewer.js": ("viewer.js", "text/javascript"), "/icon.png": ("icon.png", "image/png"),
                  "/panel-right.svg": ("panel-right.svg", "image/svg+xml"),
                  "/dropdown-chevron.svg": ("dropdown-chevron.svg", "image/svg+xml"),
                  "/image-sequence-tooltip.png": ("image-sequence-tooltip.png", "image/png"),
                  "/individual-images-tooltip.png": ("individual-images-tooltip.png", "image/png")}
        if method == "GET" and target.path in static:
            file, kind = static[target.path]
            self._respond((ASSETS / file).read_bytes(), kind)
            return
        if self.headers.get("X-Aftereffects-Clip-Importer") != self.server.token:
            self._json({"error": "Open the viewer using the URL printed by After Effects Clip Importer."}, 403)
            return
        try:
            with self.server.lock:
                self._api(method, target.path, parse_qs(target.query))
        except (BrokenPipeError, ConnectionResetError):
            pass
        except (ClipError, KeyError, sqlite3.Error, UnicodeError, OSError, ValueError) as exc:
            try:
                self._json({"error": str(exc)}, 400)
            except (BrokenPipeError, ConnectionResetError):
                pass

    def _api(self, method, path, query):
        server = self.server

        def param(name, default=None):
            return query.get(name, [default])[0]

        if method == "POST" and path == "/api/open":
            size = int(self.headers.get("Content-Length", "0"))
            if not 0 < size <= MAX_UPLOAD:
                raise ClipError("Choose a nonempty .clip file up to 2 GB.")
            name = Path(unquote(self.headers.get("X-Clip-Name", "drawing.clip"))).name
            if Path(name).suffix.lower() != ".clip":
                raise ClipError("Choose a .clip file.")
            folder = Path(tempfile.mkdtemp(prefix="input-", dir=server.directory))
            source = folder / (portable_name(Path(name).stem) + ".clip")
            try:
                self.connection.settimeout(60)
                with source.open("xb") as output:
                    remaining = size
                    while remaining:
                        chunk = self.rfile.read(min(remaining, 1024 * 1024))
                        if not chunk:
                            raise ClipError("The .clip file upload ended early.")
                        output.write(chunk)
                        remaining -= len(chunk)
                metadata = server.open(source)
            except BaseException:
                shutil.rmtree(folder)
                raise
            self._json(metadata)
        elif method == "GET" and path == "/api/document":
            self._json(server.document.metadata() if server.document else None)
        elif not server.document:
            self._json({"error": "Open a .clip file first."}, 404)
        elif method == "POST" and path == "/api/timeline":
            self._json(server.open(server.source, int(param("id"))))
        elif method == "GET" and path in ("/api/frame", "/api/cel"):
            renderer = server.renderer(param("crop") == "1")
            if path == "/api/frame":
                image = renderer.frame(int(param("frame")), int(param("only")) if param("only") else None)
            else:
                layer_id = int(param("id"))
                if not any(cel["id"] == layer_id for track in server.document.entries for cel in track["cels"]):
                    raise ClipError("Unknown drawing.")
                image = renderer.asset(layer_id)
            image = image.copy()
            image.thumbnail((1200, 1200), reducing_gap=2)
            with io.BytesIO() as stream:
                image.save(stream, format="PNG", compress_level=1)
                self._respond(stream.getvalue(), "image/png")
        elif method == "POST" and path == "/api/export":
            with tempfile.TemporaryDirectory(prefix="export-", dir=server.directory) as directory:
                package = Path(directory) / portable_name(server.document.path.stem)
                manifest = export_package(
                    server.document, package, param("crop") == "1",
                    import_scope=param("importScope", "visibleOnTimeline"),
                    import_format=param("importFormat", "individualImages"),
                )
                zip_path = Path(directory) / "package.zip"
                with zipfile.ZipFile(zip_path, "w", allowZip64=True) as archive:
                    for file in sorted(package.rglob("*")):
                        if file.is_file():
                            archive.write(file, file.relative_to(package.parent))
                self.send_response(200)
                self.send_header("Content-Type", "application/zip")
                self.send_header("Content-Disposition", 'attachment; filename="After Effects Clip Importer.zip"')
                self.send_header("Content-Length", zip_path.stat().st_size)
                self.send_header("X-Clip-Warning-Count", str(len(manifest["warnings"])))
                self.end_headers()
                with zip_path.open("rb") as stream:
                    shutil.copyfileobj(stream, self.wfile)
        else:
            self._json({"error": "Unknown viewer request."}, 404)


def serve(port=0, no_browser=False):
    if not (ASSETS / "index.html").is_file():
        raise ClipError("Build the viewer first with npm ci and npm run build:web.")
    with tempfile.TemporaryDirectory(prefix="clipbridge-view-") as directory:
        with ViewerServer(port, Path(directory)) as server:
            url = f"http://127.0.0.1:{server.server_port}/#{server.token}"
            print(f"After Effects Clip Importer viewer: {url}", flush=True)
            if not no_browser:
                webbrowser.open(url)
            try:
                server.serve_forever()
            except KeyboardInterrupt:
                pass
            finally:
                if server.document:
                    server.document.container.close()
