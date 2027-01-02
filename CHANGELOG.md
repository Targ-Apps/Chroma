# Changelog

All notable changes to the Chroma engine and CLI are documented here.

## Unreleased

- New: `batch(fn)` groups several writes: what shows them updates once, when `fn` returns.
- New: `render()` returns a function that takes the tree out again: it removes the nodes, runs the cleanups and stops everything the component created.
- New: SVG tags (`svg`, `path`, `circle`, `linearGradient`…) are created in the SVG namespace, so `e("svg", …)` is painted. Before, they were HTML elements that showed nothing.
- Change: what a reactive expression creates lives until its next run. Bindings, effects and memos of content that was replaced, of items a list removed or of a route that was left stop running, and their cleanups run. Before, they kept running for as long as the page was open, so an app got slower the more it was used.
- Change: a write runs each reader once, however many memos lie in between, and a memo is computed when it is read. A memo that gives the same primitive does not run its readers, and a text or attribute that would not change is not written.
- Fix: `useContext` inside a reactive expression finds the same provider when the expression runs again. Before, only the first run did.
- Fix: the `standard` template shows its files. The list, the "Up" and "Delete file" buttons and the text to save never appeared, because the component read its state only once.
- Fix: the `dynamic` and `standard` templates bring Chroma-Fs 1.0.0. They still had 0.1.3.
- Performance, in Firefox, before and after: creating 1000 rows 7.1 → 4.4 ms; adding one row to 1000 with `key` 0.80 → 0.22 ms; swapping two 2.7 → 0.24 ms; shuffling them all 3.9 → 1.4 ms; selecting one of 1000 rows 3.1 → 0.36 ms; 10,000 text updates 12 → 6.2 ms. The engine keeps its size (47 KB compressed). `node bench/run.mjs` in the engine repository repeats the measurement.
- New: `chroma multiple build <dir> --android` makes an APK, `--release` signs it with your key and `--aab` makes the bundle for Google Play; `chroma multiple run <dir> --android` installs the app on the connected phone or emulator and opens it. The CLI downloads no Android tools: it finds the ones you have (`JAVA_HOME`, `ANDROID_HOME`, `ANDROID_NDK_HOME`, `CHROMA_MULTIPLE_TEMPLATES`, or their usual folders) and changes none of them.
- New: `chroma multiple android` lists those tools, where each one was found, and how to get the ones that are missing.
- New: each Chroma-Multiple app declares what it uses on Android, and the links that open it, in `[package.metadata.chroma-multiple.android]` of its `Cargo.toml`. A new app declares only `internet`.
- New: Chroma-Multiple apps can vibrate, share, open the camera of the system, ask for the fingerprint, face or screen lock, hide their screen from screenshots and recent apps, and use Bluetooth Low Energy.
- New: `chroma multiple new <dir>` creates a complete Chroma-Multiple app (Rust + Godot) that `chroma multiple run <dir>` compiles and opens.
- Change: `chroma multiple` is a program of the CLI (`cli/modules/multiple`) that `chroma install` places in `$CHROMA_HOME/modules`; only `chroma` can run it. The existing commands, options and the installed runtime stay the same. It is written for Windows too, where it has not been tested yet.

## 0.9.1

- Fix: on Windows, `chroma.ps1` failed to start in PowerShell 5.1 (`UnexpectedToken`); it now runs and passes user flags such as `--verbose` through to the engine.
- New: `engine --version` (or `-V`) prints the version and exits instead of starting the static server.
- Fix: the static server sends response headers and body in one write.
- New: `routing: { "mode": "history", "fallback": "/index.html" }` in `chroma.json`: `chroma dev` and `chroma preview` answer unknown route-like paths (no file extension) with the app shell, so `createRouter({ mode: "history" })` apps work on reload and deep links; files that do not exist stay 404.
- Plugins: `chroma-style` 0.4.0. New utilities: `text-shadow-*`, `font-stretch-*`, `contain-*`, `mask-*`, `rotate-x/y/z-*`, `perspective-*`, `perspective-origin-*`. New variants: `prose-a:`, `prose-headings:`, `prose-code:` and the rest of the element variants, responsive prose sizes (`md:prose-lg`), and the layout scale `compact:`, `medium:`, `expanded:`. New layout components (`Container`, `Stack`, `Row`, `Grid`, `Cluster`, `Center`, `Sidebar`) in `plugins/chroma-style/layout/`, scanned automatically when an app imports them, with the density scale `cs-density-*` and `cs-touch`.
- Fix: the `dynamic` and `standard` templates (and `chroma fs init` in a dynamic app) no longer force `"backend": "filesystem"` in `chroma-fs.json`. That backend only exists in Chroma Desktop, so a new app opened in a browser tab failed to mount with "Filesystem backend requires Chroma Desktop"; without `backend` Chroma-Fs uses IndexedDB in the browser and the filesystem in Desktop.
- Schemas: the options of the build plugins `chroma-style`, `chroma-mdx`, `chroma-blog`, `chroma-seo` and `chroma-icons` are published as `chroma-plugins/<id>.options.schema.json` (`docs.targapps.xyz/schemas/`). Editors use them to complete and validate `pluginOptions.<id>` in `chroma.json`.
- Test: the class grammar of Chroma-Style exists in JavaScript and in Rust; both now read the same corpus (`Chroma-Style/test/corpus.json`) and CI fails when they disagree. `scripts/sync-chroma-plugins.sh --check` also covers the vendored copies inside the apps.

