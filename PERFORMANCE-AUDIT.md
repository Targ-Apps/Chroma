# Runtime performance

Measured on 2027-01-02 with `bench/` (headless Firefox, best of 3 rounds): engine 0.9.1 against 0.10.0.

| Case | 0.9.1 | 0.10.0 |
|---|---:|---:|
| Create 1000 rows | 7.10 ms | 4.44 ms |
| Create 1000 rows, keyed | 8.46 ms | 4.74 ms |
| Append 1 to 1000, keyed | 0.80 ms | 0.22 ms |
| Remove 1 of 1000, keyed | 0.76 ms | 0.18 ms |
| Swap 2 of 1000, keyed | 2.72 ms | 0.24 ms |
| Shuffle 1000, keyed | 3.90 ms | 1.44 ms |
| Select among 1000 rows | 3.08 ms | 0.36 ms |
| Clear 1000 rows | 0.42 ms | 0.38 ms |
| Select after 20 list changes | 27.16 ms | 0.08 ms |
| Write after 300 redraws of a page | 17.38 ms | 0.02 ms |
| 10,000 text updates | 11.96 ms | 6.16 ms |
| Runs for one write through 4 memos | 4 | 1 |

`chroma_bg.wasm` stays at 111 KB. Times depend on the machine: compare two engines on the same one.

```bash
node bench/run.mjs                          # the engine in pkg/
node bench/run.mjs --compare <other pkg>    # against another build
```

## What changed

- **Ownership** (`graph.rs`, `signals.rs`). Each binding owns what it creates while it runs. A new run, a removed `For` item or an abandoned route ends all of it. Until 0.9.1 nothing was ever released: the two "after" rows above show what that cost in a page that had been used for a while.
- **Updates without repeats.** A write marks its readers, and each one runs once, after the memos it depends on. Memos are computed when they are read.
- **Less DOM work.** Text goes from JavaScript to the DOM without a copy in Rust, lists are mounted in one fragment, and a keyed list moves only the items outside the longest run already in order.

## Experiments that are gone

The features `perf-active`, `perf-route-stream`, `perf-deps`, `perf-dom` and `perf-snapshot` were removed: what they tried is now how the engine works, and `perf-active` could leave an attribute out of date. Only `perf-probe` remains. It exports `perfRuntimeCounts()`, the signals and bindings in use, to look for leaks.

## Limits

- Without `key`, `For` draws the whole list again on every change.
- `Show` mounts both branches at the start, also the one that is hidden.
