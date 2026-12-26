<h1 align="center">EcoRust</h1>

<p align="center">
  <strong>A blazing-fast, tiny-footprint native Windows clipboard manager.</strong><br>
  Press <code>Alt+V</code> to summon it, search, preview and paste — in one Rust process, with zero WebView2.
</p>

<p align="center">
  <a href="LICENSE"><img src="https://img.shields.io/badge/License-Apache_2.0-22272e?style=flat-square" alt="License"></a>
  <a href="https://github.com/waw666waw666/EcoRust/releases/latest"><img src="https://img.shields.io/github/v/release/waw666waw666/EcoRust?style=flat-square&amp;color=4F6EF7" alt="Release"></a>
  <img src="https://img.shields.io/badge/Windows_10%2F11_x64-0078D4?style=flat-square&amp;logo=windows11&amp;logoColor=white" alt="Platform">
  <img src="https://img.shields.io/badge/Rust-2021-E43717?style=flat-square&amp;logo=rust&amp;logoColor=white" alt="Rust">
  <img src="https://img.shields.io/badge/Native_Rust_%2F_Direct2D-111827?style=flat-square" alt="Native Rust">
  <a href="https://github.com/waw666waw666/EcoRust/actions/workflows/build.yml"><img src="https://github.com/waw666waw666/EcoRust/actions/workflows/build.yml/badge.svg" alt="Build"></a>
</p>

<p align="center">
  <a href="README.md">简体中文</a> |
  <a href="README_EN.md">English</a>
</p>

<p align="center">
  <img src="assets/screenshots/ecorust-main-demo.png" alt="EcoRust main window" width="380">
</p>

<p align="center">
  <a href="#features">Features</a> ·
  <a href="#screenshots">Screenshots</a> ·
  <a href="#quick-start">Quick Start</a> ·
  <a href="#project-layout">Project layout</a> ·
  <a href="#license-and-third-party-notices">License</a>
</p>

---

## Origin and acknowledgements

EcoRust is an independently implemented native Windows clipboard manager. **All code is written from scratch in Rust**, calling Win32, Direct2D, DirectWrite, WIC and SQLite FTS5 directly — no WebView2, Electron or Tauri.

