import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

from PIL import Image


class AfterEffectsFixtureTests(unittest.TestCase):
    def test_generator_writes_valid_artwork_and_embeds_the_smoke_manifest(self):
        with tempfile.TemporaryDirectory() as temporary:
            output = Path(temporary) / "package"
            generator = Path(__file__).resolve().parents[1] / "aftereffects" / "generate_fixture.py"
            subprocess.run([sys.executable, str(generator), str(output)], check=True)
            script = (output / "Import into After Effects.jsx").read_text(encoding="utf-8")
            self.assertNotIn("/*__CLIP_BRIDGE_DATA__*/ null", script)
            declaration = script.split("var manifest = ", 1)[1].split(";\n", 1)[0]
            manifest = json.loads(declaration)
            self.assertEqual(manifest["camera"]["size"], [12, 12])
            track = manifest["tracks"][0]
            self.assertEqual([span["cel"] for span in track["exposures"]], [1, 1])
            with Image.open(output / track["cels"][0]["file"]) as image:
                self.assertEqual((image.mode, image.size), ("RGBA", (16, 16)))
                self.assertEqual(image.getpixel((15, 0)), (255, 255, 255, 0))
