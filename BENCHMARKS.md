# Performance measurements

Measured on Windows x64 with an Intel Core i5-9400F (6 logical processors),
using an optimized local build. Results vary with disk cache, CPU load, and
graphics configuration; the startup budgets below are enforced by tooling.

## Startup budgets and CI tracking

- **Warm start budget:** under 750 ms (process launch to first frame ready).
- **Cold start target:** 2000 ms on the reference machine, tracked in CI.

`scripts/benchmark-startup.ps1` launches isolated Nova instances with
`--new-instance --data-dir <temp>` and measures process-to-window,
process-to-first-frame, and the application's logged `first frame ready`
elapsed time. Cold runs use fresh temporary data directories; warm runs use a
shared temporary data directory after a warmup launch.

```powershell
cargo build --locked --release
./scripts/benchmark-startup.ps1 `
  -ExePath target/release/Nova.exe `
  -ColdRuns 2 `
  -WarmRuns 5 `
  -OutputJson dist/startup-benchmark.json `
  -OutputMarkdown dist/startup-benchmark.md
```

The script exits non-zero when the warm budget is exceeded unless
`-ReportOnly` is passed. CI runs it in the performance job and appends the
Markdown report to the workflow step summary alongside the JSON artifact.
Because hosted Windows runners only expose OpenGL 1.1, the CI job places a
pinned, SHA-256-verified Mesa3D x64 `opengl32.dll` and `libgallium_wgl.dll`
beside the built executable and runs the benchmark with
`GALLIUM_DRIVER=llvmpipe` (software rendering); release artifacts are not
modified. Local validation of the script with one cold run and warm runs
showed cold process-to-first-frame around 255 ms, warm process-to-first-frame
around 234 ms, and logged application first-frame time around 197 ms.

## Recorded measurements

| Workflow | Input | Result |
| --- | --- | --- |
| Startup | Process launch to first window handle, isolated app data; three runs | 454 ms first run; 44–45 ms subsequent runs |
| Startup (scripted) | Process launch to first frame ready, isolated app data | ~255 ms cold; ~234 ms warm (logged app first frame ~197 ms) |
| Project search | Missing query across 2,001 generated files, including one 1.8 MB Rust file | 40 ms warm cache (13 ms listing + 27 ms scan); 252 ms recorded on a cold run |
| Typing budget | Ten individual edit-and-render frames in a 50,000-line, 1.8 MB Rust file | 0.2 ms median; 0.3 ms maximum |
| Typing budget | Thirty edit-and-render frames in a 10,000-line, 360 KB Rust file | 0.44 ms median; 0.74 ms maximum (~2,287 fps equivalent) |
| Large-file mode | Thirty edit-and-render frames in a 100 MiB, 2,912,711-line Rust file | 0.19 ms median; 0.25 ms maximum (~5,385 fps equivalent); first edit 247 ms |
| Git operations | Disposable 200-line repository; 12 measured warm cycles (2 warmup) of status, unstaged/staged diff, stage, commit, and 100-entry history | Local suite-build run: status 232.8 ms, diff 262.6 ms, stage 33.2 ms, commit 62.4 ms, history 33.1 ms, full cycle 887.2 ms median; all within published targets (status ≤ 400 ms, diff ≤ 400 ms, stage ≤ 250 ms, commit ≤ 300 ms, history ≤ 400 ms, cycle ≤ 1500 ms) |

Large-file mode virtualizes layout (identity row mapping without a full wrapped-line allocation), skips syntax highlighting and folding, and disables current-scope/sticky-scope work. The first edit in a very large buffer still spends ~247 ms capturing the initial full undo snapshot; later keystrokes in the same undo group are sub-millisecond. Very large buffers retain only one full snapshot to keep history memory bounded. Startup measures window creation, not the time to finish every background task. Search runs on a worker, so the UI is not blocked by the scan.

Reproduce the measurements with:

```powershell
cargo test --release --offline large_file_typing_and_project_search -- --ignored --nocapture
cargo test --release --offline ten_thousand_line_typing_budget -- --ignored --nocapture
cargo test --release --offline split_file_typing_benchmark -- --ignored --nocapture
cargo test --release --offline hundred_mb_large_file_typing_budget -- --ignored --nocapture
cargo test --release --offline ui_memory_profile_benchmark -- --ignored --nocapture
cargo test --release --offline idle_cpu_and_memory_leak_benchmark -- --ignored --nocapture
cargo test --release --offline git_operations_latency_benchmark -- --ignored --nocapture
```

All four typing/large-file benchmarks assert a median of at most 8.0 ms
(`TYPING_MEDIAN_BUDGET_MS`) and print `BENCH` timing lines; the large-file
benchmark also asserts project listing ≤ 250 ms and project search ≤ 500 ms.
CI's
performance job runs them in release mode and uploads
`dist/typing-benchmark.txt`. The Git benchmark is enforced by assertions against
the published targets above and prints `BENCH git_*_median_ms` /
`git_*_max_ms` metrics; CI's performance job runs it in release mode and
uploads `dist/git-benchmark.txt`.
The project-search benchmark generates and removes its own temporary project;
the 100 MiB benchmark builds its buffer in memory and does not write to disk.
Results vary with disk cache, CPU load, and graphics configuration.

## Memory, leaks, and soak

- `ui_memory_profile_benchmark`: prints base/app/UI/workspace RSS and private
  memory plus glyph-atlas and galley counts, and asserts workspace growth stays
  within 128 MB RSS and private memory over the base process.
- `idle_cpu_and_memory_leak_benchmark`: measures idle CPU/frame work and runs
  repeated tab-lifecycle batches checking RSS, private bytes, and handle
  counts; it asserts idle CPU stays at or below 3%, frame work at or below 5%,
  idle handle growth is at most 16, and the final batch's private-byte growth is
  at most 16 MB with handle growth at most 16. CI runs both memory/idle
  benchmarks in release mode and uploads `dist/memory-benchmark.txt`.
- `soak_` tests (ignored; run with `scripts/run-soak.ps1 -Seconds 7200`):
  multi-tab editing/full UI frames, terminal spawn/output/close, Git
  diff/stage/commit cycles, LSP edit/restart cycles, and AI provider turns.
  Each samples private-byte growth after warmup and fails on excessive growth
  (>256 MB default) while printing peak frame time, sessions, commits,
  restarts, messages, and handles. The terminal soak also asserts post-warmup
  handle growth at most 16 using the embedded pinned ConPTY runtime.

Run the soak smoke with:

```powershell
./scripts/run-soak.ps1 -Seconds 8 -Iterations 1
```

See [docs/QUALITY_GATES.md](docs/QUALITY_GATES.md) for budgets, error-boundary
behavior, and release sign-off details.
