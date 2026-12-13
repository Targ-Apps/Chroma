# Contributing to Chroma

## Build the engine from source

Requires Rust, the `wasm32-unknown-unknown` target, `wasm-pack`, and the `engine` binary of Chroma-Server (`cargo build --release` in `Chroma-Server/`), which minifies `pkg/chroma.js`. No Node.js.

```bash
./build.sh      # wasm-pack build --target web --release, then minifies pkg/chroma.js
./dev.sh        # watch mode: rebuilds pkg/ on changes
cargo test
```

`chroma install` (from a checkout, `./cli/chroma.sh install`) provisions the same toolchain and installs the `chroma` command.

## Versioning

The canonical version is the single line in `VERSION`; `Cargo.toml` `[package].version` must match it. Bump it in the same change as any engine or CLI modification (patch: fix, minor: feature, major: breaking).

## Tests

The engine has two test suites, and CI (`chroma-wasm` job in `.github/workflows/workspace-static.yml`) runs both:

```bash
cargo test --locked                  # native unit tests
wasm-pack test --headless --firefox  # #[wasm_bindgen_test] tests inside a real browser
```

The wasm suite runs only in **Firefox**: never use Chromium or Chrome for these tests. It needs:

- the `wasm32-unknown-unknown` target (`rustup target add wasm32-unknown-unknown`) and `wasm-pack` 0.13.1;
- Firefox and `geckodriver` on the `PATH`. `webdriver.json` holds the Firefox capabilities (`moz:firefoxOptions`, headless).

On Windows, `wasm-pack` 0.13.1 ignores the `geckodriver` on the `PATH` and downloads geckodriver 0.24.0, which cannot drive current Firefox releases. Pass a recent one explicitly:

```bash
wasm-pack test --headless --firefox --geckodriver /path/to/geckodriver.exe
```
