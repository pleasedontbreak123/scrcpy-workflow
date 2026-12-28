# Changelog

All notable changes to Scrcpy Workflow are documented in this file.

## v1.0.0 - 2026-12-28

First stable release.

### Added

- Rust supervisor for Android 17 ADB Wi-Fi discovery, trusted-network checks,
  hardware-serial binding, Scrcpy lifecycle management, and single-instance
  operation.
- Tauri v2 manager with a frameless Adwaita-inspired Header Bar, split-view
  navigation, Preferences groups with Boxed Lists, hover/focus help, and
  persistent light/dark themes.
- Management views for the bound phone, trusted networks, Scrcpy behavior and
  video settings, and recent supervisor logs.
- Official Scrcpy v5.2 binary runtime integration and vendored upstream source
  under `vendor/scrcpy`.
- Documentation, configuration template, Apache-2.0 project license, and
  bundled Inter font under the SIL Open Font License.

### Security

- Local-only control files with no cloud relay or listening control port.
- Trusted-network enforcement using the phone's `wlan0` subnet rather than VPN
  routes.
- Default clipboard synchronization and audio transport disabled.
- Local configuration, logs, runtime binaries, build output, and secrets are
  excluded from Git.

### Validation

- Four Rust backend tests covering settings, Android network parsing, ADB shell
  sections, and trusted-network configuration.
- Playwright checks for responsive layout, sidebar view switching, theme
  persistence, command feedback, and hover help.