# Contributing to Game List Handheld

Contributions, handheld compatibility reports, and UI polish PRs are welcome!

## Development Workflow

1. Fork the repository and create a feature branch from `main`.
2. Keep changes focused and test locally with `cargo run -- --demo`.
3. Run the local checks before pushing:
   ```sh
   cargo fmt --all --check
   cargo clippy --all-targets --locked -- -D warnings
   cargo test --locked
   ```
4. For UI changes, generate headless 640×480 screenshots and inspect them for clipping or overlap at both `Large` and `Compact` text sizes:
   ```sh
   GAMELIST_CONFIG=/dev/null cargo run -- --screenshot-demo ./screenshots
   ```
5. Never commit personal `config.toml` files, API keys (`glk_...`), or screenshots containing personal account details.

## Commit & PR Style

- Use clear conventional commit subjects (e.g. `feat: add quick filter`, `fix(roms): handle multi-disc m3u files`, `docs: add RG35XXH notes`).
- Open pull requests against `main` and ensure all GitHub Actions checks (`lint-and-test` and `build-rocknix-arm64`) pass.
