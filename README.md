# After Effects Clip Importer

<p align="center">
  <a href="https://github.com/astrnode/aftereffects-clip-importer/releases/latest"><img src="https://img.shields.io/github/v/release/astrnode/aftereffects-clip-importer?style=flat" alt="Latest release"></a>
  <a href="https://github.com/astrnode/aftereffects-clip-importer/releases"><img src="https://img.shields.io/github/downloads/astrnode/aftereffects-clip-importer/total?style=flat" alt="Total release downloads"></a>
  <a href="https://github.com/astrnode/aftereffects-clip-importer"><img src="https://img.shields.io/github/stars/astrnode/aftereffects-clip-importer?style=flat" alt="GitHub stars"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-GPL--3.0--only-blue.svg" alt="GPL-3.0-only license"></a>
  <br>
  <a href="#windows"><img src="https://img.shields.io/badge/Windows-0078D6?style=flat" alt="Windows"></a>
  <a href="#macos"><img src="https://img.shields.io/badge/macOS-000000?style=flat&amp;logo=apple&amp;logoColor=white" alt="macOS"></a>
  <a href="https://github.com/astrnode/aftereffects-clip-importer/releases/latest"><img src="https://img.shields.io/badge/Linux%20(Standalone)-FCC624?style=flat&amp;logo=linux&amp;logoColor=black" alt="Linux (Standalone)"></a>
  <br>
  <a href="https://github.com/astrnode/aftereffects-clip-importer/actions/workflows/ci.yml?query=branch%3Adevelop"><img src="https://github.com/astrnode/aftereffects-clip-importer/actions/workflows/ci.yml/badge.svg?branch=develop" alt="CI on develop"></a>
  <a href="https://app.codecov.io/gh/astrnode/aftereffects-clip-importer"><img src="https://codecov.io/gh/astrnode/aftereffects-clip-importer/branch/develop/graph/badge.svg?flag=rust" alt="Rust coverage on develop"></a>
  <a href=".github/dependabot.yml"><img src="https://img.shields.io/badge/Dependabot-enabled-025E8C?logo=dependabot&amp;logoColor=white" alt="Dependabot"></a>
</p>

After Effects Clip Importer opens Clip Studio Paint `.clip` files in a desktop window. Preview the timeline and import the original cel exposures as editable After Effects layers.

![Demonstration of After Effects Clip Importer](docs/demo.webp)

## Installation

