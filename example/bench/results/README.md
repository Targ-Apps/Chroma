# Keyed rows in Firefox on December 31, 2026

We measured three Chroma builds in two independent Firefox sessions on one Windows machine. The table gives the median of five batch medians in milliseconds, followed by the coefficient of variation of those five medians. The last column gives the coefficient of variation over all ten batch medians. Each percentage uses the sample standard deviation divided by the mean.

| Build | Operation | [Session A](2026-12-31-a.json) | [Session B](2026-12-31-b.json) | Ten batches |
|---|---|---:|---:|---:|
| Reference | Create 1,000 rows | 61.78 (2.23%) | 64.22 (6.24%) | 4.96% |
| Reference | Update 100 labels | 1.3585 (1.39%) | 1.4760 (6.52%) | 5.76% |
| Reference | Reverse 1,000 rows | 36.67 (0.98%) | 38.75 (5.99%) | 5.15% |
| Reference | Remove all rows | 1.00 (2.45%) | 0.98 (9.72%) | 6.98% |
| Focus | Create 1,000 rows | 62.52 (1.64%) | 66.47 (8.55%) | 7.76% |
| Focus | Update 100 labels | 1.3525 (0.92%) | 1.4360 (5.09%) | 5.06% |
| Focus | Reverse 1,000 rows | 37.21 (1.97%) | 39.23 (3.57%) | 3.75% |
| Focus | Remove all rows | 1.04 (4.86%) | 1.02 (4.08%) | 4.23% |
| Map | Create 1,000 rows | 61.47 (2.24%) | 65.22 (3.30%) | 3.62% |
| Map | Update 100 labels | 1.3360 (2.48%) | 1.4125 (5.52%) | 5.87% |
| Map | Reverse 1,000 rows | 10.46 (3.00%) | 11.31 (9.06%) | 8.68% |
| Map | Remove all rows | 0.96 (3.40%) | 1.02 (**10.97%**) | 9.45% |

All three builds grew the Wasm linear memory buffer by 196,608 bytes in both sessions (0% variation). This excludes the JavaScript heap, peak memory use and memory retained after collection. Timing covers synchronous operations and excludes layout and paint that occur later.

The reference met the 10% repeatability target for every metric in both sessions. The map build reversed the list faster in both sessions. Its removal time exceeded the variation target in session B, so the removal comparison is inconclusive. The focus build took slightly longer to create, reverse and clear rows in both sessions. These figures cannot rule out small regressions. This workload uses labels and does not measure restoring focus on an active input. We did not measure any other frameworks.

## Packages and environment

Both alternatives start from the same reference. They were built separately.

- `reference` uses [ed62769](https://github.com/Targ-Apps/Chroma/commit/ed62769bddda1d6438a6781fc4073ca21094cb03).
- `candidate` uses the [focus restoration change](https://github.com/Targ-Apps/Chroma/commit/5e4ae0c39d4270079d17fa3808a268ef3a5fa6b3).
- `candidate2` uses the [map lookup change](https://github.com/Targ-Apps/Chroma/commit/24248b1538779422f75c9b3ec76686cb50fe7cd4).

We used Firefox 162.0.2 headless, geckodriver 0.37.1, Rust 1.95.0 and wasm-bindgen CLI 0.2.126. We used one logical processor and low priority for the runner. We lowered the priority of Firefox child processes during the run. Background load and scheduling can affect these times. The web packages are unoptimized development builds. For each source revision, use a separate checkout and target directory with the `wasm32-unknown-unknown` target installed. The following commands generate a new package in that checkout.

```powershell
$env:CARGO_PROFILE_DEV_DEBUG = '0'
$env:CARGO_INCREMENTAL = '0'
$env:CARGO_BUILD_JOBS = '1'
$env:CARGO_TARGET_DIR = Join-Path $PWD 'target'
cargo rustc --locked --lib --target wasm32-unknown-unknown -- "--remap-path-prefix=$PWD=."
wasm-bindgen --target web --out-dir target/bench-pkg target/wasm32-unknown-unknown/debug/chroma.wasm
```

From the checkout with the [benchmark runner](../README.md), pass the packages in the order above. Each session uses 24 warmups followed by five batches of 36 samples per package. The six possible package orders occur equally often in each batch. Start the second session with a new output file.

```powershell
py -3 -B example/bench/firefox.py `
  --pkg ../reference/target/bench-pkg `
  --compare-pkg ../focus/target/bench-pkg `
  --compare-pkg ../map/target/bench-pkg `
  --geckodriver C:/path/to/geckodriver.exe --firefox C:/path/to/firefox.exe `
  --warmup 24 --batches 5 --samples 36 --output session-a.json
```

The runner checks node identity after each reversal. The two JSON files include the workload and package hashes, the order cycle and every measured sample. Run `python -B -m unittest discover -s example/bench` to recompute the summaries.

## Earlier pilot

The [two-build pilot](2026-12-31-pilot.json) used schema 1, 25 warmups and five batches of 21 samples. In this file only, `candidate` refers to the map build. Removal varied by 14.58% for the reference and 15.05% for the map build. Reference updates varied by 10.07% and map reversals by 10.35%. We kept that run separate because its sampling protocol differs. The later sessions balanced three packages and increased the number of samples per batch.