## 0.9.0

- New: `chroma test` runs the tests of an app or plugin (`*.test.js`, `*.test.mjs`, `*.test.chr`) in headless Firefox with the `@chroma/t2t/test` API: unit, component, browser, persistence and visual-regression tests, with source-mapped failure locations, `--json`/`--junit` reports, `--watch`, `--update-visual`, and compatibility with `node:test`/`node:assert`. No Node.js, no npm. Exit code 0 passed, 1 a test failed, 2 the run could not happen.
- Change: `chroma new`, `chroma recreate` and `chroma validate` run inside the `engine` binary (`engine new|recreate|validate`), the same on Linux, macOS and Windows; `chroma.sh` and `chroma.ps1` only start it. They need no `jq`, `curl`, `unzip`, `sed` or `find`, and `chroma validate` has the same flags, output and exit code everywhere.
- Change: `chroma add` verifies the SHA-256 of every vendored file against the registry (bundled copy or CDN) and installs nothing on a mismatch; `chroma add --list` shows the license; the catalog gains GSAP 3.15.0.
- Plugins: `chroma-fs` 1.0.0 (plain JavaScript without a build step, v1 API frozen, experimental `remote` backend for HTTP document stores), `chroma-router` 0.3.0 (its manifest is generated by the build plugin; Node generator removed), `chroma-t2t` 0.2.0 (Node bridge removed). `scripts/sync-chroma-plugins.sh --check` verifies every vendored copy.

## 0.8.4

- Tests: the `#[wasm_bindgen_test]` suite runs in headless Firefox (`wasm-pack test --headless --firefox`); `webdriver.json` now holds Firefox capabilities instead of Chrome ones. No engine change.

## 0.8.3

- Fix: `For` with `key` mounts new item wrappers when ordering, so the first keyed render (and any new last item) is no longer empty; it logged `chroma: error ordering For items: NotFoundError` before.

## 0.8.2

- Fix: the engine builds without Clippy warnings on current stable Rust for `wasm32-unknown-unknown` (`router.rs`, `graph.rs`), with and without the `perf-route-stream` and `perf-snapshot` features; no behavior change.

## 0.8.1

- Fix: the runtime builds without Clippy warnings (`components.rs`, `variants.rs`); no behavior change.
- Fix: `chroma install` from a checkout installs the schema catalog of `targ-apps-docs/public/schemas` when the CLI folder has none, so `chroma validate` accepts newer manifest keys such as `lint`.

## 0.8.0

- New: `chroma lint --project [dir] [--json]` runs the bundled project, plugin and `.chr` syntax rules (the standalone `chroma-lint.mjs` installed next to the CLI). It needs Node.js 20 or newer, no npm or npx.
- Plugins: `chroma-fs` 0.1.3 and `chroma-router` 0.2.0 ship with the CLI templates; `chroma-t2t` 0.1.1 splits its tests into `test:node` (the plugin's own) and `test:app` (an app's smoke run).

## 0.7.1

- Fix: `cva` preserves the declaration order of variant groups, so generated class names match documented examples consistently.

## 0.7.0

`chroma build` makes the output smaller (engine 0.4.0). The new `build.compression` key of `chroma.json` picks a mode (`basic`, `balanced`, `max`) and overrides single settings; `false` turns it all off.

