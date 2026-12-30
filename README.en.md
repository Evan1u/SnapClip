<div align="center">

<img src="docs/assets/readme/icon.png" width="112" alt="SnapClip icon">

# SnapClip

<a href="README.md"><img src="docs/assets/readme/lang-zh-off.png" height="32" alt="简体中文"></a>
<a href="README.en.md"><img src="docs/assets/readme/lang-en-on.png" height="32" alt="English"></a>

**Capture, annotate and copy without leaving the spot.**

A native screenshot tool for macOS and Windows that lives quietly in your menu bar or system tray.<br>
No account, no cloud. Your screenshots stay on your computer.

<a href="https://github.com/Evan1u/SnapClip/releases"><img alt="Release" src="https://img.shields.io/github/v/release/Evan1u/SnapClip?include_prereleases&style=flat-square&label=release&color=E96548"></a>
<img alt="macOS 14+" src="https://img.shields.io/badge/macOS-14%2B-363635?style=flat-square&logo=apple&logoColor=white">
<img alt="Windows 10+" src="https://img.shields.io/badge/Windows-10%2B-363635?style=flat-square">
<a href="LICENSE"><img alt="MIT License" src="https://img.shields.io/badge/license-MIT-C8C4BC?style=flat-square"></a>

[**Download**](#download) · [Features](#features) · [Shortcuts](#shortcuts) · [Privacy](#privacy-and-permissions) · [Build from source](#build-from-source)

<br>

<img src="docs/assets/readme/en/hero.webp" width="880" alt="The screen is frozen and dimmed while the selection stays bright, with a box, an arrow, text and a blackout on it, and the toolbar right below">

</div>

<br>

Press the shortcut and the screen freezes. Drag out a region, mark it up right where it is, click ✓, and the image is on your clipboard. No extra window pops up along the way.

## Features

<table>
<tr>
<td width="50%" valign="top">
<img src="docs/assets/readme/en/annotate.webp" alt="A screenshot with a box, an arrow, text and a blacked-out phone number">
<h3>Annotate in place</h3>
Rectangles, ellipses, lines, arrows, a brush and text, in the color and thickness you want. For step-by-step pictures, click to place 1, 2, 3; delete one and the rest renumber. Brush over sensitive details to black them out, or switch to pixelation.
</td>
<td width="50%" valign="top">
<img src="docs/assets/readme/en/highlight.webp" alt="Three cards, with only the middle one bright">
<h3>Spotlight</h3>
Keep one area bright and dim everything else, so the point is obvious. Choose a rectangle, rounded rectangle or ellipse, and set how dark the rest gets.
</td>
</tr>
<tr>
<td width="50%" valign="top">
<img src="docs/assets/readme/long.webp" alt="A scrolling selection on the left and the stitched long image on the right">
<h3>Long Screenshot</h3>
Scroll inside the selection and watch the long image come together beside it. Fixed headers and footers appear only once, and scrolling back adds no duplicates. Up to 30,000 pixels tall.
</td>
<td width="50%" valign="top">
<img src="docs/assets/readme/en/pin.webp" alt="A screenshot of an order pinned above a code window">
<h3>Pin</h3>
Keep a screenshot on top of every window while you work. Drag to move it, scroll to resize it, or make it see-through.
</td>
</tr>
<tr>
<td width="50%" valign="top">
<img src="docs/assets/readme/en/recognize.webp" alt="Text selected inside an image, and a QR code link recognized">
<h3>Text and QR codes</h3>
Select text right inside an image, or copy all of it at once. QR codes show their content first, and you decide whether to open the link. All of it runs on your device.
</td>
<td width="50%" valign="top">
<img src="docs/assets/readme/en/history.webp" alt="A menu listing the most recent screenshots">
<h3>Screenshot history</h3>
Copy, edit, save or pin an earlier screenshot again at any time, even after you quit and reopen the app. The menu lists the latest few, and the Screenshot Library shows the rest. It keeps 20 by default, or 50, 100, 200 or all of them, in a folder you can choose.
</td>
</tr>
<tr>
<td width="50%" valign="top">
<h3>Copy tables</h3>
When a picture shows a table, text recognition lists its rows and columns. Copy it for Excel or as Markdown with one click. Cells that are easily misread are marked orange so you can check them. All of it runs on your device.
</td>
<td width="50%" valign="top">
<h3>Screen Recording</h3>
Record any area as an MP4 or a GIF, with the computer's sound, your microphone and your camera if you like. Mouse clicks can be highlighted. Pause at any time; the finished file lands on your desktop, ready to paste.
</td>
</tr>
<tr>
<td width="50%" valign="top">
<h3>Translate (macOS only)</h3>
Click Translate in the toolbar to turn the text in a screenshot into Chinese or English. Wrapped lines are joined first, and the result is ready to copy. It uses the translation built into macOS, on your device, and needs macOS 15 or later. The system may download a language pack the first time.
</td>
<td width="50%" valign="top">
<h3>Only the features you use</h3>
Hide the ones you don't need in <b>Settings → Features</b>. The toolbar gets shorter, and the keys of hidden features stop working.
</td>
</tr>
</table>

<p align="center"><sub>These pictures are illustrations. The app may look slightly different.</sub></p>

## Download

<!-- downloads:start -->
| Platform | Download | Requirements |
|---|---|---|
| **macOS** | [**SnapClip-v2.6.0-arm64.dmg**](https://github.com/Evan1u/SnapClip/releases/download/v2.6.0/SnapClip-v2.6.0-arm64.dmg) · [zip](https://github.com/Evan1u/SnapClip/releases/download/v2.6.0/SnapClip-v2.6.0-arm64.zip) | Apple silicon, macOS 14 or later |
| **Windows** | [**SnapClip-v2.6.0-windows-x64.exe**](https://github.com/Evan1u/SnapClip/releases/download/v2.6.0/SnapClip-v2.6.0-windows-x64.exe) | x64, Windows 10 1809 or later |

<details>
<summary>SHA-256 checksums</summary>

```text
11b338a70b180e591098d66574c7118aae080dc03db7270d4826547b7fa849e0  SnapClip-v2.6.0-arm64.dmg
88f2778dcbff154d60bd45763f89656b2e096a9aa88bebe72b269c8f41ed9409  SnapClip-v2.6.0-arm64.zip
97f35307cbd2ec2cf4c7d5bbb4ea69caa464603243ba9eba69eb62584f730612  SnapClip-v2.6.0-windows-x64.exe
```

</details>
<!-- downloads:end -->

**macOS**: Open the DMG, drag SnapClip to Applications, then launch it and grant the permissions it asks for.

**Windows**: Put the exe in a folder you can write to and double-click it. There is nothing to install.

> [!NOTE]
> The macOS app is not notarized by Apple and the Windows app is not code-signed, so your system may block the first launch.
> - **macOS**: Go to **System Settings → Privacy & Security** and click **Open Anyway**.
> - **Windows**: In the SmartScreen prompt, click **More info → Run anyway**.

### Automatic updates

SnapClip checks for a new version at launch and every 6 hours after that, and verifies the checksum before installing. If you have pins or a capture in progress, it won't interrupt you; the menu offers to update and restart instead. You can turn this off in Settings.

Versions 1.5.1 and earlier have no automatic updates, so you need to install a newer version by hand once.

## Shortcuts

| Action | macOS | Windows |
|---|---|---|
| Capture a region | <kbd>⇧</kbd> <kbd>⌘</kbd> <kbd>4</kbd> | <kbd>Ctrl</kbd> <kbd>Shift</kbd> <kbd>A</kbd> |
| Capture the main display | <kbd>⇧</kbd> <kbd>⌘</kbd> <kbd>3</kbd> | <kbd>Alt</kbd> <kbd>Shift</kbd> <kbd>A</kbd> |
| Capture a window | Click the window | Click the window |
| Move the mouse pixel by pixel | Arrow keys, with <kbd>Shift</kbd> 10 pixels | Arrow keys, with <kbd>Shift</kbd> 10 pixels |
| Finish and copy | Double-click the image or click ✓ | Double-click the image, <kbd>Enter</kbd> or click ✓ |
| Numbered steps | <kbd>N</kbd> | <kbd>N</kbd> |
| Long Screenshot | <kbd>L</kbd> | <kbd>L</kbd> |
| Pin | <kbd>P</kbd> | <kbd>P</kbd> |
| Record the screen | Click Record at the top of the screen while capturing | Click Record at the top of the screen while capturing |
| Stop recording | Press the region shortcut again or click stop | Press the region shortcut again or click stop |
| Undo / redo | <kbd>⌘</kbd> <kbd>Z</kbd> / <kbd>⌘</kbd> <kbd>Y</kbd> | <kbd>Ctrl</kbd> <kbd>Z</kbd> / <kbd>Ctrl</kbd> <kbd>Y</kbd> |
| Cancel | <kbd>Esc</kbd> or right-click | <kbd>Esc</kbd> or right-click |

Both capture shortcuts can be changed in Settings.

The interface is available in English and Simplified Chinese. It follows your system language, and you can change it in **Settings → General → Language**.

<details>
<summary>Working with pinned screenshots</summary>

| Action | macOS | Windows |
|---|---|---|
| Move / resize | Drag / scroll | Drag / scroll |
| Change opacity | <kbd>⌘</kbd> + scroll | <kbd>Ctrl</kbd> + scroll |
| Copy / save to desktop | <kbd>⌘</kbd> <kbd>C</kbd> / <kbd>⌘</kbd> <kbd>S</kbd> | <kbd>Ctrl</kbd> <kbd>C</kbd> / <kbd>Ctrl</kbd> <kbd>S</kbd> |
| Close | × at the top left, double-click or <kbd>Esc</kbd> | × at the top left, double-click or <kbd>Esc</kbd> |

</details>

## Privacy and permissions

- **Screenshots and recordings are never uploaded.** Annotation, text recognition, translation, QR codes and long-image stitching all happen on your device.
- **History stays on your computer and is not encrypted.** By default, screenshots are kept as PNG files in your own user folder, also after you quit, and the oldest go first once the limit is reached. Any person or program that can open files in your account can see them. You can choose another location in **Settings → History**; in a synced or shared folder, the pictures are synced or shared too.
- **Clear the history at any time.** Click **Clear…** in the Screenshot Library or in **Settings → History**. This deletes all history files for good. Pictures you saved to the desktop are not affected.
- **No account, no analytics.** SnapClip itself connects only to GitHub, to check for and download updates, and you can turn that off.

Default history folder: `~/Library/Application Support/com.local.SnapClip/History` on macOS, `%LOCALAPPDATA%\SnapClip\History` on Windows.

The macOS app needs the first two system permissions. It asks for the others only if you turn them on for a recording:

| Permission | What it is for | What it never does |
|---|---|---|
| Screen Recording | Freezes the screen, and reads the selection continuously during a long screenshot or a recording, including the computer's sound in a recording | Keeps reading the screen or sound at any other time |
| Accessibility | Takes over <kbd>⇧</kbd> <kbd>⌘</kbd> <kbd>3</kbd> / <kbd>4</kbd> so the system doesn't capture twice | Logs other keys, or changes your system shortcut settings |
| Microphone (optional) | Records your voice in a recording | Is off by default and unused outside recordings |
| Camera (optional) | Shows you in a recording | Turns itself on, or takes photos |

<details>
<summary>Permission granted, but macOS still blocks captures?</summary>

<br>

Screen Recording permission is tied to the app's code signature. If you ran a build with a different signature before, reset the old record, then reopen SnapClip and grant permission again:

```sh
tccutil reset ScreenCapture com.local.SnapClip
```

</details>

## Build from source

Each version is written with its platform's own technology. There is no Electron and no WebView.

| | macOS | Windows |
|---|---|---|
| Language | Swift | Rust |
| Interface | AppKit, SwiftUI | Win32, Direct2D |
| Capture and recognition | ScreenCaptureKit, Vision, VisionKit | Win32, built-in Windows OCR |
| Translation | Apple Translation | Not available yet |
| Recording | ScreenCaptureKit, AVFoundation | Desktop Duplication, Media Foundation |
| Source | [`SnapClip/`](SnapClip) | [`windows/`](windows) |

**macOS**: You need a Mac with Apple silicon and the full version of Xcode.

```sh
git clone https://github.com/Evan1u/SnapClip.git
cd SnapClip
open SnapClip.xcodeproj
```

Under **Signing & Capabilities**, choose your own team, then run on **My Mac**. Avoid Sign to Run Locally, or macOS may ask for permission again after every rebuild.

To run the tests:

```sh
xcodebuild -project SnapClip.xcodeproj -scheme SnapClip \
  -destination 'platform=macOS,arch=arm64' -jobs 1 test
```

**Windows**: You need Rust and Visual Studio Build Tools with the C++ desktop workload.

```powershell
cd windows
cargo build --release   # creates target\release\SnapClip.exe
cargo test
```

<details>
<summary>Update the macOS app with a script</summary>

<br>

In-app updates use this same script. It verifies the SHA-256, bundle ID, version, architecture and signature, replaces the app only if everything matches, and restores the previous version if something fails.

```sh
./scripts/update-snapclip.sh --check     # check only
./scripts/update-snapclip.sh --dry-run   # show what would happen
./scripts/update-snapclip.sh             # download and install
```

If the app is not at `/Applications/SnapClip.app`, set `SNAPCLIP_APP_PATH`. If GitHub limits your requests, provide an access token in `GITHUB_TOKEN`. In-app updates write their log to `~/Library/Logs/SnapClip-Update.log`.

</details>

More documentation, in Chinese: [Product requirements](docs/PRD.md) · [Visual guidelines](docs/brand-spec.md) · [Windows version](windows/README.md)

## License

[MIT](LICENSE) © 2026 Evan Lu. Icons in the Windows version come from [Lucide](https://lucide.dev) ([license](windows/assets/lucide-license.txt)).
