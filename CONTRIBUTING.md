# Contributing to After Effects Clip Importer

<p align="center">
  <a href="rust/clip-core"><img src="https://img.shields.io/badge/Rust-000000?style=flat&amp;logo=rust&amp;logoColor=white" alt="Rust"></a>
  <a href="src-tauri"><img src="https://img.shields.io/badge/Tauri-24C8DB?style=flat&amp;logo=tauri&amp;logoColor=black" alt="Tauri"></a>
  <a href="clipbridge/web"><img src="https://img.shields.io/badge/React-61DAFB?style=flat&amp;logo=react&amp;logoColor=black" alt="React"></a>
  <a href="rust/clip-core/Cargo.toml"><img src="https://img.shields.io/badge/SQLite-003B57?style=flat&amp;logo=sqlite&amp;logoColor=white" alt="SQLite"></a>
</p>

For installation and app usage, see the [README](README.md).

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

Build with the macOS 26 SDK or newer to see the system’s Liquid Glass window controls on supported versions of macOS. [Apple’s Liquid Glass build guidance](https://developer.apple.com/documentation/TechnologyOverviews/adopting-liquid-glass)

```sh
npm exec --yes --package @tauri-apps/cli@2.12.6 -- tauri build --bundles app
```

On Windows, the build writes the installer to `target/release/bundle/nsis/`. Setup reuses the installed WebView2 runtime or downloads it from Microsoft if it is missing. [Tauri Windows packaging](https://v2.tauri.app/distribute/windows-installer/)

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

Open an empty After Effects project and run the smoke script using **File → Scripts → Run Script File…**. It imports the package and checks the cut dimensions, camera keys, timing, book opacity, and footage reuse. For the desktop handoff smoke test, [launch the app from After Effects](README.md#running-in-after-effects) and follow the [export steps](README.md#how-it-works) with your own `.clip` file and verify that the cut opens in the project that launched the importer. [Smoke script](tests/aftereffects/Smoke%20Import.jsx)

## Contribution workflow

Dependabot checks Cargo, npm, pip, and GitHub Actions weekly. Minor and patch updates to `develop` merge automatically after required checks pass. Major updates require manual review.

Open feature and fix PRs against `develop`, the default branch. Both `develop` and `main` require pull requests and passing CI. Use a merge commit for releases to keep their history connected to `develop`.

1. Start a release branch from the latest `develop`. For a hotfix release, start from `main`.
2. Bump the workspace version in `src-tauri/Cargo.toml`, `rust/clip-core/Cargo.toml`, and `src-tauri/tauri.conf.json`, then refresh `Cargo.lock` with `cargo check --workspace`. The first tagged release is `0.0.1`; later stable releases must increase the version on `main`.
3. Open a PR from `release/<version>` in this repository to `main`. Merge it with a merge commit after `validate`, `release-source`, and the desktop package builds pass.
4. The [desktop release workflow](.github/workflows/desktop-release.yml) builds the installers from the merge commit and publishes a GitHub Release with the corresponding `v<version>` tag, a Windows installer, a universal macOS disk image, and Linux Debian and AppImage packages.
5. Open a PR from `main` back to `develop` and use a merge commit to bring back the release changes.