- New: fonts. Every `.ttf`/`.otf` in the output becomes a `.woff2` (brotli) and its references in HTML, CSS and JS are rewritten (file name, `format()` hint, `type="font/..."`). Grift Variable: 124 KB to 62 KB.
- New: PNG. Lossless recompression (color-model and palette reduction, filter search, Zopfli) with metadata dropped and the color chunks kept. Optimized files carry a private `chOp` chunk so later builds skip them.
- New: `images.format` converts PNG to lossless WebP (`webp`) or lossy AVIF at `images.quality` (`avif`, default 85). A PNG is only converted when every reference can be rewritten: absolute URLs, `<meta>` tags, icon and manifest links, JSON-LD, web manifests, sitemaps, feeds, non-sRGB ICC profiles and `images.keep` globs keep the original. `images.convert` and `images.exclude` narrow the candidates.
- New: `plugins` minifies the copied `plugins/` folder (ES modules, CSS, JSON). `precompress` writes `.br` (brotli 11) and `.gz` (Zopfli) next to JS, CSS, HTML, JSON, SVG, XML, text and `.wasm`.
- The default is `balanced`: fonts, lossless PNG, plugin minification. Nothing lossy happens unless `images.format` is `avif`.
- The JS minifier (Oxc) is already at its fixed point: a second pass leaves the bundle unchanged. Precompression is what shrinks the transfer (304 KB bundle: 88 KB brotli, 97 KB gzip).

## 0.6.0

- New: `chroma preview --host <ip>` (and `engine preview --host <ip>`) binds another address, for example `0.0.0.0` to serve other machines from a server or a VM. The default stays `127.0.0.1`; a non-loopback address logs a warning because the server has no TLS and no authentication.

- Fix: without `jq`, `chroma recreate`, `chroma new` and `chroma validate` read the `plugins` array of a multi-line `chroma.json` (they found nothing) and stopped with an error when a key such as `plugins` was absent (`set -e` + `pipefail`). The `json_array` and `json_field` helpers now join lines and treat a missing key as empty. This is what stopped `chroma recreate` inside slim Docker images, which have no `jq`.

## 0.5.0

- New: `chroma recreate [path] [--template static|dynamic|standard] [--dry-run]` restores the Chroma files a project is missing (`pkg/`, `chroma.json`, `jsconfig.json`, `chroma-fs.json` and the runtime plugins listed in `chroma.json`) from the installed templates and engine. It only adds what is absent: it never overwrites or deletes anything, so project sources are untouched. Meant for fresh clones, deploy targets, and copied sources without `pkg/` or `chroma.json`.

## 0.4.0

Chroma no longer needs Node.js, npm, esbuild, or `node_modules` in any project. `chroma dev`, `chroma preview`, `chroma build`, and `chroma add` depend only on the CLI and its `engine` binary (Chroma-Server 0.2.0), which now contains Chroma's own compiler built on Oxc (`chroma-compiler`) and the global build plugins (`chroma-plugins`).

- New: `chroma preview [--port] [--dir]` serves the build output like a static host (no live reload). `chroma serve` stays as an alias.
- New: `engine build`, `engine preview`, `engine dev`, `engine add`, `engine minify`, and `engine validate-schema` subcommands. Plain `engine --port --dir` still works.
- Change: `chroma build` bundles, transpiles, and minifies with the Chroma compiler; static mode minifies scripts and CSS and inlines the WASM engine without Node; HTML is minified without touching `<script>`, `<style>`, `<pre>`, or `<textarea>`. The output also gets `assets/`, the contents of `public/` (copied to the root of `outDir`), and the local files `index.html` points to.
- Change: `chroma add` runs inside the engine (no Node). Missing files are downloaded with the system `curl`.
- Change: `chroma validate` checks the schema with the engine (no `npm install ajv`), accepts global build plugin names in `plugins`, and warns about `node_modules/`, a `package.json` with dependencies or scripts that call npm/node, and `scripts/` files that bundle or minify. `--strict` turns those warnings into errors.
- New: `chroma.json` `plugins` accepts the global build plugins `chroma-mdx`, `chroma-blog`, `chroma-seo`, `chroma-icons`, and `chroma-style` next to runtime plugins; `pluginOptions.<name>` configures them. `chroma dev` compiles `.mdx` on request, serves the files plugins generate at their URL, and regenerates them (before the live reload) when watched files change.
- Change: the templates have no `package.json` and no Node tooling, and the `dynamic` and `standard` templates set `engine.rebuildWasm` to `false`. `wasm-pack` is only needed when `engine.rebuildWasm` is `true`.
- Removed: `chroma fs link` (it needed npm), `lib/chroma-add.mjs`, and every `npx esbuild` call (`Chroma/build.sh` minifies `pkg/chroma.js` with `engine minify`).

## 0.3.13

- Fix: `Show` now follows JavaScript truthiness for numbers. `NaN` (like `0` and `-0`) is falsy, so `when: () => NaN` renders the fallback.
