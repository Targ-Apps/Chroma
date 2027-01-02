# @chroma/fs

Configuration-driven file storage for Chroma apps: IndexedDB in the browser, the native filesystem inside Chroma Desktop or Tauri, and a remote document store (Targ-Reptor). Plain JavaScript: no build step, no npm.

Chroma is a fine-grained reactive web framework whose engine runs on Rust and WebAssembly.

## Install

Install the Chroma environment from a full Chroma workspace checkout with
`chroma install`, then create an app. The CLI copies the runtime plugins named
in the selected template's `chroma.json` into the new app; the standard template
includes `chroma-fs`:

```bash
chroma new my-app --template standard
cd my-app
chroma fs init     # creates chroma-fs.json (run inside the app)
```

`chroma install` installs the Chroma environment and its available plugins; it
does not accept a plugin name. For an existing app, add `"chroma-fs"` to the
`plugins` array in `chroma.json`, run `chroma recreate` to copy missing runtime
plugin files from the installed environment, then run `chroma fs init`.
`chroma fs link` was removed; Chroma apps do not use npm to link plugins.

## Usage

```json
{ "storage": { "backend": "indexeddb", "indexedDb": { "dbName": "chroma-fs", "storeName": "files" } } }
```

```js
// Example module under src/ (the import path is relative to this file)
import { createChromaFs } from "../plugins/chroma-fs/index.js";

const fs = await createChromaFs({ configPath: "./chroma-fs.json" });
await fs.writeFile("notes/todo.txt", "buy milk");
console.log(await fs.readText("notes/todo.txt"));
```

The filesystem backend needs Chroma Desktop (postMessage bridge) or a Tauri host with `@tauri-apps/plugin-fs`; otherwise it throws.

### Remote backend (experimental in 1.x)

Files stored as JSON documents in a [Targ-Reptor](https://docs.targapps.xyz/docs/chroma-fs/backends) v2 database:

```json
{ "storage": { "backend": "remote", "remote": { "baseUrl": "https://reptor.example.com", "tenant": "acme", "db": "app-files", "namespace": "my-app" } } }
```

```js
const fs = await createChromaFs({ configPath: "./chroma-fs.json", remote: { apiKey: await askForTheKey() } });
```

**Never put an administration key in a browser app** (anything the page can read, the visitor can read): use a key limited to
the tenant. The key is not accepted inside `chroma-fs.json`, it is refused over plain `http:` to another machine, and it never
appears in an error message. Reptor must list your page's origin in `TARG_REPTOR_CORS_ORIGINS`.

## Tests

```bash
chroma test     # from this folder
```

## Documentation

[Plugins](https://docs.targapps.xyz/docs/chroma/guides/plugins) · [chroma.json reference](https://docs.targapps.xyz/docs/chroma/reference/chroma-json) · [Glossary](https://docs.targapps.xyz/docs/chroma/about/glossary)

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md).

## License

GPL-3.0-or-later. Copyright (C) 2026 Targ Apps. See [LICENSE](LICENSE).
