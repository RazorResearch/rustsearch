# Contributing to rustsearch

Thanks for your interest in rustsearch! Bug reports, ideas and pull requests are all welcome.

By taking part in this project you agree to follow the [Code of Conduct](CODE_OF_CONDUCT.md).

## Reporting bugs and suggesting features

- Search [existing issues](https://github.com/RazorResearch/rustsearch/issues) first.
- Use the **Bug report** or **Feature request** template when opening a new issue.
- For a bug, include your OS, the rustsearch version or commit, and the steps to reproduce it.
- Security issues must **not** be reported in public issues: see [SECURITY.md](SECURITY.md).

## Setting up

1. Install a recent stable Rust toolchain with [rustup](https://rustup.rs/).
2. On Linux, install the WebKitGTK development packages:
   ```sh
   sudo apt install libwebkit2gtk-4.1-dev libgtk-3-dev
   ```
3. Fork the repository, clone your fork and run:
   ```sh
   cargo run
   ```

## Making changes

1. Create a branch from `main`: `git checkout -b feature/short-description`.
2. Keep each pull request focused on one change.
3. Add or update tests when you change logic (address resolution, resizing, etc.).
4. Before pushing, make sure all of these pass:
   ```sh
   cargo fmt --all --check
   cargo clippy --all-targets -- -D warnings
   cargo test
   ```
5. If your change is visible to users, add a line under **Unreleased** in
   [CHANGELOG.md](CHANGELOG.md).

### Code style

- Format with `rustfmt` (default settings) and keep `clippy` warning-free.
- Write comments and doc comments in English.
- Prefer small modules with a clear purpose; see the file table in the [README](README.md).
- Avoid new dependencies unless they clearly pay for themselves, and say why in the PR.

### Commit messages

Use short, imperative subject lines, for example:

```
Add keyboard shortcut to focus the address bar
Fix window border color in dark mode
```

## Pull requests

- Fill in the pull request template.
- Link the related issue (`Closes #123`).
- CI must pass on Windows, Linux and macOS before a merge.
- A maintainer will review your PR. Please be patient and open to feedback.

## License

By contributing, you agree that your contributions will be licensed under the
[MIT License](LICENSE).
