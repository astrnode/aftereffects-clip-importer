# Clip Bridge

Clip Bridge opens Clip Studio Paint `.clip` files in a floating desktop window. Preview the timeline, inspect each drawing, then import the original cel exposures as editable After Effects layers. Rust handles the document, pixels, and export. The Tauri app and After Effects launcher run without Python, Clip Studio Paint, or a local web server.

## Import from After Effects

1. Open an After Effects project. In **Settings → Scripting & Expressions**, enable **Allow Scripts to Write Files and Access Network**. The launcher uses this setting for the local file handoff.
2. Run **File → Scripts → Run Script File…** and select [Clip Bridge.jsx](aftereffects/Clip%20Bridge.jsx). The launcher finds the installed app or a build from this repository. If prompted, select **Clip Bridge.app** on macOS or `clip-bridge.exe` on Windows.
3. Drop a `.clip` file into the pop-up. Review the preview with **Camera guide**, **Full canvas**, or the output crop. **Camera guide** is selected by default on timelines with a supported 2D camera. It dims the area outside the moving camera frame.
4. Click **Import as Comp** and choose where to keep the footage. After Effects creates the composition in the project that opened Clip Bridge. Keep the resulting footage folder with your project.

For standalone use, open the Tauri app directly and click **Export for After Effects**. In After Effects, run the generated `Import into After Effects.jsx` inside the saved package.

The cut composition takes its name from the `.clip` file. It contains a precomp for every animation book (for example, `A_comp`, `B_comp`, and `C_comp`) and the static artwork in its original stacking order. Open a book precomp to edit its cel exposures. The nested layer in the cut comp carries the book’s visibility, opacity, and blend mode. The Project panel groups precomps under **Books** and footage under **Drawings**, including any unassigned drawings. The importer reuses one PNG for every exposure of the same drawing.

For a timeline with one visible 2D camera, the cut uses the camera’s output dimensions and the top **2D Camera** null carries the camera transforms. Every artwork layer in the cut is parented to it. Layers outside the Clip Studio camera folder retain their fixed placement. Book comps and footage include the full canvas and any border the camera reveals. In the viewer, **Fixed crop preview** shows the static output bounds, and the camera controls the imported cut. Animated camera-folder opacity, other layer transform or opacity keyframes, and audio are outside the current import scope.

### Permission errors

- If Clip Bridge reports **Operation not permitted** while opening from After Effects on macOS, use the launcher from the current build. Replace any older copy in After Effects’ Scripts folder. The current launcher uses `~/Library/Application Support/Clip Bridge` for the handoff.
- If After Effects blocks the script, enable **Allow Scripts to Write Files and Access Network** under **Scripting & Expressions** and run it again.
- If Clip Bridge reports a permission error for the selected `.clip` or footage folder, select a location you can access. On macOS, you can also check **System Settings → Privacy & Security → Files & Folders → Clip Bridge** for access to the protected location.

## Build the desktop app

Install [Tauri’s platform build prerequisites](https://v2.tauri.app/start/prerequisites/) on the build machine. Clone the repository and build the app:

```sh
git clone https://github.com/astrnode/aftereffects-clip-importer.git
cd aftereffects-clip-importer
npm exec --yes --package @tauri-apps/cli@2.12.6 -- tauri build --bundles app
```

The macOS app is under `target/release/bundle/macos/`. On Windows, run the same command with `--bundles nsis` to build the installer under `target/release/bundle/nsis/`. The installer includes a WebView2 offline installer so WebView2 can be installed without network access where necessary. Both bundles contain the After Effects launcher as a resource in **After Effects/Clip Bridge.jsx**. The development binaries can also be built with `cargo build --locked -p clip-bridge`. [Tauri Windows packaging](https://v2.tauri.app/distribute/windows-installer/)

## Renderer verification

The Rust CLI builds independently of the desktop app. Use your own Clip Studio Paint file to run these commands.

```sh
cargo build --locked --release -p clip-core
target/release/clip-render inspect path/to/your-input.clip
target/release/clip-render export path/to/your-input.clip out/rust-assets
target/release/clip-render layers path/to/your-input.clip out/rust-source-layers
```

`export` produces the artwork, timing manifest, and portable After Effects import script. `layers` produces one transparent PNG per source drawing layer, including hidden layers. It uses the individual image’s opacity as Clip Studio’s native isolated PNG exporter does. Animation folder composites are verified with `export`. Both commands accept `--crop` and `--timeline ID`. With a 2D camera, `export` uses the camera output for the cut and includes the source region covered by its motion.

The fixture-based regression checks run only when the matching reference file is available locally at `clip_files/renderer-reference.clip`.

The development-only [reference preparation tool](tools/prepare_csp_references.py) writes independent copies of the source for Clip Studio Paint EX. In Clip Studio Paint, use **File → Export animation → Export animation cels** with PNG, **Cel name**, and **Entire canvas**. Disable PaintMan, drafts, frames, and overlays. The populated animation folders in the cel reference copy are visible. The individual-layer reference copy names each drawable layer with a number and writes a mapping to original layer IDs. The original file’s PSD independently checks the mapping and opacity. The special Story Information overlay has no drawable isolated PNG. [Clip Studio Paint’s native export options](https://help.clip-studio.com/en-us/manual_en/600_animation/Export_animation.htm)

Use the development-only [pixel comparator](tools/compare_layers.py) with Pillow and NumPy to compare the native PNGs and Rust PNGs. It checks every decoded RGBA byte, including RGB under zero alpha. Missing files, size differences, and any differing pixel are failures. Source color under nonzero alpha is preserved. Fully transparent pixels use Clip Studio’s exported white RGB.

## Rendering coverage

The reader follows the embedded SQLite layer tree and external tile references. It composites child artwork for folder cels and uses Clip Studio’s saved full-resolution raster data when present, including for vector layers. Uncached vector strokes use an approximate brush and produce an import note. Pixel parity depends on the features used in the source file. [Raster format measurements](https://github.com/wamsoft/clipparse/blob/master/docs/CLIP_FORMAT.md) · [Vector format measurements](https://github.com/Aodaruma/clipfile-rs/blob/main/docs/vector.md) · [Action mixer measurements](https://github.com/Aodaruma/clipfile-rs/blob/main/docs/format-analysis.md)

The Python viewer and reader remain available as development references. The desktop binaries embed the web UI, and their rendering and After Effects export path run entirely through Rust.

## License

Copyright © 2026 Mohammed Almeraikhi. Distributed under the [GNU General Public License, version 3](LICENSE).
