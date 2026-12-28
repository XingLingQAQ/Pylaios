<div align="center">

**English** | [简体中文](README.zh-CN.md)

<br>

<img src="assets/pylaios-icon.svg" alt="Pylaios icon" width="76" height="76">

# Pylaios

**A fast, native Windows 11 app picker and local intent router built with Rust and GPUI — zero UAC, pure HKCU integration, and instant pre-warmed popup launching.**

[![Release](https://img.shields.io/github/v/release/XingLingQAQ/Pylaios?style=flat-square&color=111827)](https://github.com/XingLingQAQ/Pylaios/releases/latest)
[![Platform](https://img.shields.io/badge/Windows-10%20%2F%2011%20(x64%20%26%20ARM64)-0078D4?style=flat-square)](https://github.com/XingLingQAQ/Pylaios/releases/latest)
[![Rust](https://img.shields.io/badge/Rust-2024%20%2B%20GPUI-DEA584?style=flat-square)](https://www.rust-lang.org/)
[![License](https://img.shields.io/badge/License-MIT-16A34A?style=flat-square)](LICENSE)

[Download Latest](https://github.com/XingLingQAQ/Pylaios/releases/latest) · [Key Features](#key-features) · [Screenshots](#screenshots) · [Download & Install](#download--install) · [CLI Reference](#command-line-reference) · [Architecture](#architecture) · [Build from Source](#build-from-source)

</div>

## Overview

Pylaios replaces Windows' fragmented "Open with" flow with a single, GPU-accelerated native overlay and a declarative local routing engine. Written in pure Rust (Edition 2024) with **GPUI** and **gpui-kit**, a single `pylaios.exe` bundles the background daemon, pre-warmed popup picker, management console, native installer/uninstaller, and full CLI. Every system integration is scoped strictly to `HKCU` (current user) — no Administrator elevation required, and every change is cleanly reversible.

## Key Features

- **Instant Pre-Warmed Picker**: Resident hidden `picker-host` window wakes up over Named Pipe IPC in milliseconds with native Windows 11 rounded corners (`DWMWCP_ROUND`), `WS_EX_TOOLWINDOW` (no taskbar clutter), click-outside auto-dismiss, and three layouts (**List**, **Grid**, and **8-Sector Radial Wheel**).
- **Whole-Machine App Discovery**: Indexes Start Menu shortcuts, Registry `App Paths`, Scoop shims, `PATH`, and custom portable folders with Pinyin full/initials fuzzy search, SQLite icon caching, and live filesystem watching.
- **Declarative File & URL Intent Routing**: Route files by extension, directory prefix, ancestor project marker, file count, size threshold, MIME prefix, NTFS Mark-of-the-Web zone, running process, or active profile. Supports **Silent Open**, **Filter Picker**, **Pin Picker**, and **Safety Guard** actions, plus wildcard URL routing with tracking-parameter stripping.
- **Project-Level `.openwith.toml`**: Override global rules inside any repository or workspace. Enforces explicit SHA-256 trust binding and rejects symlink / junction traversal.
- **Zero-UAC Windows Integration**:
  - Pure `HKCU` COM takeover (`{e44e9428-bdbc-4987-a099-40dc8fd255e7}`) for system "Open with" and unknown extensions, with one-click fallback to native `OpenWith.exe`;
  - Classic Explorer context menu (files, folders, directory background) and optional Windows 11 top-level modern context menu (`IExplorerCommand` + Sparse MSIX);
  - Automatic `HKCU` extension association for unconditional file rules while preserving original file-type icons and restoring prior defaults/MRU on rule removal;
  - Global hotkey (default `Alt+O`), system tray daemon, and login autostart.
- **Native GPUI Installer, Verified Auto-Update & Portable Mode**: Single-binary self-contained setup wizard (`pylaios-vX.Y.Z-<arch>-setup.exe`) with install, in-place upgrade, silent `/S` deployment, Start Menu shortcut, and clean uninstallation; built-in Update Center checks GitHub Releases and verifies `SHA256SUMS.txt` before applying updates automatically. Place a `.portable` marker file next to `pylaios.exe` to store all config and SQLite data locally.

## Screenshots

All screenshots are captured from a live **Pylaios v0.1.1** installation on Windows 11, using the real indexed application library, real routing rules, and the pre-warmed picker.

<p align="center">
  <img src="docs/screenshots/picker-list.png" alt="Pylaios picker — list layout, light theme" width="608">
</p>
<p align="center"><sub><b>Picker — List layout (light theme).</b> Real application icons, Pinyin search, per-app Alt+digit shortcuts, and administrator elevation / default-open actions.</sub></p>

### Picker Layouts & Themes

<table>
  <tr>
    <td align="center" width="33%"><img src="docs/screenshots/picker-grid.png" alt="Pylaios picker — grid layout" width="260"><br><sub>Grid layout — large icons with arrow-key navigation</sub></td>
    <td align="center" width="33%"><img src="docs/screenshots/picker-pie.png" alt="Pylaios picker — radial wheel layout" width="260"><br><sub>8-sector radial wheel — hover to preview, click to launch</sub></td>
    <td align="center" width="33%"><img src="docs/screenshots/picker-dark.png" alt="Pylaios picker — dark theme" width="260"><br><sub>Dark theme — low-glare finish</sub></td>
  </tr>
</table>

### Management Console

<p align="center">
  <img src="docs/screenshots/console-apps.png" alt="Pylaios management console — Apps library" width="860">
</p>
<p align="center"><sub><b>Apps library</b> — one-click launch, app editing and multi-launch profiles, searchable categories, and live takeover status.</sub></p>

<table>
  <tr>
    <td align="center" width="50%"><img src="docs/screenshots/console-rules.png" alt="Pylaios management console — routing rules" width="420"><br><sub>Routing rules — declarative file & URL rules with priorities</sub></td>
    <td align="center" width="50%"><img src="docs/screenshots/console-history.png" alt="Pylaios management console — open history" width="420"><br><sub>Open history — re-launch recent apps or turn a record into a rule</sub></td>
  </tr>
  <tr>
    <td align="center" width="50%"><img src="docs/screenshots/console-settings.png" alt="Pylaios management console — integration & settings" width="420"><br><sub>Integration & settings — HKCU takeover, trust folders, themes, layouts</sub></td>
    <td align="center" width="50%"><img src="docs/screenshots/console-update.png" alt="Pylaios management console — software update" width="420"><br><sub>Software update — verified update check with proxy support</sub></td>
  </tr>
</table>

## Footprint & Performance

| Metric | Pylaios (Release, LTO) |
| :--- | :---: |
| Single executable size (`pylaios.exe`, all-in-one) | **~13.8 MB** |
| Background daemon idle working set | **~1.1 MB** |
| Pre-warmed `picker-host` idle working set | **~12.7 MB** |
| Idle CPU usage | **0%** |

## Download & Install

Grab the latest release from [GitHub Releases](https://github.com/XingLingQAQ/Pylaios/releases/latest):

| Package | Architecture | Description |
| :--- | :---: | :--- |
| `pylaios-vX.Y.Z-x64-setup.exe` | Windows x64 | Native zero-UAC GPUI installer (install / upgrade / uninstall, Start Menu shortcut, HKCU Uninstall entry) |
| `pylaios-vX.Y.Z-arm64-setup.exe` | Windows ARM64 | Native zero-UAC GPUI installer for ARM64 Windows |
| `pylaios-vX.Y.Z-x64.exe` | Windows x64 | Single-file portable executable (add `.portable` next to it for portable data) |
| `pylaios-vX.Y.Z-arm64.exe` | Windows ARM64 | Single-file portable executable for ARM64 Windows |
| `pylaios-vX.Y.Z-x64-shell-ext.zip` | Windows x64 | Optional Windows 11 top-level modern context menu DLL & registration scripts |
| `pylaios-vX.Y.Z-arm64-shell-ext.zip` | Windows ARM64 | Optional Windows 11 top-level modern context menu bundle for ARM64 |
| `SHA256SUMS.txt` | All | SHA-256 checksums for release verification |

> **System Requirements**: Windows 10 (2004 / Build 19041+) or Windows 11, x64 or ARM64. No WebView2, .NET, or external runtime required.

### Silent Install / Uninstall

```powershell
# Silent install to default directory (%LOCALAPPDATA%\Programs\Pylaios)
.\pylaios-v0.1.1-x64-setup.exe /S

# Custom directory without autostart
.\pylaios-v0.1.1-x64-setup.exe --silent --dir "D:\Tools\Pylaios" --no-autostart

# Silent uninstall (preserves %APPDATA%\Pylaios unless --purge-data is passed)
pylaios uninstall --silent
```

## Command-Line Reference

All commands are built directly into `pylaios.exe`. See [`docs/CLI.md`](docs/CLI.md) for full details.

| Command | Action |
| :--- | :--- |
| `pylaios [console]` | Open the graphical management console (default) |
| `pylaios daemon` | Start the single-instance background daemon, tray icon, global hotkey & pre-warmed picker host |
| `pylaios route [--force-picker] [--elevate] -- <files...>` | Evaluate routing rules and open target files (falls back to system default or picker) |
| `pylaios pick [--elevate] [--filter <id>] [--pin <id>] [-- <files...>]` | Show the app picker overlay directly |
| `pylaios scan` | Scan all app sources and refresh the SQLite index |
| `pylaios search <query> [-l <limit>]` | Fuzzy search indexed apps by name or Pinyin |
| `pylaios open -a <app> [--elevate] -- <files...>` | Open target files with the top matching app |
| `pylaios theme <light\|dark\|system>` | Switch theme mode and persist to `config.toml` |
| `pylaios trust [dir]` / `untrust [dir]` / `trusted` | Manage SHA-256 trust entries for project `.openwith.toml` files |
| `pylaios setup [--silent] [--dir <path>]` | Launch the native installer/updater wizard (or silent install) |
| `pylaios uninstall [--silent] [--purge-data]` | Launch the native uninstaller wizard (or silent uninstall) |
| `pylaios update [--check]` | Check GitHub Releases for updates and apply SHA-256 verified auto-update |
| `pylaios ping` / `stop-daemon` | Check daemon status or shut down gracefully |
| `pylaios repair --restore-com` | Remove `HKCU` COM "Open with" takeover and restore Windows defaults immediately |
| `pylaios register-menu` / `unregister-menu` | Register or remove classic Explorer context menu entries |
| `pylaios sha256 <file>` | Print the SHA-256 digest of a file |

## Configuration & Security

| Mode | Config File | State Database |
| :--- | :--- | :--- |
| Standard | `%APPDATA%\Pylaios\config.toml` | `%LOCALAPPDATA%\Pylaios\state.db` |
| Portable (`.portable` beside exe) | `<exe_dir>\data\config.toml` | `<exe_dir>\data\state.db` |

- **Strictly `HKCU`**: Never touches `HKLM`, `System32`, or protected system keys.
- **Transactional Rollback**: Registry writes snapshot existing values beforehand and roll back on failure; third-party overrides are never silently clobbered.
- **Verified Project Rules**: `.openwith.toml` files only activate after explicit SHA-256 trust and are invalidated automatically if modified.

## Architecture

Pylaios is organized as a modular Cargo workspace:

```text
crates/
├── core         # Config (TOML with comment-preserving edits), models, categories, storage paths
├── discovery    # App discovery, Pinyin search index, SQLite state store, icon cache, fs watcher
├── router       # File & URL rule engine, MIME/content sniff, NTFS zone & trusted .openwith.toml
├── executor     # Launch plan builder, elevation, multi-file strategy, SHA-256 helper
├── ipc          # Named Pipe client/server protocol for daemon & pre-warmed picker-host
├── win-bridge   # HKCU COM OpenWith, ProgId/MRU takeover, autostart, Explorer selection, installer
└── ui           # GPUI + gpui-kit console, pre-warmed popup picker (3 layouts) & native setup wizard
bins/
└── daemon       # Single all-in-one entry point (console, daemon, picker-host, setup, CLI)
extensions/
└── shell-ext    # Optional Windows 11 IExplorerCommand + Sparse MSIX modern context menu
```

## Build from Source

Requires the Rust toolchain (Edition 2024) on Windows with MSVC Build Tools.

```powershell
git clone https://github.com/XingLingQAQ/Pylaios.git
cd Pylaios

# Lint & test
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

# Build Release binary + native installer (dist\Pylaios-Setup.exe)
.\scripts\build-installer.ps1
```

Optional Windows 11 modern context menu extension (requires Windows SDK `MakeAppx.exe` & `SignTool.exe`):

```powershell
.\scripts\register-shell-ext.ps1
# Uninstall
.\scripts\unregister-shell-ext.ps1
```

## Documentation

- [Architecture](docs/ARCHITECTURE.md) — process model, crate boundaries, data flow, and security model
- [Configuration](docs/CONFIGURATION.md) — `config.toml` schema, routing/URL rules, launch profiles, and `.openwith.toml`
- [CLI Reference](docs/CLI.md) — complete subcommand and flag documentation
- [Usage Guide](docs/USAGE.md) — picker workflows, system integration toggles, and troubleshooting
- [Development Guide](docs/DEVELOPMENT.md) — build, test, and contribution conventions

## Friend Links

- [Linux.do](https://linux.do) — A friendly community for computer technology enthusiasts.

## License

Released under the [MIT License](LICENSE).