Its product shape and interaction habits are inspired by [ayangweb/EcoPaste](https://github.com/ayangweb/EcoPaste) `v0.5.0` (Apache-2.0), and it is compatible with the `EcoPaste.db` data format so existing history can be imported read-only. This project **contains no source code or visual assets from EcoPaste** and is **not affiliated with or endorsed by** the EcoPaste project; see [NOTICE](NOTICE) for the acknowledgement.

---

## Why EcoRust

- **Truly native**: one Rust process + Win32 + Direct2D; zero WebView2, zero Electron.
- **Truly light**: a single `ecorust.exe` of about 1.9 MB; resident private memory around 11 MB after the hidden-window reclaim.
- **Truly local**: history, images, thumbnails and config live under `data/` next to the binary; no network requests, no telemetry.
- **Drop-in history import**: 100% compatible with the EcoPaste 0.5.0 `EcoPaste.db` schema, imported read-only; the source database is never modified.
- **Chinese-first**: SQLite FTS5 `trigram` search, Microsoft YaHei UI and IME composition support.

---

## Data comparison

| Metric | EcoPaste 0.5.0 (original) | EcoRust 0.1.0 (this project) |
| --- | --- | --- |
| Architecture | Tauri + WebView2, multiple processes | **Single-process Rust + Win32 + Direct2D, zero WebView2** |
| Memory (snapshot) | 9 related processes (incl. `msedgewebview2.exe`): **991–1040 MB** private total | Hidden standby **11.04 MB** private (0.28 MB working set); open panel **30.19 MB** private / 32.21 MB working set |
| Memory (re-check, 2026-12-24) | — | Hidden **27.44 MB** private / 3.02 MB working set |
| Distribution size | Not measured | Single exe, about **1.9 MB** |
| Open 13,514-row history | Not measured | **53.4 ms** |
| Chinese search (3 / 4 chars) | Not measured | P50 **1.32 ms / 1.15 ms** |
| Pagination / group counts | Not measured | P50 **0.76–0.99 ms / 0.78 ms** |
| Long English token search | Not measured | P50 **21–97 ms** (see Limitations) |
| Data compatibility | Native `EcoPaste.db` | **100% compatible**; 13,514 rows + 3,142 images (766.3 MB) imported read-only in testing, source untouched |

> **Measurement notes**: EcoPaste figures are from a same-machine snapshot on 2026-12-19/20 (private memory of nine related processes). EcoRust figures come from a single-process measurement on the same machine (after the 3-second hidden-window reclaim / open panel / re-check on 2026-12-24) and a live query stress test against a 13,514-row history. These are **not controlled head-to-head benchmarks**; they only illustrate the order-of-magnitude difference and are not a performance guarantee.

---

## Features

| Area | Capability |
| --- | --- |
| Summon & stay | Global hotkey `Alt+V` to show/hide; tray resident; single-instance mutex; optional autostart |
| Search | SQLite FTS5 `trigram` full-text search with Chinese support; `Ctrl+F` focuses search; 5 tabs (All / Text / Image / Files / Favorites) |
| List | Virtual scrolling; multi-line ellipsis for text cards; WIC `Fant` high-quality proportional thumbnails (no cropping, no blur) |
| Preview | `Space` opens a high-resolution image / full-text preview for the selected item, with wheel zoom and drag pan; `Esc`/`Space` closes |
| Paste | Default: single click copies, double click pastes; switchable to single-click paste; `Enter` pastes the selection, `Shift+Enter` pastes plain text |
| OCR | Local Chinese/English OCR via `Windows.Media.Ocr`; toggleable |
| History | Keep forever by default; configurable count/day limits; auto-sort; favorites; notes; delete confirmation |
| Appearance | Light / Dark / System; EcoPaste and Fluent UI styles; font scale 85%–135%; window position and size remembered |
| Import | Compatible with EcoPaste 0.5.0 `EcoPaste.db`; `--import-ecopaste <data-dir>` read-only import with optional recency ratio; atomic image copy |
| Portable & private | Data under `<exe>\data\` by default, override with `--data-dir`; no networking code; error-only log |

---

## Screenshots

| Main panel (light) | Main panel (dark) |
| --- | --- |
| ![Main light](assets/screenshots/main-light.png) | ![Main dark](assets/screenshots/main-dark.png) |
| Image tab and thumbnails | Preferences · Clipboard |
| ![Image tab](assets/screenshots/image-tab.png) | ![Preferences · Clipboard](assets/screenshots/ecorust-settings-clipboard.png) |

> Screenshots show the interface and entries.

---

## Quick Start

### 1. Run

1. Download `EcoRust-<version>-win-x64.zip` from [Releases](https://github.com/waw666waw666/EcoRust/releases/latest) and extract it anywhere.
2. Launch `ecorust.exe`; it minimizes to the tray.
3. Press **`Alt+V`** to open the panel.

### 2. Import history from EcoPaste (read-only)

Quit any running EcoRust first, then run (point the path at the EcoPaste data directory that contains `EcoPaste.db` and `images\`):

```powershell
.\ecorust.exe --import-ecopaste "C:\Your EcoPaste data directory" --ratio 1.0
```

- `--ratio 1.0` imports everything; `--ratio 0.3` imports only the newest 30%.
- The source `EcoPaste.db` and images are opened read-only and never modified.
- To import while EcoRust is running, use an isolated data directory: `--data-dir "D:\EcoRustData"`.

### 3. Portable data directory

Default: `<folder of ecorust.exe>\data\`

```text
data/
├── EcoPaste.db     # history (EcoPaste schema + FTS5 index)
├── images/         # original images
├── thumbs/         # thumbnail cache
├── config.toml     # settings
└── ecorust.log     # errors only
```

---

## Shortcuts

| Shortcut | Action |
| --- | --- |
| `Alt+V` | Show / hide the panel (configurable in settings) |
| `Ctrl+F` | Focus search |
| `Tab` | Next category |
| `↑` / `↓` | Move selection |
| `Enter` | Paste selection (`Shift+Enter` pastes plain text) |
| `Space` | Open preview for the selection; press again to close |
| `Ctrl+D` | Toggle favorite |
| `Delete` | Delete selection (confirmation on by default) |
| `Esc` | Close preview / clear search / hide window |
| `Home` | Jump to top |
| `Enter` inside preview | Copy the previewed item |

---

## Build from source

Requirements: 64-bit Windows 10/11, Rust Stable (MSVC toolchain), Visual Studio Build Tools and Windows 10/11 SDK (`rc.exe`).

```powershell
# Type check
.\build.ps1 -Mode check

# Unit and regression tests
.\build.ps1 -Mode test

# Release build (target\release\ecorust.exe)
.\build.ps1 -Mode release

# Build and deploy (default: dist\EcoRust; override with -DeployDir)
.\build.ps1 -Mode deploy -DeployDir "D:\Tools\EcoRust"
```

Or with Cargo directly:

```powershell
cargo test --lib --bins --locked
cargo build --release --locked --bin ecorust
```

> Note: the `build.ps1` modes currently do not pass `--locked`; the direct Cargo commands above use `--locked`. With `--locked`, if `Cargo.lock` is missing or needs to be updated, Cargo errors instead of creating or updating the lockfile.

---

## Project layout

```text
EcoRust/
├── .github/workflows/build.yml
├── assets/
│   ├── ecorust.ico
│   ├── ecorust.manifest
│   ├── ecorust.rc
│   └── screenshots/
├── examples/
│   └── stress_probe.rs
├── src/
│   ├── ui/
│   │   ├── layout.rs
│   │   ├── lightbox.rs
│   │   ├── mod.rs
│   │   ├── renderer.rs
│   │   └── settings_ui.rs
│   ├── app.rs
│   ├── autostart.rs
│   ├── clipboard.rs
│   ├── config.rs
│   ├── db.rs
│   ├── image_cache.rs
│   ├── importer.rs
│   ├── lib.rs
│   ├── main.rs
│   ├── model.rs
│   ├── ocr.rs
│   └── theme.rs
├── .gitignore
├── build.ps1
├── build.rs
├── Cargo.toml
├── Cargo.lock
├── CHANGELOG.md
├── LICENSE
├── NOTICE
├── THIRD-PARTY-NOTICES.txt
├── README.md
└── README_EN.md
```

Core module responsibilities:

| Module | Responsibility |
| --- | --- |
| `src/main.rs` | CLI parsing, single instance, import mode, GUI start |
| `src/app.rs` | Win32 main window, global hotkey, tray, event loop, preference window lifecycle |
| `src/ui/` | Direct2D rendering, virtual list, state machine, preview, settings UI |
| `src/db.rs` | `history` schema compatibility, FTS5 `trigram` index, paging, favorites, dedup |
| `src/importer.rs` | Read-only `EcoPaste.db` import, atomic image copy |
| `src/clipboard.rs` | Clipboard listener with self-loop prevention, paste key injection |
| `src/image_cache.rs` | WIC thumbnails, disk cache, in-memory LRU |
| `src/ocr.rs` | Windows native OCR wrapper |
| `src/config.rs` | Portable path resolution and TOML config (atomic writes) |
| `src/autostart.rs` | Autostart and single-instance mutex |
| `src/theme.rs` | Light / dark color tokens |

---

## Data and privacy

- **No network**: no HTTP client dependency, no network requests, no telemetry.
- **Local first**: history, images, thumbnails and settings stay in the local `data/` directory.
- **Read-only import**: importing from EcoPaste never writes to the source database or image directory.
- **Local OCR**: uses the built-in Windows OCR engine; images are never uploaded.
- **Minimal logging**: `ecorust.log` records initialization/runtime errors only, never clipboard content.

---

## Limitations

- Windows 10/11 x64 only.
- Deliberately a "lite" edition: no floating ball, batch management, dual-pane grouping or cloud sync from EcoPaste.
- Long English token search is slower than short Chinese terms (P50 about 21–97 ms on a 13,514-row database); further optimization is welcome.
- Screenshots and test data do not cover every real-world corpus.

---

## License and third-party notices

Licensed under the **Apache License 2.0**; see [LICENSE](LICENSE).

- Interaction inspiration: [ayangweb/EcoPaste](https://github.com/ayangweb/EcoPaste) `v0.5.0` (Apache-2.0). No source code or visual assets are included; see [NOTICE](NOTICE).
- Third-party Rust dependencies and bundled SQLite licenses/notices are in [THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt); full dependency resolution is in [Cargo.lock](Cargo.lock).
- Not affiliated with the EcoPaste project.
