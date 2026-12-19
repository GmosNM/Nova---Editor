# Performance measurements

Measured on Windows x64 with an Intel Core i5-9400F (6 logical processors), using an optimized local build. These are exploratory measurements, not guaranteed performance targets.

| Workflow | Input | Result |
| --- | --- | --- |
| Startup | Process launch to first window handle, isolated app data; three runs | 454 ms first run; 44–45 ms subsequent runs |
| Project search | Missing query across 2,001 generated files, including one 1.8 MB Rust file | 40 ms warm cache (13 ms listing + 27 ms scan); 252 ms recorded on a cold run |
| Typing budget | Ten individual edit-and-render frames in a 50,000-line, 1.8 MB Rust file | 0.2 ms median; 0.3 ms maximum |
| Typing budget | Thirty edit-and-render frames in a 10,000-line, 360 KB Rust file | 0.44 ms median; 0.74 ms maximum (~2,287 fps equivalent) |
| Large-file mode | Thirty edit-and-render frames in a 100 MiB, 2,912,711-line Rust file | 0.19 ms median; 0.25 ms maximum (~5,385 fps equivalent); first edit 247 ms |

Large-file mode virtualizes layout (identity row mapping without a full wrapped-line allocation), skips syntax highlighting and folding, and disables current-scope/sticky-scope work. The first edit in a very large buffer still spends ~247 ms capturing the initial full undo snapshot; later keystrokes in the same undo group are sub-millisecond. Very large buffers retain only one full snapshot to keep history memory bounded. Startup measures window creation, not the time to finish every background task. Search runs on a worker, so the UI is not blocked by the scan.

Reproduce the measurements with:

```powershell
cargo test --release --offline large_file_typing_and_project_search -- --ignored --nocapture
cargo test --release --offline ten_thousand_line_typing_budget -- --ignored --nocapture
cargo test --release --offline hundred_mb_large_file_typing_budget -- --ignored --nocapture
```

The project-search benchmark generates and removes its own temporary project; the 100 MiB benchmark builds its buffer in memory and does not write to disk. Results vary with disk cache, CPU load, and graphics configuration.
