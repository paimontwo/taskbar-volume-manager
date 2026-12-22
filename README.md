# Taskbar Volume Manager

A Windows 10/11 tray utility written in Rust that adjusts per-application Volume Mixer levels by scrolling over taskbar icons.

## Features

- **Per-app volume:** Hover over an app icon on the taskbar and scroll to change its volume (multi-process apps like Chrome and Discord are grouped together).
- **Master volume:** Scroll over empty taskbar space to change system volume.
- **Volume overlay:** Floating popup positioned above taskbar thumbnails.
- **System tray:**
  - Left-click to pause or resume.
  - Right-click for Start with Windows, Volume Step (`2%`, `4%`, `5%`, `10%`), Language (`English` / `Turkish`), Check for Updates, and Exit.

## Usage

1. Download `TaskbarVolumeManager.exe` from [Releases](https://github.com/paimontwo/taskbar-volume-manager/releases).
2. Run it — it sits in the system tray.
3. Scroll over any taskbar icon to adjust that app's volume.

Config is stored at `%APPDATA%\TaskbarVolumeManager\config.ini`.

## Build

Requires [Rust](https://rustup.rs/) (`x86_64-pc-windows-msvc`) and Visual Studio Build Tools (C++ workload + Windows SDK).

```powershell
cargo build --release
```

Output: `target\release\TaskbarVolumeManager.exe`

## License

[MIT](LICENSE)
