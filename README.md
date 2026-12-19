<p align="center">
  <img src="assets/icon-256.png" width="96" alt="rustsearch icon">
</p>

<h1 align="center">rustsearch</h1>

<p align="center">
  A small, native web browser written in Rust.
</p>

<p align="center">
  <a href="https://github.com/RazorResearch/rustsearch/actions/workflows/ci.yml"><img src="https://github.com/RazorResearch/rustsearch/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue.svg" alt="MIT license"></a>
</p>

---

rustsearch is a lightweight browser shell: a single native window with tabs, a custom title
bar, an address bar that understands both URLs and search queries, and the system's own web
engine for rendering. The whole UI fits in a few hundred lines of Rust and HTML, which makes
it easy to read, hack on and extend.

## Features

- **Tabs**: open, close, switch and drag to reorder tabs from the strip in the title bar, with favicons and
  a loading indicator. Links that open a new window open in a new tab.
- **Custom title bar**: the tab strip doubles as the title bar, with window controls, drag to
  move, double-click to maximize and resizable edges.
- **Keyboard shortcuts**: Ctrl+T (new tab), Ctrl+W (close tab), Ctrl+Tab / Ctrl+Shift+Tab
  (next / previous tab), Ctrl+L (address bar), Ctrl+D (bookmark), Ctrl+H (history),
  Ctrl+Shift+O (bookmarks), Ctrl+J (downloads). Middle-click a tab to close it.
