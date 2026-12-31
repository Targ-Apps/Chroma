# Firefox benchmark method

The runner measures the same list operations in Firefox for one or more Chroma packages. It uses Python 3 and its standard library, Firefox, and geckodriver. Each package must contain the generated `chroma.js` and `chroma_bg.wasm` from a web build.

See the [measured results and raw samples](results/README.md) for the exact builds, settings and repeatability limits.

## Reproduce on Windows

Keep the machine, power mode, browser and driver versions, CPU allocation and package build settings fixed. Avoid other CPU-intensive work during a run. Record the source revisions, build commands and hardware alongside the report. Schema version 2 includes the platform, Firefox version, geckodriver version when available, execution order, and SHA-256 hashes of the workload, JavaScript and WebAssembly.

Run the following from the Chroma repository root with paths to your packages and browser. The first command checks the sample order and statistics without starting Firefox.

```powershell
py -3 -B -m unittest discover -s example/bench
py -3 example\bench\firefox.py `
  --pkg .\pkg `
  --compare-pkg C:\path\to\candidate\pkg `
  --geckodriver C:\path\to\geckodriver.exe `
  --firefox C:\path\to\firefox.exe `
  --output .\run-YYYYMMDD-HHMM.json
```

Use a fresh filename for each run. The report contains raw samples and summaries. `--pkg` is the reference package. Omit `--compare-pkg` to measure a single build or repeat it to compare multiple candidates. Candidates are named `candidate`, `candidate2`, and so on in argument order.

The default run uses 24 warmup samples, then 5 batches of 36 measured samples per package. Set `--warmup`, `--batches`, or `--samples` explicitly when changing that protocol, and record the values with the result. Keep the same settings when comparing runs.

## What is measured

Each sample loads a fresh page and Wasm instance. The measurements cover synchronous work after module initialization.

- `create_ms` measures mounting 1,000 keyed rows.
- `update_100_ms` averages 20 passes, each updating every tenth label.
- `reverse_ms` measures reversing the rows. A separate check verifies node identity.
- `remove_ms` measures clearing the rows.
- `wasm_growth_bytes` records the change in the Wasm memory buffer size from before row creation through removal.

Timing excludes browser startup, page navigation, network transfer, module initialization, layout and paint after the synchronous call. The memory measurement excludes the JavaScript heap and cannot establish peak or retained memory. These results apply only to the listed operations and row count.

## Order and summaries

Two packages alternate which runs first. With more packages, the runner rotates the starting position and reverses alternate rounds. The order starts again at the first measured round after warmup. All packages use a single Firefox session. For three packages, choose a multiple of six samples per batch to distribute each position evenly.

For each metric, `median` is the median of the chronological batch medians. `cv_percent` is their sample standard deviation divided by their mean, expressed as a percentage. A zero mean gives `null`. We use this coefficient of variation to evaluate CHR-6's 10% repeatability threshold. Retain every measured sample and disclose any metric at or above the threshold. A low coefficient measures consistency within a run. It does not establish a statistically significant difference between builds.

Report every measured metric, its dispersion, the run configuration, and the workload limits. Treat a comparison as evidence about these builds and these operations only. Do not turn the measurements into a framework ranking or a claim about unmeasured workloads.
