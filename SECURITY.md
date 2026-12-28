# Security Policy

## Supported Versions

Only the latest release of **Upscale** on [GitHub Releases](https://github.com/ynglav13/Upscale/releases/latest) receives security updates and bug fixes.

## Reporting a Vulnerability

If you discover a security vulnerability in Upscale, please report it privately rather than opening a public issue:

- **Email**: `laavie2k@gmail.com`
- Please include a clear description of the issue, steps to reproduce, and affected version.

We aim to acknowledge reports within 72 hours and publish a fix in the next release.

## Code Signing Policy

Free code signing provided by [SignPath.io](https://signpath.io/), certificate by [SignPath Foundation](https://signpath.org/).

### Team Roles

- **Committers & Approvers**: Repository maintainers (`ynglav13`).
- **Build System**: Official Windows binaries (`upscale.exe`, `Upscale-Setup-*.exe`) are built exclusively from this public GitHub repository via GitHub Actions (`.github/workflows/release.yml`).

### Privacy & Telemetry

Upscale is a local-first Windows desktop application with no backend server and no analytics/telemetry. Optional Google OAuth integration communicates directly between the user's machine and the YouTube Data API v3 solely to create broadcasts and update chapter descriptions. See our full [Privacy Policy](https://ynglav13.github.io/Upscale/privacy.html).
