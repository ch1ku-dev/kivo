# KIVO

A lightweight, open-source, read-only disk space analyzer for Windows 10/11 built in Rust.

![KIVO squarified treemap view](assets/screenshots/treemap.png)

## Highlights

- **Fast parallel scanning** — Work-stealing traversal via `rayon` into a flat Arena Tree (`NodeId = u32`), skipping Windows reparse points/junctions (`FILE_ATTRIBUTE_REPARSE_POINT`) to avoid infinite loops and handling `ERROR_ACCESS_DENIED` gracefully without admin privileges.
- **Read-only by design** — KIVO never deletes, renames, moves, or modifies files on disk.
- **Calm native Windows 11 UI** — Frameless single-surface window with Windows 11 Acrylic backdrop (Mica and solid dark fallbacks), rounded DWM corners, `Segoe UI Variable` + `Cascadia Mono` typography, crisp vector icons, collapsible `208px` / `48px` sidebar, and compact Arke-inspired context menus.
- **Interactive squarified treemap** — Bruls–Huizing–van Wijk layout with 2-level nested folder previews, tiny-item grouping (`Other`), strict label clipping, linked selection with Explorer view, and full layout caching.
- **Instant navigation & search** — Sortable columns, clickable breadcrumbs, top 200 largest files view (O(N) selection), and case-insensitive search (including extension queries like `.iso` or `.exe`).
- **Low idle footprint** — Zero continuous repaints when not scanning (`0.0000s` idle CPU delta over 3s) and a **`7.80 MiB`** standalone `kivo.exe` (`cargo build --release`).

### Measured Release Performance (`target\release\kivo.exe`)

| Metric | Value |
| --- | --- |
| Standalone binary size | `7.80 MiB` (`8,174,080` bytes) |
| Cold-start idle RAM / CPU (3s) | `192.0 MB` / `0.0000s` |
| `D:\` scan (`224.4 GiB`, `74,428` files, `7,431` dirs, `3` denied) | **`111 ms`** |
| Post-scan RAM / idle CPU (3s) | `212.3 MB` / `0.0000s` |

*Measured on the development Windows 11 machine (`x86_64-pc-windows-msvc`). Actual scan times vary with storage speed and OS cache state.*

## Screenshots

### Explorer View
![KIVO Explorer view](assets/screenshots/explorer.png)

### Treemap View
![KIVO Treemap view](assets/screenshots/treemap.png)

### Largest Files View
![KIVO Largest Files view](assets/screenshots/largest-files.png)

## Keyboard Shortcuts

| Shortcut | Action |
| --- | --- |
| `Ctrl+B` | Toggle sidebar (expanded / `48px` icon rail) |
| `Ctrl+P` / `Ctrl+F` | Focus search bar |
| `ArrowUp` / `ArrowDown` | Move row selection in Explorer, Largest Files, and Search |
| `Enter` | Open selected folder (or jump to file in Explorer view) |
| `Backspace` | Navigate to parent folder (when search is not focused) |
| `Ctrl+Shift+E` | Reveal selected item in Windows Explorer |
| `Ctrl+C` | Copy selected item's full path (when search is not focused) |
| `Esc` | Clear search and return to Explorer |

## Download & Run

Download the latest release (`kivo.exe`, `kivo-<tag>-windows-x64.zip`, and `SHA256SUMS.txt`) from:

<https://github.com/ch1ku-dev/kivo/releases/latest>

> **Windows SmartScreen note:** KIVO is an unsigned indie open-source executable. On first launch, Windows SmartScreen may show a warning. To run it after verifying the checksum, click **More info** → **Run anyway**.

Verify the SHA-256 checksum in PowerShell:

```powershell
Get-FileHash .\kivo.exe -Algorithm SHA256
```

Compare the printed hash against `SHA256SUMS.txt` from the release page.

## Build from Source

Requires Rust (`stable-x86_64-pc-windows-msvc`) on Windows 10 or 11.

```powershell
git clone https://github.com/ch1ku-dev/kivo.git
cd kivo
cargo test
cargo build --release
.\target\release\kivo.exe
```

## Roadmap

- **v0.2** — Smart read-only badges highlighting common reclaimable folders (caches, build artifacts, temp directories).
- **v0.3** — Snapshot save & diff to compare disk usage changes over time.
- **Future** — Optional NTFS `$MFT` fast-path reader for near-instant full-volume enumeration when elevated.

## License

MIT License — see [LICENSE](LICENSE). Copyright (c) 2026 `ch1ku-dev`.
