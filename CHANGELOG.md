# Changelog

All notable changes to the Chroma engine and CLI are documented here.

## 0.8.4

- Tests: the `#[wasm_bindgen_test]` suite runs in headless Firefox (`wasm-pack test --headless --firefox`); `webdriver.json` now holds Firefox capabilities instead of Chrome ones. No engine change.

## 0.8.3

- Fix: `For` with `key` mounts new item wrappers when ordering, so the first keyed render (and any new last item) is no longer empty; it logged `chroma: error ordering For items: NotFoundError` before (CHR-16).

## 0.8.2

- Fix: the engine builds without Clippy warnings on current stable Rust for `wasm32-unknown-unknown` (`router.rs`, `graph.rs`), with and without the `perf-route-stream` and `perf-snapshot` features; no behavior change (CHR-21).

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
