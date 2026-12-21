"""Check that a PR into main comes from a versioned release branch."""

import json
import os
from pathlib import Path
import re
import subprocess
import tomllib


APP_CONFIG = Path("src-tauri/tauri.conf.json")
APP_MANIFEST = Path("src-tauri/Cargo.toml")


def version_parts(version):
    if not isinstance(version, str) or not re.fullmatch(r"(0|[1-9][0-9]*)(\.(0|[1-9][0-9]*)){2}", version):
        raise ValueError("Expected a stable release version in major.minor.patch format.")
    return tuple(map(int, version.split(".")))


def check_release():
    if os.environ["HEAD_REPOSITORY"] != os.environ["GITHUB_REPOSITORY"]:
        raise ValueError("Release branches must belong to this repository.")

    version = json.loads(APP_CONFIG.read_text(encoding="utf-8"))["version"]
    parts = version_parts(version)
    with APP_MANIFEST.open("rb") as manifest:
        cargo_version = tomllib.load(manifest)["package"]["version"]
    if version != cargo_version:
        raise ValueError("Match the desktop app version in the Tauri config and Cargo manifest.")
    if os.environ["HEAD_REF"] != f"release/{version}":
        raise ValueError(f"Open the PR from release/{version}.")

    base_sha = os.environ["BASE_SHA"]
    if not re.fullmatch(r"[a-f0-9]{40}", base_sha):
        raise ValueError("Expected the full base commit SHA.")
    base_config = subprocess.check_output(
        ["git", "show", f"{base_sha}:{APP_CONFIG.as_posix()}"], encoding="utf-8"
    )
    base_version = json.loads(base_config)["version"]
    tags = subprocess.check_output(
        ["git", "tag", "--merged", base_sha, "--list", "v*"], encoding="utf-8"
    ).splitlines()
    released_versions = [
        version_parts(tag[1:]) for tag in tags
        if re.fullmatch(r"v(0|[1-9][0-9]*)(\.(0|[1-9][0-9]*)){2}", tag)
    ]
    if not released_versions:
        if version != "0.0.1":
            raise ValueError("The first tagged release must be 0.0.1.")
        print("Verified first tagged release 0.0.1.")
    else:
        if parts <= max(version_parts(base_version), *released_versions):
            raise ValueError(f"Release {version} must be newer than the previous release on main.")
        print(f"Verified release {version} is newer than the previous release on main.")


if __name__ == "__main__":
    try:
        check_release()
    except (KeyError, OSError, ValueError, subprocess.CalledProcessError) as error:
        raise SystemExit(f"Release source check failed. {error}") from None
