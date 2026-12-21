import json
import os
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

from scripts import check_release_source


class ReleaseSourceTests(unittest.TestCase):
    def check(self, version, base_version, base_tags):
        with tempfile.TemporaryDirectory() as directory:
            config = Path(directory) / "tauri.conf.json"
            manifest = Path(directory) / "Cargo.toml"
            config.write_text(json.dumps({"version": version}), encoding="utf-8")
            manifest.write_text(f'[package]\nversion = "{version}"\n', encoding="utf-8")
            with (
                patch.object(check_release_source, "APP_CONFIG", config),
                patch.object(check_release_source, "APP_MANIFEST", manifest),
                patch.dict(os.environ, {
                    "HEAD_REPOSITORY": "astrnode/aftereffects-clip-importer",
                    "GITHUB_REPOSITORY": "astrnode/aftereffects-clip-importer",
                    "HEAD_REF": f"release/{version}",
                    "BASE_SHA": "a" * 40,
                }),
                patch.object(check_release_source.subprocess, "check_output",
                             side_effect=[json.dumps({"version": base_version}), base_tags]),
            ):
                check_release_source.check_release()

    def test_first_release_uses_initial_version(self):
        self.check("0.0.1", "0.1.0", "")
        with self.assertRaisesRegex(ValueError, "first tagged release"):
            self.check("0.1.1", "0.1.0", "")

    def test_later_releases_increase_the_version(self):
        self.check("0.0.2", "0.0.1", "v0.0.1\n")
        with self.assertRaisesRegex(ValueError, "newer than the previous release"):
            self.check("0.0.1", "0.0.1", "v0.0.1\n")
        with self.assertRaisesRegex(ValueError, "newer than the previous release"):
            self.check("0.0.2", "0.0.1", "v0.0.3\n")
