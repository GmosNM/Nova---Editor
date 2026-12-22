# Quality gates

This document describes the automated gates, reliability strategy, and manual
sign-off expected before publishing a Nova release.

## Automated test gates

CI (`.github/workflows/ci.yml`) runs on every push, pull request, and manual
dispatch:

1. `cargo check --locked --all-targets`
2. `cargo test --locked -- --test-threads=1`
3. Short soak smoke: `NOVA_SOAK_SECONDS=8 NOVA_SOAK_ITERATIONS=1 cargo test --locked soak_ -- --ignored --nocapture --test-threads=1`
4. `cargo audit` on the locked dependency graph
5. SBOM/inventory validation, release build, startup benchmark, four enforced
   typing/large-file benchmarks (`ten_thousand_line_typing_budget`,
   `split_file_typing_benchmark`, `large_file_typing_and_project_search`,
   `hundred_mb_large_file_typing_budget`), memory/idle checks
   (`ui_memory_profile_benchmark`, `idle_cpu_and_memory_leak_benchmark`), and
   the Git operation latency benchmark; reports are uploaded as
   `performance-benchmarks` artifacts.

A release additionally runs the full test suite, produces signed artifacts and
signed update manifests, verifies signatures, and requires all signing
secrets. See `docs/RELEASE.md`.

## Critical journeys and coverage

Automated tests cover the core model and headless UI behavior for critical
journeys, including:

- Editing, undo/redo, selections, snippets, bracket operations, encodings, and
  line endings.
- File open/save/save-as/reload, autosave, local history/backups, crash
  recovery drafts, read-only files, external changes and deletion.
- Workspace roots, workspace trust gating, workspace tabs, sessions, split
  panes, bookmarks, search, search editor, and symbol index.
- Settings deserialization, migration, validation, import/export, themes,
  keybindings, and command chords.
- Terminal profiles, shell integration markers, environment diagnostics,
  command completion, task detection/matchers, and pinned-ConPTY pseudo
  console handle-leak regression coverage.
- Debug adapter lifecycle, breakpoints, stepping, variables, console, source
  maps, adapter crashes, and test explorer/run/coverage/JUnit parsing.
- AI chat persistence, provider CLI/HTTPS handling, cancellation/timeouts,
  edit application, validation/run workers, and thread storage.
- Extensions: manifest validation, WASM sandbox limits/capabilities, signing
  policy, marketplace catalog/download allowlists, external formatters, and
  theme/language contributions.
- Platform: long-path atomic save, locked destinations, crash reports and
  redaction, diagnostics bundle export, log rotation/redaction, updater
  signing/staging/rollback, CLI/single-instance behavior, portable paths, and
  shell integration helpers.
- Accessibility/i18n: locales, catalog key-parity/duplicate/missing-value
  checks, RTL detection and partial shell/Settings layout mirroring,
  high-contrast palette, reduced-motion behavior, and settings scale/locale
  sanitization.

