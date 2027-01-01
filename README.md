# Upscale

Native Windows PC game recorder, automatic highlight clipper, and optional YouTube Live zero-disk streamer built with **Rust** and **libobs**.

- **Website**: https://ynglav13.github.io/Upscale/
- **Downloads**: [Latest Windows Release](https://github.com/ynglav13/Upscale/releases/latest)
- **Privacy Policy**: https://ynglav13.github.io/Upscale/privacy.html

## Install (Windows 10 / 11)

Install directly via **Microsoft WinGet**:

```powershell
winget install ynglav13.Upscale
```

Or download the latest installer (`Upscale-Setup-v*.exe`) or portable zip from [GitHub Releases](https://github.com/ynglav13/Upscale/releases/latest).

## Key Features

- **Automatic Match & Mission Capture**: Detects Valorant matches, Ready or Not missions, CS2, Dota 2, League of Legends, and custom PC games with per-game Capture, Video, and Audio profiles.
- **Multi-Monitor Screen Capture & Instant Replay**: Capture or run Instant Replay on any connected display directly from the Top Bar or Settings.
- **Dual-Layer APM Timeline & Lossless Clipping**: Automatically pins Kills, Clutches, Aces, Suspect Down, Arrested, Evidence, Objective, and Retry markers with instant FFmpeg stream-copy highlight export.
- **YouTube Live (Zero-Disk Mode)**: Sign in with Google to auto-create titled Unlisted/Private/Public YouTube broadcasts per match, monitor live bitrate & dropped frames, publish highlight timestamps as YouTube Chapters, and copy the VOD link in one click.
- **Per-App Audio & Clean Mic**: Captures Game audio, Discord voice, and Microphone on separate tracks with a built-in native voice test and noise gate.
- **Automatic Storage Quota**: Automatically rotates oldest unstarred local recordings when your configured disk limit is reached.

## Building from Source (Windows x64)

```powershell
# Requires Rust toolchain (MSVC), OBS Studio x64 runtime, and Inno Setup 6
cargo build --release --workspace
```

Official releases are built automatically via GitHub Actions (`.github/workflows/release.yml`).

## Security & Code Signing

See [SECURITY.md](./SECURITY.md) for our vulnerability disclosure process and code signing policy.

## License

Licensed under the [MIT License](./LICENSE).
