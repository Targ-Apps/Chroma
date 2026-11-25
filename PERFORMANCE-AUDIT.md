# Windows CLI and experimental runtime audit

The PowerShell launcher is stored as UTF-8 with BOM for Windows PowerShell 5.1. build.ps1 builds offline with an existing Windows Rust/WASM toolchain and local engine; it does not install tools. VERSION, Cargo.toml and Cargo.lock are synchronized at 0.6.1 as required by CONTRIBUTING.

Runtime graph/DOM experiments are feature-gated. perf-route-stream matches borrowed path segments. perf-active guards binding reentry without holding a RefCell borrow across JS calls. Neither new feature is enabled by default. Experimental browser measurements used perf-deps + perf-dom + perf-probe as their baseline; they are not measurements of an unmodified default build.

Saved validation: 26 native and 63 WASM tests, plus six balanced browser timing rounds with fresh instances. Route matching improved static/parameter cases 27.33%/10.66%, but narrow updates regressed 8.97% (16.30% with all options). Package size: route 122797 bytes, baseline 123455. WASM linear memory is not total browser RAM.

Do not enable perf-active by default: a bounded callback cycle left an attribute stale until the next update. It is not a convergence/disposal algorithm. Existing lifecycle retention also remains: manual removals retained callbacks and repeated list clears retained detached bindings. These are documented pending fixes, not claimed solved by this branch.

No compiled WASM package or engine executable is committed. Publication rechecks syntax/version/source identity; earlier suites are reused because runtime source bytes match the tested copy.