Download the installer for your operating system from the [latest release](https://github.com/astrnode/aftereffects-clip-importer/releases/latest). The installers are listed under **Assets**. Linux packages are also available for standalone use.

### Windows

1. Download the Windows installer (the file ending in `.exe`).
2. Open your Downloads folder and double-click the installer.
3. Follow the installation wizard. You can keep the default installation location.
4. Once installation is complete, open the Start menu and search for **After Effects Clip Importer** to launch the app.

If WebView2 is missing, setup needs an internet connection to download it from Microsoft.

If Windows displays a security warning when opening the installer or the app, follow the [Windows security warning guide](#windows-security-warning).

### macOS

1. Download the macOS installer (the file ending in `.dmg`). It supports both Apple silicon and Intel Macs.
2. Open your Downloads folder and double-click the downloaded file.
3. Drag **After Effects Clip Importer** into the **Applications** folder.
4. Eject the disk image, open your Applications folder in Finder, and double-click **After Effects Clip Importer** to launch it.

If macOS blocks the app the first time you open it, follow the [macOS security warning guide](#macos-security-warning).

## Running in After Effects

After Effects Clip Importer comes with a script called `After Effects Clip Importer.jsx` that lets you launch the app directly from your After Effects project.

1. Open or create a project in After Effects.
2. Open the **Scripting & Expressions** settings. On Windows, go to **Edit → Preferences → Scripting & Expressions**. On macOS, go to **After Effects → Settings → Scripting & Expressions**. Enable **Allow Scripts to Write Files and Access Network** so the importer can exchange files with After Effects. [Adobe scripting settings](https://helpx.adobe.com/after-effects/desktop/automate-in-after-effects/automate-animation/scripts.html)
3. Go to **File → Scripts → Run Script File…**.
4. Locate the bundled `After Effects Clip Importer.jsx` script using the instructions for your operating system below.
5. Select the script and click **Open**. The importer window should appear. If asked to locate the app, select `aftereffects-clip-importer.exe` on Windows or `After Effects Clip Importer.app` on macOS.

### Finding the script on Windows

In the **Run Script File** dialog, paste the following path into the address bar and press Enter.

```text
%LOCALAPPDATA%\After Effects Clip Importer\After Effects
```

If you installed the app somewhere else, open its installation folder in File Explorer and look inside the **After Effects** subfolder. Select `After Effects Clip Importer.jsx` from that folder in After Effects.

### Finding the script on macOS

In Finder, go to **Applications**, right-click **After Effects Clip Importer**, and select **Show Package Contents**. You will find the script under **Contents → Resources → After Effects**.

To open this folder directly from the **Run Script File** dialog in After Effects, press **Command + Shift + G**, paste the following path, and press Return.

```text
/Applications/After Effects Clip Importer.app/Contents/Resources/After Effects
```

Select `After Effects Clip Importer.jsx`.

## Security warnings

The desktop app is still awaiting trusted code-signing certificates and Apple's notarization. For now, Windows and macOS may show security warnings and require you to approve the app manually. Only continue if you downloaded the app from our official GitHub release page and trust the file.

**Help us get the app signed by starring this repository on GitHub.** Every star helps us demonstrate community interest when we apply for code-signing certificates.

### Windows security warning

1. When the Microsoft Defender SmartScreen warning **Windows protected your PC** appears, click **More info**.
2. Click **Run anyway** if the option is available.
3. Continue with the installation or open the app as usual. [Microsoft SmartScreen guidance](https://learn.microsoft.com/en-us/windows/apps/package-and-deploy/publish-first-app#step-6-handle-smartscreen-for-new-apps)

### macOS security warning

1. Try opening **After Effects Clip Importer** from your Applications folder. If macOS says it cannot verify the developer, dismiss the warning with **Done** or **Cancel**.
2. Open **System Settings → Privacy & Security** and scroll down to the **Security** section.
3. Find the notice about After Effects Clip Importer being blocked and click **Open Anyway**. This option appears after you have tried to open the app.
4. Confirm that you want to open the app and authenticate if prompted. macOS remembers your approval for that app. [Apple's guide to opening unverified apps](https://support.apple.com/en-us/102445)

## How it works

After Effects Clip Importer is a desktop app that you can run on its own or launch directly from After Effects. It reads your saved `.clip` file and uses the cel arrangement in the Clip Studio Paint timeline to recreate your animation in After Effects.

Before exporting, prepare your animation in Clip Studio Paint the way you want it to appear in After Effects. Arrange your cels on the timeline, make sure all the animation folders and artwork you want to see are visible, and save the file.

Drop your `.clip` file into the app or click **Open .clip**. Use **Full Canvas** to preview the drawing area. With a supported 2D camera, **Camera Guide** shows the moving camera frame and dims the area outside it, and **Camera Crop** previews the camera output. Files with a fixed output crop can use **Output Crop**.

The importer exports each included cel (animation drawing) as an individual PNG image, organized into its respective animation folder or layer. Drawings held or repeated across multiple frames use the same PNG throughout their exposures, preserving the timing of your animation. The app also generates a custom `Import into After Effects.jsx` script that creates the composition and assembles the exported artwork into editable layers.

In the **Settings** drawer, **Visible on Timeline** is selected by default. It includes visible artwork across the selected timeline and exports the cels used there. Select **Everything** to include hidden artwork and unassigned cels. Imported hidden layers start switched off in After Effects.

- **Running from After Effects**. Click **Import as Comp** and choose where to save the exported images. The importer automatically runs the generated script and creates the composition in your open project.
- **Running standalone**. Click **Export to After Effects** in Settings to save the images and script. Once you are ready to import, open your After Effects project and run the generated `Import into After Effects.jsx` using **File → Scripts → Run Script File…**.

Keep the saved footage package with your After Effects project so it can access the exported images.

## Supported features and limitations

### Composition structure

The main composition takes its name from the `.clip` file. Each animation folder (book) becomes its own precomp (for example, `A_comp`, `B_comp`, and `C_comp`). Static artwork and animation precomps follow the layer order in Clip Studio Paint.

Open a book precomp to edit its cel exposures. Its layer in the main composition preserves the book’s visibility, opacity, and blend mode. In the Project panel, precomps are grouped under **Books** and exported images under **Drawings**.

### 2D cameras

For a timeline with one visible 2D camera, the main composition uses the camera’s output dimensions. The **2D Camera** null layer controls the camera motion, and artwork layers are parented to it. Artwork outside the Clip Studio camera folder retains its fixed placement. Book precomps and footage include the full canvas and any artwork beyond the canvas that the camera reveals.

### Rendering and animation limitations

The importer supports folder cels and uses Clip Studio Paint’s saved full-resolution raster data, including for vector layers. When that data is unavailable, some vector strokes may be approximated and the app will report an import note. Rendering accuracy depends on the features used in the source file.

Animated camera-folder opacity, transform or opacity keyframes on other layers, and audio are currently unsupported.

## Troubleshooting

- If macOS reports **Operation not permitted** when launching from After Effects, use the launcher bundled with the app and replace any older copy in the After Effects Scripts folder. The launcher uses `~/Library/Application Support/After Effects Clip Importer` for the local handoff.
- If the app cannot open the `.clip` file or write the footage package, choose a location your account can access. On macOS, you can also check the app’s permissions under **System Settings → Privacy & Security → Files & Folders**. The current build appears there as **After Effects Clip Importer**.

## Contributing

To build the app, run tests, or contribute changes, see the [contribution guide](CONTRIBUTING.md).

## Credits

After Effects Clip Importer was made possible by the work of the developers and contributors who have reverse-engineered Clip Studio Paint's `.clip` file format and shared their findings with the community. Special thanks to the following projects for their published research.

- [wamsoft/clipparse](https://github.com/wamsoft/clipparse) for documenting the file structure, raster image data, layers, and compositing behavior.
- [Aodaruma/clipfile-rs](https://github.com/Aodaruma/clipfile-rs) for documenting vector data, animation timelines, action mixer curves, and 2D camera data.

## License

Copyright © 2026 Mohammed Almeraikhi. Distributed under the [GNU General Public License, version 3](LICENSE).
