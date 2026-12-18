# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

- Dark interface based on `#39393b`.
- Automatic updates from GitHub Releases (Windows), verified with SHA-256, with a restart
  button in the title bar; release workflow publishing Windows, Linux and macOS builds (x86_64 and Arm) on
  `v*` / `V*` tags.
- Shields: ad and tracker blocking with adblock-rust and EasyList / EasyPrivacy (Windows),
  generic and site-specific hiding of ad slots, shield button with a blocked counter, and a
  panel to turn shields off per site (saved between sessions).
- Privacy protections: tracking parameters removed from URLs, Global Privacy Control signal
  (`Sec-GPC` header and `navigator.globalPrivacyControl`), WebRTC local IP protection, strict
  Edge tracking prevention.
- Open a URL or a search from the command line: `rustsearch <url>`.
- Tabs: one webview per tab, tab strip in the title bar with favicons and a loading
  indicator, middle-click to close, drag and drop to reorder, links opening a new window open in a new tab.
- Keyboard shortcuts: Ctrl+T, Ctrl+W, Ctrl+Tab, Ctrl+Shift+Tab, Ctrl+L.
- Native browser window with a custom title bar: navigation buttons, address bar and
  window controls, drag to move, double-click to maximize, resizable edges.
- Address bar that resolves URLs, hosts and search queries (DuckDuckGo).
- App icon drawn in code, exported to `assets/` by `cargo run --example export_icon`.
- Discord Rich Presence with a link to the GitHub repository.
