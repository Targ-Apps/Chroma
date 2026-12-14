# @chroma/router

API router plugin for Chroma: HTTP-like route handlers (GET, POST, PUT, DELETE, CUSTOM) that run in the browser and answer local `fetch` calls, so you can simulate endpoints without a backend.

Chroma is a fine-grained reactive web framework whose engine runs on Rust and WebAssembly. Not to be confused with the screen router (`createRouter` in the WASM engine), which maps URLs to screens.

## Install

Copy the plugin into your app's `plugins/` folder and list it in `chroma.json`. See [Plugins](https://docs.targapps.xyz/docs/chroma/guides/plugins).

## Usage

```js
// src/api.chr
import { createRouter } from "@chroma/router";

const router = createRouter();
router.registerRoute("/api/users/:id", {
  GET: (req) => ({ status: 200, body: { id: req.params.id } }),
});
router.hijackFetch();

const res = await fetch("/api/users/7");
```

The manifest `api/routes-manifest.json` is generated for you: the `chroma-router` build plugin of the CLI scans `api/` on
`chroma dev` (again every time you add, rename or edit a handler) and on `chroma build`, records a hash per handler and warns
when a file does not export a function named after an HTTP method. There is nothing to run by hand.

Handlers can be `.chr` or `.js` modules and answer the same way. `api/users/[id]/GET.chr` maps to `/api/users/:id`; a plain
`api/users/[id].chr` serves every method it exports. The compiler turns `.chr` handlers into the module URL listed in the
manifest.

## Tests

```bash
chroma test        # from this folder: 17 tests in headless Firefox, no Node
```

Handlers receive `{ method, url, path, params, query, body, customOperation }`. `CUSTOM` handlers also get the operation name as second argument. Unmatched paths return 404; unsupported methods return 405.

## Local simulation and server APIs

`@chroma/router` intercepts registered routes in the browser. It does not run
handlers on Chroma Server or Olimpo, and `chroma dev` or `preview` may return
405 for API requests that reach the server. Use this plugin for browser-local
mock behavior. Use a server-side service when an endpoint
must execute on the server or be available to other clients. An `/api/*`
request that misses every registered local route is forwarded to native `fetch`
and logs a warning to the console.

In static apps, import `@chroma/router` before the first request. Browsers with
Resource Timing support report same-origin API fetches after they reach the
network, even without `bootstrapRouter`. No request URL or query is logged.
Without resource observation the warning requires active fetch interception.

## Documentation

[Routing](https://docs.targapps.xyz/docs/chroma/guides/routing) · [Plugins](https://docs.targapps.xyz/docs/chroma/guides/plugins)

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md).

## License

GPL-3.0-or-later. Copyright (C) 2026 Targ Apps. See [LICENSE](LICENSE).
