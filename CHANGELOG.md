# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.2.3] - 2026-12-19

### Added

- Address bar suggestions from bookmarks and history: type part of an address or a title
  (accents are optional), pick a page with the arrow keys or the mouse, middle-click or
  Ctrl+click to open it in a new tab. Pages visited often and recently come first. The list
  is computed on your computer: nothing you type is sent anywhere before you press Enter.

### Changed

- The "What's new" page covers suggestions, PDF files and permission prompts.

### Fixed

- The address bar kept showing the previous address when it was left by clicking elsewhere
  and the page then changed.
- The permission and default browser prompts no longer take the keyboard while you type.
- Opening a link or a file from another application while rustsearch is running opens a tab
  in its window, and brings it to the front, instead of opening a second window.

## [0.2.1] - 2026-12-19

### Added

- Site requests in rustsearch's own prompt instead of Edge's: camera, microphone, location,
  notifications, clipboard and the other permissions (Windows; a choice is remembered per
  site, closing the prompt refuses once), opening another application from a link
  (Windows), and sites asking to open `mailto:` and other links, such as Gmail (all
  platforms). Once allowed, those links open on the chosen site in a new tab.

- PDF files open in rustsearch (Windows, macOS), with the engine's viewer: from a link,
  from the address bar (type or paste a file path, quotes included), by dropping a file on
  the window, and from the downloads panel. On Windows rustsearch is offered under "Open
  with" for PDF files and can be chosen as the default PDF reader; the uninstaller removes it.

### Fixed

- "Set as default" opened the Documents folder instead of the Windows default apps settings.
  Links to other applications and downloaded files are opened the same, more reliable way.

## [0.2.0] - 2026-12-19

### Added

- "What's new" page, opened in a tab on the first launch of a new version (installed
  builds), at `rustsearch://nouveautes`, and from the settings panel. Its rusted steel
  background is generated from the version number.
- Narrow windows: the update button shrinks to its icon, the home button hides, extra tabs
  are clipped and scroll with the mouse wheel instead of sliding under the title bar buttons.
  The window's minimum height is now 360 px, so panels always fit.
- Choice of search engine in a new settings panel: DuckDuckGo, Brave Search, Startpage,
  Qwant, Ecosia, Google, Bing or a custom address with `%s`. The engine's home page is the
  home page, and the address bar shows which engine searches.
- Several words on the command line are searched as one query.
- Downloads: saved to the Downloads folder, with a downloads panel (Ctrl+J) that opens when
  a download starts, a progress ring on the toolbar button, and open, show in folder, cancel
  (Windows) and clear actions. Edge's own download bubble is replaced.
- Bookmarks and history, saved between sessions: star button in the address bar (Ctrl+D),
  and a library panel with search, bookmarks (Ctrl+Shift+O) and history by day (Ctrl+H),
  to open, remove or clear entries.
- Fingerprinting protection, on all platforms: per-site, per-session noise on canvas, WebGL
  and audio readouts, a generic graphics card name and a lower CPU core count, in every
  frame. It follows the per-site shields switch and shows in the shields panel.
- Default browser prompt (Windows, Linux): rustsearch registers itself as a web browser
  (per user) and, when it is not the default, offers to open the system setting, with an
  option to never ask again. The Windows uninstaller removes the registration. Links and
  HTML files passed on the command line now open in a tab.
- Installers in every release: Windows setup (per-user, no administrator rights), Debian
  package and AppImage for Linux, disk image for macOS. The Windows executable now has its
  icon and version information.
- The profile (cookies, logins, cache) moved to the user's local app data folder, so it no
  longer depends on where the program is; the old profile next to the executable is copied
  over automatically.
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

[Unreleased]: https://github.com/RazorResearch/rustsearch/compare/V0.2.3...HEAD
[0.2.3]: https://github.com/RazorResearch/rustsearch/compare/V0.2.1...V0.2.3
[0.2.1]: https://github.com/RazorResearch/rustsearch/compare/V0.2.0...V0.2.1
[0.2.0]: https://github.com/RazorResearch/rustsearch/releases/tag/V0.2.0
