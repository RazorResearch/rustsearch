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

rustsearch is a lightweight browser shell: a single native window with a custom title bar,
an address bar that understands both URLs and search queries, and the system's own web
engine for rendering. The whole UI fits in a few hundred lines of Rust and HTML, which makes
it easy to read, hack on and extend.

## Features

- **Custom title bar**: navigation, address bar and window controls in a single row, with
  drag to move, double-click to maximize and resizable edges.
- **Smart address bar**: type a URL (`example.com`, `localhost:8080`) or plain words to
  search with DuckDuckGo. A padlock shows whether the page uses HTTPS.
- **Light and dark themes** that follow the system setting.
- **Discord Rich Presence**: shows rustsearch on your Discord profile, with a link to this
  repository. The pages you visit are never sent to Discord.
- **Native rendering** through the system web engine: WebView2 on Windows, WebKitGTK on
  Linux, WKWebView on macOS.

## Getting started

You need a recent stable [Rust toolchain](https://rustup.rs/) (edition 2024).

```sh
git clone https://github.com/RazorResearch/rustsearch.git
cd rustsearch
cargo run --release
```

### Platform notes

| Platform | Status | Requirements |
|---|---|---|
| Windows 10/11 | Main target, tested | [WebView2 runtime](https://developer.microsoft.com/microsoft-edge/webview2/) (preinstalled on Windows 11) |
| Linux | Builds in CI, not tested by hand | `libwebkit2gtk-4.1-dev`, `libgtk-3-dev` (Debian/Ubuntu package names) |
| macOS | Builds in CI, not tested by hand | None |

## How it works

The window is created with [tao](https://crates.io/crates/tao) and has no system
decorations. It holds two child webviews created with [wry](https://crates.io/crates/wry):

- the **toolbar**, an HTML page ([src/ui/toolbar.html](src/ui/toolbar.html)) that acts as the
  title bar;
- the **content** webview, which shows the page being browsed.

The toolbar sends commands to Rust with `window.ipc.postMessage`. Rust drives the content
webview and the window, and updates the toolbar (address, loading state) by evaluating
JavaScript. A 5 px border is left uncovered around the webviews so the window can be
resized from its edges.

| File | Purpose |
|---|---|
| [src/main.rs](src/main.rs) | Window, event loop, webviews, command handling |
| [src/chrome.rs](src/chrome.rs) | Edge resizing and the app icon (drawn in code) |
| [src/navigation.rs](src/navigation.rs) | Turns address-bar input into a URL or a search |
| [src/discord.rs](src/discord.rs) | Discord Rich Presence |
| [src/ui/toolbar.html](src/ui/toolbar.html) | Toolbar and title bar UI |
| [examples/export_icon.rs](examples/export_icon.rs) | Exports the app icon to `assets/*.png` |

## Development

```sh
cargo test                        # unit tests
cargo clippy --all-targets        # lints
cargo fmt                         # formatting
cargo run --example export_icon   # regenerate assets/icon*.png
```

See [CONTRIBUTING.md](CONTRIBUTING.md) before opening a pull request.

## Roadmap

- [ ] Tabs
- [ ] Persistent history and bookmarks
- [ ] Keyboard shortcuts (Ctrl+L, Ctrl+T, F5, Alt+Left/Right)
- [ ] Configurable search engine
- [ ] Downloads

Ideas and pull requests are welcome: open an
[issue](https://github.com/RazorResearch/rustsearch/issues) to discuss a feature.

## Security

Please do not report security issues in public issues. See [SECURITY.md](SECURITY.md).

## License

rustsearch is released under the [MIT License](LICENSE).