Terminal auto-runs are **N/A** for 1.0: Nova has no project-file or startup
hook that executes terminal commands on open; terminal sessions are
user-initiated, and project tasks/run configurations are explicit, trust- and
allowlist-gated actions. See
[THREAT_MODEL.md](THREAT_MODEL.md#command-execution-abuse).

Manual OS-integration verification is listed in
[MANUAL_VERIFICATION.md](../MANUAL_VERIFICATION.md). Accessibility manual steps
are in [ACCESSIBILITY.md](ACCESSIBILITY.md). The release checklist is in
[RELEASE.md](RELEASE.md), and the tracked rc/stable sign-off record is
[RC_CHECKLIST.md](RC_CHECKLIST.md). Persisted-format migration details are in
[MIGRATIONS.md](MIGRATIONS.md).

## Performance and memory budgets

- **Startup:** warm start budget is under 750 ms; cold startup target is
  2000 ms. `scripts/benchmark-startup.ps1` launches isolated instances with
  fresh or warm data directories, measures process-to-window,
  process-to-first-frame, and application `first frame ready` elapsed time,
  writes JSON/Markdown reports, and exits non-zero when the warm budget is
  exceeded. CI runs it in the performance job and appends the Markdown table
  to the job summary. Hosted Windows runners only expose OpenGL 1.1, so the
  CI performance job downloads a pinned, SHA-256-verified Mesa3D build and
  copies its x64 `opengl32.dll` and `libgallium_wgl.dll` next to the built
  executable, running the benchmark with `GALLIUM_DRIVER=llvmpipe`; shipped
  release artifacts are unaffected. If Nova exits early, the script reports
  the exit code, startup log tail, and stderr.
- **Typing:** ten-thousand-line, split-pane, 50,000-line large-file, and
  100 MiB large-file-mode typing benchmarks assert a median of at most 8.0 ms
  before passing. The large-file benchmark also asserts project listing ≤ 250 ms
  and cross-project search ≤ 500 ms. Benchmarks are
  `ten_thousand_line_typing_budget`, `split_file_typing_benchmark`,
  `large_file_typing_and_project_search`, and
  `hundred_mb_large_file_typing_budget`; CI runs all four in release mode and
  writes `dist/typing-benchmark.txt`. See [BENCHMARKS.md](../BENCHMARKS.md).
- **Git:** `git_operations_latency_benchmark` (ignored; run in CI's release
  performance job) creates a disposable repository and asserts published
  median budgets: `git status` ≤ 400 ms, unstaged/staged `git diff` ≤ 400 ms
  each, `git add` stage ≤ 250 ms, `git commit` ≤ 300 ms, 100-entry history
  graph ≤ 400 ms, and a full edit → status → diff → stage → commit → history
  cycle ≤ 1500 ms. Results are written to `dist/git-benchmark.txt`.
- **Memory/leaks:** `ui_memory_profile_benchmark` asserts workspace RSS and
  private-byte growth stay within 128 MB over the base process; both growth
  checks use the same 128 MB budget. `idle_cpu_and_memory_leak_benchmark`
  asserts idle process CPU stays at or below 3% and frame work at or below 5%,
  idle handle growth ≤ 16, and the final tab-lifecycle batch's private-byte
  growth ≤ 16 MB and handle growth ≤ 16. CI runs both in release mode and writes
  `dist/memory-benchmark.txt`. Soak tests sample memory after warmup and fail
  on excessive private-byte growth (>256 MB). The terminal soak also asserts
  post-warmup handle growth stays at or below 16; Nova embeds the pinned
  Microsoft Windows Console ConPTY runtime (`packaging/conpty/`) instead of the
  Windows 10 inbox API, whose teardown leaks one Event handle per pseudo
  console.

Run the startup benchmark:

```powershell
cargo build --locked --release
./scripts/benchmark-startup.ps1 `
  -ExePath target/release/Nova.exe `
  -ColdRuns 2 `
  -WarmRuns 5 `
  -OutputJson dist/startup-benchmark.json `
  -OutputMarkdown dist/startup-benchmark.md
```

## Soak tests

Ignored soak tests are configured with `NOVA_SOAK_SECONDS` (default 7200, two
hours) and `NOVA_SOAK_ITERATIONS` (default 1). Use `scripts/run-soak.ps1` to
run release-profile soak tests and restore environment variables afterward:

```powershell
./scripts/run-soak.ps1 -Seconds 7200 -Iterations 1
```

The soak suite exercises:

- `soak_multi_tab_editing_and_full_ui_frames`: twelve tabs, insert/undo/redo,
  split toggling, and full UI frames while tracking peak frame time, private
  memory growth, and handles.
- `soak_terminal_session_spawn_output_resize_and_close`: repeated terminal
  spawn, command output, optional UI frames, close, and session count/memory
  checks.
- `soak_git_status_diff_and_commit_cycles`: local temporary repository diff,
  stage, commit, status, history, and periodic `git gc`.
- `soak_lsp_document_sync_and_restart_cycles`: fixture language server
  connect, edits, periodic restart, re-initialization count, and memory check.
- `soak_ai_session_repeated_provider_turns`: fake AI command provider turns,
  response recording, periodic thread-store save/load, and memory check.

A short smoke (`-Seconds 8 -Iterations 1`) runs in CI. Multi-hour runs are
part of release sign-off on a machine that does not hold the release binary
lock while other Nova instances are running.

## Error-boundary strategy

- **Panic reporting:** `platform::windows::install_panic_reporter` installs a
  panic hook that writes a redacted crash report (with optional minidump when
  enabled), invokes the previous hook, and on the main thread shows an error
  dialog pointing to the crash report path.
- **Background workers:** long-running work (project search, quick open, AI,
  Git, LSP, terminal polling, extensions, updates, diagnostics) runs off the
  UI thread and returns results or errors over channels. Search/quick-open
  jobs wrap worker execution in `catch_unwind`, log the panic, and return
  `"Background worker failed unexpectedly"` instead of unwinding the UI.
- **UI feedback:** subsystem errors are shown in status messages, dialogs,
  Problems/task output, or subsystem panels rather than silently failing.
  Disconnected workers report errors (for example search worker disconnected
  or validation/run worker stopped unexpectedly).
- **Data safety:** save failures keep buffers dirty; external deletion keeps
  the tab open; atomic replace preserves the original file if replacement
  fails.
- **Known limitation:** not every background worker uses `catch_unwind`;
  unexpected panics in other threads are recorded by the panic hook and
  surface as failed/disconnected widget state where the worker owns a channel.
  A subsystem crash should not corrupt unsaved buffers; manual release checks
  include killing/restarting LSP and debug adapters and verifying the editor
  remains usable.

## File-system edge cases

Targeted coverage in `src/platform/fs.rs` and related tests includes:

- **Long paths:** `atomic_replace_file` prefixes absolute drive and UNC paths
  with extended-length prefixes (`\\?\` and `\\?\UNC\`) for the Win32 move
  call; tests verify saves beyond 260 characters.
- **Network/UNC paths:** `wide_api_path` converts `\\server\share\...` to
  `\\?\UNC\server\share\...`; LSP URI normalization strips/handles extended
  prefixes.
- **Locked files:** atomic save writes a temporary sibling file, syncs, and
  uses `MoveFileExW` with replace/write-through; on failure the error is
  returned, the original stays intact, and the temporary file is removed (test
  covers a locked destination).
- **Missing parent/removable drives:** replacing into a missing directory (for
  example a removed drive or deleted folder) returns an error instead of
  creating the parent; the open buffer remains available for save-as or
  recovery.
- **Case-insensitive collisions:** tests confirm Windows case-insensitive path
  aliases resolve to the same canonical file; AI patch application revalidates
  conflicts and new-file collisions before writing.
- **Permissions/read-only:** read-only and write-denied saves report errors
  and keep buffers dirty; autosave preserves recovery drafts.

Manual checks for network shares, removable drives, locked files, and
case-collision behavior are in `MANUAL_VERIFICATION.md`; run them on release
candidates when filesystem-related code changes.

## Settings and format migrations

`CURRENT_SETTINGS_VERSION` is `5`. `settings_migration_handles_every_historical_version`
loops over every historical version (`0..CURRENT_SETTINGS_VERSION`),
deserializes configurations with each `settings_version`, runs `migrate()`,
asserts the version advances to current, verifies legacy normalization
(uppercase language keys, missing defaults from the 0.1-era format,
scale/locale/diagnostic bounds, keybinding trimming/consolidation), and
confirms a second `migrate()` is a no-op. A current-version config with explicit
values is also checked to ensure valid user settings are preserved.

Additional migration tests cover:

- `Keybindings::migrate`: legacy custom overrides are consolidated into named
  fields, custom command/scope ids are trimmed with empty ids dropped, custom
  command bindings and precedence are preserved, and migration is idempotent.
- `.nova-workspace` files: v1 is written; unversioned v0 files load and
  normalize (trim/drop empty folders, canonicalize/dedupe roots); files from a
  future unsupported version are rejected with `InvalidData`.
- Extension manifests and registry state: legacy explicit `apiVersion: 0`
  manifests migrate to API v2, API v1 fixtures remain compatible, snake_case/
  camelCase aliases normalize, invalid/newer versions are rejected, v2
  categories/dependencies/debug-task contributions and `when` clauses are
  validated, broken updates roll back, and minimal legacy `state.json` files
  load with defaults while preserving disabled/configuration/dev-link data.
- Native extension packages are validated in `manifest.rs`, `context.rs`,
  `registry.rs`, `dev.rs`, `js_host.rs`, `js_bridge.rs`, and the editor
  integration tests: `extension.json` API v2 validation, `when` clauses,
  capability enforcement, `@nova/api` CommonJS/ESM behavior, output/status/
  terminal/tree/webview providers, language providers, bundled Rust/Python/
  Markdown examples, `.novaext` extraction, and catalog deployment assets.

See [MIGRATIONS.md](MIGRATIONS.md) for the complete migration contract and
test references.

When changing settings fields:

1. Increment `CURRENT_SETTINGS_VERSION` only for behavior-changing migration.
2. Add migration logic and extend the historical-version test loop.
3. Keep new fields serde-defaulted so older files parse.
4. Add round-trip/validation tests for new fields.
5. Update [MIGRATIONS.md](MIGRATIONS.md) for any user-visible format change.

## Severity-1 release gate

A release must not ship with an open severity-1 issue in these categories:

- Data loss (silent overwrite, corrupted saves, lost unsaved buffers, broken
  recovery/backup integrity).
- Security boundary bypass (workspace trust, command allowlist, extension
  sandbox/signing, update signature/channel/digest, secret redaction).
- Crash on a normal critical journey (startup, open/edit/save, workspace open,
  terminal start, Git status/push, update check, settings save).

Triage any severity-1 finding as release-blocking until fixed with a
regression test or until a documented, reviewed mitigation removes the
severity. Severity-2 issues may ship only with an explicit release-notes
known-issues entry and maintainer approval.

## Release sign-off

Before tagging a release, complete the checklist in [RC_CHECKLIST.md](RC_CHECKLIST.md)
and [RELEASE.md](RELEASE.md), plus:

- All automated CI jobs green on the release commit.
- Manual verification sections relevant to changed subsystems executed and
  recorded.
- Accessibility manual checklist completed.
- Startup/typing benchmark results reviewed against budgets.
- Soak smoke passed; multi-hour soak completed for releases that touch
  threads, terminals, LSP/AI, Git, extensions, or memory-heavy editor code.
- No open severity-1 issues; known issues documented.
- SBOM/inventory diff reviewed when dependencies changed.
