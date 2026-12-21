# After Effects Clip Importer

[![CI on develop](https://github.com/astrnode/aftereffects-clip-importer/actions/workflows/ci.yml/badge.svg?branch=develop)](https://github.com/astrnode/aftereffects-clip-importer/actions/workflows/ci.yml?query=branch%3Adevelop)
[![GPL-3.0-only license](https://img.shields.io/badge/license-GPL--3.0--only-blue.svg)](LICENSE)
[![Dependabot](https://img.shields.io/badge/Dependabot-enabled-025E8C?logo=dependabot&logoColor=white)](.github/dependabot.yml)
[![Rust coverage on develop](https://codecov.io/gh/astrnode/aftereffects-clip-importer/branch/develop/graph/badge.svg?flag=rust)](https://app.codecov.io/gh/astrnode/aftereffects-clip-importer)

After Effects Clip Importer opens Clip Studio Paint `.clip` files in a desktop window. Preview the timeline and import the original cel exposures as editable After Effects layers. The desktop app runs locally without Python, Clip Studio Paint, or a separate web server.

## Import into After Effects

1. Open an After Effects project. On macOS, go to **After Effects → Settings → Scripting & Expressions**. On Windows, use **Edit → Preferences → Scripting & Expressions**. Enable **Allow Scripts to Write Files and Access Network** so the launcher can exchange local files with the app. [Adobe scripting settings](https://helpx.adobe.com/after-effects/desktop/automate-in-after-effects/automate-animation/scripts.html)
2. Choose **File → Scripts → Run Script File…** and select the After Effects launcher. If prompted for the app, select `After Effects Clip Importer.app` on macOS or `aftereffects-clip-importer.exe` on Windows. [After Effects Clip Importer.jsx](aftereffects/After%20Effects%20Clip%20Importer.jsx)
3. Drop a `.clip` file into the app or click **Open .clip**. Use **Full canvas** or **Output crop** to preview the drawing area. When a timeline has a supported 2D camera, the app defaults to **Camera guide**, which dims the area outside the moving frame. **Fixed crop preview** shows the static output bounds when available.
4. Click **Import as Comp** and choose where to save the footage package. After Effects creates the composition in the project that launched the importer. Keep the footage package with your project.

For standalone use, open the Tauri app directly and click **Export for After Effects**. In After Effects, run the generated `Import into After Effects.jsx` inside the saved package.

The cut composition takes its name from the `.clip` file. It contains a precomp for every animation book (for example, `A_comp`, `B_comp`, and `C_comp`) and the static artwork in the source document’s stacking order. Open a book precomp to edit its cel exposures. The nested layer in the cut comp carries the book’s visibility, opacity, and blend mode. The Project panel groups precomps under **Books** and footage under **Drawings**, including any unassigned drawings. The importer reuses one PNG for every exposure of the same drawing.

For a timeline with one visible 2D camera, the cut uses the camera’s output dimensions and the top **2D Camera** null carries the camera transforms. Every artwork layer in the cut is parented to it. Layers outside the Clip Studio camera folder retain their fixed placement. Book comps and footage include the full canvas and any border the camera reveals. Animated camera-folder opacity, other layer transform or opacity keyframes, and audio are outside the current import scope.

### Permission errors

- If macOS reports **Operation not permitted** when launching from After Effects, use the launcher bundled with the app and replace any older copy in the After Effects Scripts folder. The launcher uses `~/Library/Application Support/After Effects Clip Importer` for the local handoff.
- If the app cannot open the `.clip` file or write the footage package, choose a location your account can access. On macOS, you can also check the app’s permissions under **System Settings → Privacy & Security → Files & Folders**. The current build appears there as **After Effects Clip Importer**.

## Build the desktop app

Installers for macOS, Windows, and Linux are published on [GitHub Releases](https://github.com/astrnode/aftereffects-clip-importer/releases).

Install Node.js 24.15 or newer in the 24.x series with npm and the platform dependencies for Tauri. [Tauri build prerequisites](https://v2.tauri.app/start/prerequisites/)

```sh
git clone https://github.com/astrnode/aftereffects-clip-importer.git
cd aftereffects-clip-importer
npm ci --ignore-scripts
```

Start the desktop app in development mode with:

```sh
npm run dev
```

Vite watches the web frontend and hot-reloads changes in the Tauri window. Press Ctrl+C in the terminal to stop the development session.

On macOS, the build writes the app bundle to `target/release/bundle/macos/`. [Tauri macOS app bundles](https://v2.tauri.app/distribute/macos-application-bundle/)

```sh
npm exec --yes --package @tauri-apps/cli@2.12.6 -- tauri build --bundles app
```

On Windows, the build writes the installer to `target/release/bundle/nsis/`. It bundles a WebView2 installer for offline installation. [Tauri Windows packaging](https://v2.tauri.app/distribute/windows-installer/)

```sh
npm exec --yes --package @tauri-apps/cli@2.12.6 -- tauri build --bundles nsis
```

On Linux, build Debian and AppImage packages with:

```sh
npm exec --yes --package @tauri-apps/cli@2.12.6 -- tauri build --bundles deb,appimage
```

The bundles include the launcher under `After Effects/After Effects Clip Importer.jsx` in the app resources. Tauri builds the frontend automatically. For a direct Cargo development build, run `npm run build:web` before `cargo build --locked -p aftereffects-clip-importer`.

The viewer uses the published AstrUI library. The importer-specific workspace components live in `clipbridge/web/workspace-components.jsx`.

For local testing on macOS, build an app bundle using `npm exec --yes --package @tauri-apps/cli@2.12.6 -- tauri build --debug --bundles app`, then run `aftereffects/After Effects Clip Importer.jsx` from the source checkout in After Effects. The launcher locates the local app bundle, including debug builds. You can also run the launcher bundled with the app to target that specific build.

## Renderer verification

The Rust CLI builds independently of the desktop app. Use your own Clip Studio Paint file to run these commands.

```sh
cargo build --locked --release -p clip-core
target/release/clip-render inspect path/to/your-input.clip
target/release/clip-render export path/to/your-input.clip out/rust-assets
target/release/clip-render layers path/to/your-input.clip out/rust-source-layers
```

`export` produces the artwork, timing manifest, and portable After Effects import script. `layers` produces one transparent PNG per source drawing layer, including hidden layers. It uses the individual image’s opacity as Clip Studio’s native isolated PNG exporter does. Animation folder composites are verified with `export`. Both commands accept `--crop` and `--timeline ID`. With a 2D camera, `export` uses the camera output for the cut and includes the source region covered by its motion.

Run the Rust core tests with `cargo test --locked -p clip-core`. Two regression checks require the matching local fixture at `clip_files/renderer-reference.clip` and return early when it is absent.

The development-only [reference preparation tool](tools/prepare_csp_references.py) writes independent copies of the source for Clip Studio Paint EX. In Clip Studio Paint, use **File → Export animation → Export animation cels** with PNG, **Cel name**, and **Entire canvas**. Disable PaintMan, drafts, frames, and overlays. The populated animation folders in the cel reference copy are visible. The individual-layer reference copy names each drawable layer with a number and writes a mapping to original layer IDs. You can cross-check the mapping and opacity against a PSD export of the original file. The special Story Information overlay has no drawable isolated PNG. [Clip Studio Paint’s native export options](https://help.clip-studio.com/en-us/manual_en/600_animation/Export_animation.htm)

Use the development-only [pixel comparator](tools/compare_layers.py) with Pillow and NumPy to compare the native PNGs and Rust PNGs. It checks every decoded RGBA byte, including RGB under zero alpha. Missing files, size differences, and any differing pixel are failures. Source color under nonzero alpha is preserved. Fully transparent pixels use Clip Studio’s exported white RGB.

## Rendering coverage

The reader follows the embedded SQLite layer tree and external tile references. It composites child artwork for folder cels and uses Clip Studio’s saved full-resolution raster data when present, including for vector layers. Uncached vector strokes use an approximate brush and produce an import note. Pixel parity depends on the features used in the source file. [Raster format measurements](https://github.com/wamsoft/clipparse/blob/master/docs/CLIP_FORMAT.md) · [Vector format measurements](https://github.com/Aodaruma/clipfile-rs/blob/main/docs/vector.md) · [Action mixer measurements](https://github.com/Aodaruma/clipfile-rs/blob/main/docs/format-analysis.md)

The Python viewer and reader remain available as development references. Build the viewer with `npm ci --ignore-scripts` and `npm run build:web` before starting the Python viewer. The desktop binaries embed the web UI, and their rendering and After Effects export path run entirely through Rust.

## Tests and coverage

CI uploads separate Codecov reports for the Rust workspace (`rust`), the browser viewer JavaScript (`web`), and the Python reader and reference tools (`python`). The percentages measure line coverage on the CI runner. Pull requests must reach at least 98% line coverage in each report, including pull requests from forks. The After Effects host checks run separately on macOS or Windows. [Codecov reports](https://app.codecov.io/gh/astrnode/aftereffects-clip-importer)

With `cargo-llvm-cov`, the Rust LLVM tools component, and the desktop build dependencies installed, run the Rust tests with coverage.

```sh
mkdir -p coverage
npm run build:web
cargo llvm-cov --locked --workspace --lcov --output-path coverage/rust.lcov
```

On Linux, CI also exercises the native open and export dialogs with `xvfb`, `xauth`, `xdotool`, and `dbus-daemon` installed. Prefix the Cargo command with `CLIP_IMPORTER_NATIVE_TESTS=1 GTK_USE_PORTAL=0 xvfb-run -a dbus-run-session --` to include those checks locally. The coverage workflow uses Rust 1.99.0.

Use Node.js 24.15 or newer in the 24.x series for the viewer tests.

```sh
npm ci --ignore-scripts
npm run coverage:web
```

With a Python virtual environment active, run the reader and reference tool tests.

```sh
python -m pip install -r requirements-test.txt
mkdir -p coverage
python -m coverage run --source=. -m unittest discover -s tests/python
python -m coverage xml --include='clipbridge/*,tools/*' -o coverage/python.xml
```

### After Effects smoke test

Generate the synthetic import package from the repository root. This uses the same import template as the exporter and needs no Clip Studio Paint file.

```sh
python tests/aftereffects/generate_fixture.py out/aftereffects-smoke
```

Open an empty After Effects project and run the smoke script using **File → Scripts → Run Script File…**. It imports the package and checks the cut dimensions, camera keys, timing, book opacity, and footage reuse. For the desktop handoff smoke test, follow the [import steps](#import-into-after-effects) with your own `.clip` file and verify that the cut opens in the project that launched the importer. [Smoke script](tests/aftereffects/Smoke%20Import.jsx)

## Contribution workflow

Dependabot checks Cargo, npm, pip, and GitHub Actions weekly. Minor and patch updates to `develop` merge automatically after required checks pass. Major updates require manual review.

Open feature and fix PRs against `develop`, the default branch. Both `develop` and `main` require pull requests and passing CI. Use a merge commit for releases to keep their history connected to `develop`.

1. Start a release branch from the latest `develop`. For a hotfix release, start from `main`.
2. Bump the workspace version in `src-tauri/Cargo.toml`, `rust/clip-core/Cargo.toml`, and `src-tauri/tauri.conf.json`, then refresh `Cargo.lock` with `cargo check --workspace`. The first tagged release is `0.0.1`; later stable releases must increase the version on `main`.
3. Open a PR from `release/<version>` in this repository to `main`. Merge it with a merge commit after `validate`, `release-source`, and the desktop package builds pass.
4. The [desktop release workflow](.github/workflows/desktop-release.yml) builds the installers from the merge commit and publishes a GitHub Release with the corresponding `v<version>` tag, a Windows installer, a universal macOS disk image, and Linux Debian and AppImage packages.
5. Open a PR from `main` back to `develop` and use a merge commit to bring back the release changes.

## License

Copyright © 2026 Mohammed Almeraikhi. Distributed under the [GNU General Public License, version 3](LICENSE).
