# Performance measurements

Measured on Windows x64 with an Intel Core i5-9400F (6 logical processors), using an optimized local build. These are exploratory measurements, not guaranteed performance targets.

| Workflow | Input | Result |
| --- | --- | --- |
| Startup | Process launch to first window handle, isolated app data; three runs | 454 ms first run; 44–45 ms subsequent runs |
| Project search | Missing query across 2,001 generated files, including one 1.8 MB Rust file | 252 ms |
| Typing | Ten individual edit-and-render frames in a 50,000-line, 1.8 MB Rust file | 1,692 ms median; 1,832 ms maximum |

Startup measures window creation, not the time to finish every background task. The typing result is a significant large-file performance limitation: syntax highlighting and folding are recalculated for the whole document after edits. Search runs on a worker, so the UI is not blocked by the scan.

Reproduce the search and typing measurements with:

```powershell
cargo test --release --offline large_file_typing_and_project_search -- --ignored --nocapture
```

The benchmark generates and removes its own temporary project. Results vary with disk cache, CPU load, and graphics configuration.
