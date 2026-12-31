# Chroma

Chroma is a fine-grained reactive web framework whose engine runs on Rust and WebAssembly.

Each component runs once. Reactive expressions stay bound to the exact DOM node they update. There is no virtual DOM and no diffing. Chroma renders in the browser or Chroma Desktop. Server-side rendering (SSR) is unavailable.

## Install

```bash
sh <(curl https://docs.targapps.xyz/sh)
```

```powershell
irm https://docs.targapps.xyz/ps | iex
```

Confirm with `chroma --version`. What each command needs (nothing beyond the CLI: no Node.js, no npm) and other install options: [Getting started](https://docs.targapps.xyz/docs/chroma/getting-started#prerequisites).

For an offline Windows installation, verify the ZIP against its accompanying `SHA256SUMS`, extract it and run `.\chroma.ps1 install` in that folder. The package includes the runtime for static builds. To leave your user PATH unchanged, run `.\chroma.ps1 install --no-path` and use the printed path to `chroma.cmd`. The optional linter and Desktop are separate.

## Usage

```bash
chroma new my-app
cd my-app
chroma validate
chroma dev        # serves the app; reload the page on source changes
chroma build      # production bundle (Chroma compiler built into the CLI; no Node.js, no npm)
```

```js
// src/App.chr
import { hookState, e } from "../pkg/chroma.js";

export function App() {
  const [count, setCount] = hookState(0);
  return e("button", { onClick: () => setCount(count() + 1) }, "Count: ", count);
}
```

## Documentation

- [Getting started](https://docs.targapps.xyz/docs/chroma/getting-started)
- [Concepts](https://docs.targapps.xyz/docs/chroma/concepts/reactivity)
- [Reference](https://docs.targapps.xyz/docs/chroma/reference/api)
- [Examples](https://docs.targapps.xyz/docs/chroma/examples)

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md).

## License

GPL-3.0-or-later. Copyright (C) 2026 Targ Apps. See [LICENSE](LICENSE).
