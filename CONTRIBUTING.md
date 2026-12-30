# Contributing to Chroma

## Build the engine from source

Requires Rust, the `wasm32-unknown-unknown` target, `wasm-pack`, and the `engine` binary of Chroma-Server (`cargo build --release` in `Chroma-Server/`), which minifies `pkg/chroma.js`. No Node.js.

```bash
./build.sh      # wasm-pack build --target web --release, then minifies pkg/chroma.js
./dev.sh        # watch mode: rebuilds pkg/ on changes
cargo test
```

`chroma install` (from a checkout, `./cli/chroma.sh install`) provisions the same toolchain and installs the `chroma` command.

## Local Windows CLI archive

Run these commands from this repository with Git, Windows PowerShell 5.1, the built web runtime in `pkg/` and the matching Windows release of Chroma Server. Use a new output directory. The schema catalog is optional and must contain `chroma/chroma.schema.json` when supplied.

```powershell
.\cli\scripts\build-chroma-cli.ps1 -Engine '..\Chroma-Server\target\release\engine.exe' -Schemas '..\targ-apps-docs\public\schemas' -OutputDirectory '..\windows-cli'
$zip = Get-ChildItem '..\windows-cli\Chroma-CLI-*-windows-x64.zip'
.\cli\tests\Test-WindowsPackage.ps1 -Archive $zip.FullName
```

The packager checks the PE architecture and runtime version. Use `-Architecture arm64` only with a native ARM64 executable. It includes the tracked templates, plugins, legacy registry and the prebuilt runtime. The ZIP has a checksum alongside it. Its internal `SHA256SUMS` covers the native engine and WASM. These hashes check file integrity. They do not authenticate the publisher.

The test installs the extracted ZIP into a temporary directory with a minimal process PATH. It runs the installed command, checks repeat installation and verifies that invalid packages leave the installed engine and unrelated files intact. This distribution supports static apps without a development toolchain. It omits the optional standalone Node linter and Chroma Desktop.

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

### Document navigation

Run the pages integration test separately because navigating away would unload the
WASM test runner. It needs Node.js 20+ (no npm packages), Firefox and geckodriver.
Set `FIREFOX_BIN` and `GECKODRIVER` if the executables are outside the usual paths.

```bash
wasm-pack build --dev --target web
node tests/pages-firefox.mjs
```

The test serves the web package on loopback, clicks through static, nested and
dynamic routes and a native link, and checks the actual document requests,
mounted component, query, fragment and history length. Pass a different web
package directory as the first argument if needed.