- **Shields** (Windows): ads and trackers are blocked with
  [adblock-rust](https://github.com/brave/adblock-rust), the engine behind Brave, and the
  EasyList and EasyPrivacy lists. Empty ad slots are hidden. A shield button shows how many
  requests were blocked on the page and lets you turn shields off for a site.
- **Privacy by default**: tracking parameters (`utm_*`, `fbclid`, `gclid`…) are removed from
  links, every request carries the Global Privacy Control signal, WebRTC does not reveal your
  local IP address, and Edge's tracking prevention is set to strict.
- **Fingerprinting protection** (all platforms): like Brave, rustsearch adds tiny, invisible
  noise to what fingerprinting scripts read (canvas, WebGL and audio output), hides the
  graphics card name and reports a lower CPU core count. Each site sees stable values for
  the whole session, but different from every other site, and new ones at each launch.
- **Bookmarks and history**: a star in the address bar (Ctrl+D) bookmarks the page; the
  library button next to the shield opens a searchable panel with your bookmarks
  (Ctrl+Shift+O) and your history grouped by day (Ctrl+H), where entries can be opened
  (Ctrl+click or middle-click for a new tab), removed, or the whole history cleared. Both are
  saved in `rustsearch/` in your app data folder.
- **Downloads**: files are saved to your Downloads folder and listed in a downloads panel
  (Ctrl+J) that opens when a download starts, with progress, cancel (Windows), open, show in
  folder and clear. The toolbar button shows overall progress. The list is kept between
  sessions in `rustsearch/downloads.json`.
- **Permission prompts**: when a site asks for the camera, microphone, location,
  notifications or to open `mailto:` links (Gmail), rustsearch asks in its own prompt;
  allowed mail sites then open `mailto:` links in a new tab.
- **PDF files** (Windows, macOS): PDFs open in a tab with the built-in viewer (zoom,
  search, print, save), from a link, a file path typed in the address bar, a file dropped on
  the window or the downloads panel. On Windows, rustsearch appears under *Open with* for
  PDFs and can be set as the default PDF reader.
- **Smart address bar**: type a URL (`example.com`, `localhost:8080`) or plain words to
  search with your search engine. A padlock shows whether the page uses HTTPS.
- **Address bar suggestions**: as you type, pages from your bookmarks and history that match
  the address or the title show below the bar. The list is computed on your computer;
  nothing you type is sent anywhere before you press Enter.
- **Choice of search engine**: DuckDuckGo (default), Brave Search, Startpage, Qwant, Ecosia,
  Google, Bing, or any engine from its address (`https://example.com/search?q=%s`), picked in
  the settings panel (gear button). Its home page is also the browser's home page.
- **What's new page**: after an update, the first launch opens `rustsearch://nouveautes`,
  a page that walks through the release; it can be reopened from the settings panel.
- **Dark interface** built on a single graphite gray (`#39393b`) with an orange accent.
- **Automatic updates** (Windows): new releases are downloaded from GitHub, checked against
  their SHA-256 checksum and installed in the background; a button offers to restart.
- **Default browser prompt** (Windows, Linux): when rustsearch is not your default browser,
  it offers to become it, with "Not now" and "Don't ask again". On Windows it registers
  itself as a browser and opens the Settings page where you confirm (Windows does not let
  apps change the default themselves); links and HTML files then open in rustsearch.
  Installed builds only.
- **Discord Rich Presence**: shows rustsearch on your Discord profile, with a link to this
  repository. The pages you visit are never sent to Discord.
- **Native rendering** through the system web engine: WebView2 on Windows, WebKitGTK on
  Linux, WKWebView on macOS.

## Install

Download the installer for your system from the
[latest release](https://github.com/RazorResearch/rustsearch/releases/latest):

| System | File |
|---|---|
| Windows | `rustsearch_<version>_x64-setup.exe` (or `_arm64-setup.exe` on Arm PCs) |
| Debian, Ubuntu | `rustsearch_<version>_amd64.deb` (or `_arm64.deb`), then `sudo apt install ./rustsearch_*.deb` |
| Other Linux | `rustsearch_<version>_x86_64.AppImage`, then `chmod +x` and run it |
| macOS | `rustsearch_<version>_aarch64.dmg` (Apple Silicon) or `_x64.dmg` (Intel) |

The Windows installer needs no administrator rights: it installs for the current user in
`%LOCALAPPDATA%\rustsearch` and adds a Start menu shortcut. Uninstall from Windows settings;
your profile is kept unless you tick the option to delete it.

Builds are not code-signed yet, so Windows SmartScreen and macOS Gatekeeper warn on first launch.

## Getting started

You need a recent stable [Rust toolchain](https://rustup.rs/) (edition 2024).

```sh
git clone https://github.com/RazorResearch/rustsearch.git
cd rustsearch
cargo run --release
# or open a page directly:
cargo run --release -- https://www.rust-lang.org
```

### Platform notes

| Platform | Status | Requirements |
|---|---|---|
| Windows 10/11 | Main target, tested | [WebView2 runtime](https://developer.microsoft.com/microsoft-edge/webview2/) (preinstalled on Windows 11) |
| Linux | Builds in CI, not tested by hand | `libwebkit2gtk-4.1-dev`, `libgtk-3-dev` (Debian/Ubuntu package names) |
| macOS | Builds in CI, not tested by hand | None |

## How it works

The window is created with [tao](https://crates.io/crates/tao) and has no system
decorations. It holds child webviews created with [wry](https://crates.io/crates/wry):

- the **toolbar**, an HTML page ([src/ui/toolbar.html](src/ui/toolbar.html)) with the tab
  strip (which acts as the title bar) and the navigation bar;
- one **content** webview per tab. Only the active tab's webview is visible, so switching tabs
  is instant and background tabs keep their state.

The toolbar sends commands to Rust with `window.ipc.postMessage`. Rust drives the content
webviews and the window, and updates the toolbar (address, loading state) by evaluating
JavaScript. Web pages only get a small script that forwards the tab shortcuts and asks for
cosmetic filters; their IPC channel accepts nothing else, and a page can only close its own
tab. A 5 px border is left
uncovered around the webviews so the window can be resized from its edges.

| File | Purpose |
|---|---|
| [src/main.rs](src/main.rs) | Window, event loop, webviews, command handling |
| [src/tabs.rs](src/tabs.rs) | Tab list and selection rules |
| [src/chrome.rs](src/chrome.rs) | Edge resizing and the app icon (drawn in code) |
| [src/navigation.rs](src/navigation.rs) | Turns address-bar input into a URL or a search |
| [src/suggest.rs](src/suggest.rs) | Finds the bookmarks and history pages to suggest |
| [src/ui/suggestions.html](src/ui/suggestions.html) | Suggestion list below the address bar |
| [src/shields/](src/shields/) | Ad and tracker blocking, per-site settings, URL cleaning |
| [src/shields/webview2.rs](src/shields/webview2.rs) | Windows request filtering through WebView2 |
| [src/ui/shields.html](src/ui/shields.html) | Shields panel |
| [src/discord.rs](src/discord.rs) | Discord Rich Presence |
| [src/updater.rs](src/updater.rs) | Automatic updates from GitHub Releases |
| [src/profile.rs](src/profile.rs) | Profile folder (cookies, logins, cache) |
| [build.rs](build.rs) | Embeds the icon in the Windows executable |
| [packaging/](packaging/) | Linux desktop entry used by the installers |
| [src/ui/toolbar.html](src/ui/toolbar.html) | Toolbar and title bar UI |
| [examples/export_icon.rs](examples/export_icon.rs) | Exports the app icon to `assets/*.png` |

## Development

```sh
cargo test                        # unit tests
cargo clippy --all-targets        # lints
cargo fmt                         # formatting
cargo run --example export_icon   # regenerate assets/icon*.png and icon.ico
cargo install cargo-packager --locked
cargo packager --release --formats nsis   # build the installer into dist/ (deb, appimage, dmg elsewhere)
```

See [CONTRIBUTING.md](CONTRIBUTING.md) before opening a pull request.

## Roadmap

- [x] Tabs
- [x] Drag to reorder tabs
- [x] Ad and tracker blocking (Windows)
- [ ] Ad and tracker blocking on Linux and macOS
- [x] Fingerprinting protection
- [ ] Private tabs
- [x] Persistent history and bookmarks
- [x] Address bar suggestions from history and bookmarks
- [x] Tab and address-bar keyboard shortcuts
- [x] Offer to become the default browser
- [x] Configurable search engine
- [x] Downloads

Ideas and pull requests are welcome: open an
[issue](https://github.com/RazorResearch/rustsearch/issues) to discuss a feature.

## Shields and privacy

Request blocking runs inside WebView2's `WebResourceRequested` event, so it is only available
on Windows for now. On first launch, the filter lists are downloaded from `easylist.to` and
compiled in the background (pages load unfiltered for a few seconds); the compiled engine is
cached in your local app data folder and refreshed every four days. Sites where you turned
shields off are saved in `rustsearch/shields.json` in your app data folder.

Fingerprinting protection runs as a script injected into every page and frame before the
page's own scripts. It follows the per-site shields switch. It does not cover web workers, the
list of installed fonts or the screen size yet.

rustsearch reduces tracking, but it does not make you anonymous: websites still see your IP
address, and pages are rendered by Microsoft's WebView2. Use Tor or a trusted VPN if you need
to hide your IP address.

## Updates and releases

Release builds check
[the latest GitHub release](https://github.com/RazorResearch/rustsearch/releases/latest)
10 seconds after launch, then every 6 hours. When it is newer than the running version, the
build for your platform is downloaded, verified against its `.sha256` checksum and swapped in
for the running executable; a **Mettre à jour** button then restarts the browser on the new version.
Debug builds (`cargo run`) never update, nor do Linux packages (`.deb`, AppImage), which
are updated by downloading the new version. Set `RUSTSEARCH_NO_UPDATE=1` to turn updates off.

To publish a release:

1. Bump `version` in [Cargo.toml](Cargo.toml) and move the **Unreleased** notes in
   [CHANGELOG.md](CHANGELOG.md) under the new version.
2. Commit, then tag and push: `git tag v0.2.0 && git push origin v0.2.0` (`V0.2.0` works too).
   A tag with a suffix, such as `v0.3.0-beta.1`, is published as a pre-release, which
   installed browsers do not update to.
3. The [Release workflow](.github/workflows/release.yml) runs the tests, builds every platform,
   makes the installers listed in [Install](#install), and publishes the release once all
   builds succeed. It also attaches the bare executables, which the updater uses:

| Asset | Platform |
|---|---|
| `rustsearch-windows-x86_64.exe` | Windows 10/11, Intel/AMD |
| `rustsearch-windows-aarch64.exe` | Windows 11 on Arm |
| `rustsearch-linux-x86_64` | Linux, Intel/AMD (glibc 2.35+, WebKitGTK 4.1) |
| `rustsearch-linux-aarch64` | Linux on Arm (glibc 2.35+, WebKitGTK 4.1) |
| `rustsearch-macos-aarch64` | macOS on Apple Silicon |
| `rustsearch-macos-x86_64` | macOS on Intel |

Each asset comes with a `.sha256` file, and `SHA256SUMS.txt` lists them all. Builds are not
code-signed: Windows SmartScreen and macOS Gatekeeper warn on first launch. On Linux and macOS,
make the file executable first (`chmod +x rustsearch-linux-x86_64`).

## Security

Please do not report security issues in public issues. See [SECURITY.md](SECURITY.md).

## License

rustsearch is released under the [MIT License](LICENSE).
