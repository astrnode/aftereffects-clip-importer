import argparse
import json
import sqlite3
import sys
from pathlib import Path

from .document import ClipDocument
from .export import export_package
from .render import Renderer


def main():
    parser = argparse.ArgumentParser(prog="clipbridge", description="View CLIP animation and export it to After Effects.")
    commands = parser.add_subparsers(dest="command", required=True)
    for command, description in (
        ("inspect", "Print the canvas, drawing folders and timeline as JSON."),
        ("frame", "Render a full-resolution transparent timeline frame."),
        ("export", "Export transparent cels and an After Effects import script."),
    ):
        action = commands.add_parser(command, help=description)
        action.add_argument("clip", type=Path)
        action.add_argument("--timeline", type=int)
        if command != "inspect":
            action.add_argument("output", type=Path)
            action.add_argument("--crop", action="store_true", help="Use the fixed animation output frame.")
        if command == "frame":
            action.add_argument("--frame", type=int, help="Source frame index. Defaults to the saved playhead.")
    viewer = commands.add_parser("view", help="Open the local drag-and-drop viewer.")
    viewer.add_argument("--port", type=int, default=0)
    viewer.add_argument("--no-browser", action="store_true")
    args = parser.parse_args()
    try:
        if args.command == "view":
            from .viewer import serve
            serve(args.port, args.no_browser)
            return 0
        with ClipDocument(args.clip, args.timeline) as document:
            if args.command == "inspect":
                print(json.dumps(document.metadata(), indent=2, ensure_ascii=False))
            elif args.command == "frame":
                renderer = Renderer(document, args.crop)
                frame = args.frame if args.frame is not None else document.current
                image = renderer.frame(frame)
                stream = args.output.open("xb")
                try:
                    with stream:
                        image.save(stream, format="PNG")
                except BaseException:
                    args.output.unlink(missing_ok=True)
                    raise
            else:
                result = export_package(document, args.output, args.crop)
                print(f"Exported {sum(len(track['cels']) for track in result['tracks'])} drawings to {args.output}")
            if args.command != "inspect":
                for warning in sorted(document.warnings):
                    print(f"Warning: {warning}", file=sys.stderr)
    except (ValueError, KeyError, sqlite3.Error, OSError) as exc:
        print(f"After Effects Clip Importer: {exc}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
