# Architecture notes

Nova is a single Windows x64 Rust binary crate (`Nova`) built on `eframe`/
`egui` 0.38. This document maps the source tree, runtime architecture, data
formats, security boundaries, and test/release infrastructure.

## Binary and process lifecycle

`src/main.rs` parses command-line modes before starting the GUI:

- `--apply-update <command>` / `--rollback-update <command>` invoke the updater
  helper and exit; `Nova update <keygen|sign|verify|check> ...` provides the
  update CLI.
- `Nova extension ...` routes to the extension developer CLI and exits.
- Ordinary launches parse files/folders/workspace targets (`path[:line[:col]]`,
  `--goto`, `--new-window`, `--new-instance`, `--portable`, `--data-dir`) and
  immediate actions (`--help`, `--version`, `--export-diagnostics`,
  `--register-shell`, `--unregister-shell`).
- Data paths are configured once (`platform::paths`): custom flag/env,
  portable `NovaData`, or `%APPDATA%\Nova`.
- Logging and crash reporting initialize from the data directory; shell
  integration sets the AUMID; single-instance forwarding claims/forwards over
  a data-directory-scoped named pipe unless `--new-instance`/`--new-window`.
- The updater checks restart/rollback health state, refreshes PATH from the
  registry, and starts `app::run`.

`app::run` loads and migrates `config.json`, initializes log rotation and crash
settings, prepares initial editor/workspace state from CLI targets or session
restore, loads extension theme contributions, creates the EFrame viewport with
the embedded icon (`branding.rs`, `build.rs` + `packaging/Nova.rc`), applies
theme/zoom/locale (`i18n::configure`), and enters `EditorApp`'s update loop.

## Module map

| Area | Modules | Responsibilities |
| --- | --- | --- |
| Entry/integration | `main.rs`, `branding.rs`, `platform/` | CLI, single instance, paths, Windows APIs, logging, crash, diagnostics, updater, shell integration, atomic filesystem, environment PATH |
| GUI shell | `app/mod.rs`, `application.rs`, `layout.rs`, `view.rs`, `ui_helpers.rs`, `render_helpers.rs`, `input*.rs` | App state, egui layout, custom painting, input, keybindings/chords, focus/accessibility/live region, RTL shell helpers |
| Editing/files | `app/editing*.rs`, `files.rs`, `split.rs`, `tab_actions.rs`, `snippets.rs`, `text_helpers.rs`, `tabs.rs`, `platform/fs.rs` | Tabs/splits/groups, editing, undo, multi-cursor, snippets, encodings, atomic saves, autosave, backups, recovery, session persistence |
| Search/navigation | `search.rs`, `app/workspace_search.rs`, `replace_in_files.rs`, `pickers.rs`, `outline.rs`, `app/workspace_ui.rs`, `workspace/` | Workspace model/roots/trust, ignore-aware file indexing, search, symbol index, filters, templates, `.nova-workspace` and `.nova/settings.json` |
| Language intelligence | `lsp/`, `syntax.rs`, `language.rs`, `app/lsp_*.rs` | JSON-RPC LSP client/lifecycle/diagnostics/workspaces; extension-contributed TextMate grammars, language profiles, and LSP server metadata |
| Git | `git/`, `app/git*.rs` | Repository inspection, diffs, history, branches, remotes, auth helpers, conflicts, stash, worktrees, submodules, LFS, tags, oplog |
| Terminal/tasks | `terminal/`, `tasks/`, `app/terminal_*.rs`, `app/task_*.rs` | ConPTY sessions, emulator/rendering/input/completion/links/shell integration; task detection, variables, run/process control, matchers, Task Center |
| Debug/testing | `debug/`, `testing/`, `app/debug_ui.rs`, `app/test_ui.rs` | DAP client/sessions/breakpoints/launch configs; test discovery/runner/parser/coverage/JUnit/Test Explorer |
| AI | `ai/`, `app/ai*.rs` | Provider CLI/HTTP integration, context/index, patch validation/application, threads, safety/redaction, review UI |
| Extensions | `extensions/`, `app/extensions_ui.rs`, `app/extensions_controllers_ui.rs`, `examples/extensions/` | Native `extension.json` manifest validation/migration, WASM sandbox (`wasmi`), capabilities, signatures/trust, registry, Nova catalog/`.novaext` downloads, Node.js host and `@nova/api` runtime, webviews/providers/bridge surfaces, dev scaffold/hot reload, external formatters |
| Settings | `settings/` | Typed user/workspace/session/AI/terminal/task/theme/update config, keybindings/scopes, migration, validation |
| Localization/accessibility | `i18n.rs`, `app/ui_helpers.rs`, `docs/ACCESSIBILITY.md` | Built-in locale catalogs, overlay JSON, RTL detection/helpers, focus rings, AccessKit roles/labels, live announcements |

`src/app/*_tests.rs` and `src/app/tests.rs` contain headless egui (`Context::run_ui`)
tests for UI/state flows; domain tests live beside their modules. Release and
platform behavior tests live in `src/app/release.rs` and
`src/platform/*` tests.

## Runtime model and safety

- **UI thread:** egui immediate-mode rendering and `EditorApp` state. Custom
  controls paint directly and publish AccessKit roles/labels; status events
  update a polite live region.
- **Background work:** project search/quick-open, Git, LSP I/O, terminal
  polling, AI requests/validation, extensions/marketplace downloads, update
  checks/staging, diagnostics export, and crash upload use worker threads and
  channels. Search/quick-open wrap worker execution in `catch_unwind`; panics
  are recorded by the global panic hook and surfaced as widget/disconnected-job
  errors rather than unwinding the UI.
- **Buffers and disk:** `Document` keeps lines, selection/cursors, undo
  snapshots, encoding, line ending, and modification state. Saves use atomic
  replacement (`platform/fs.rs`: temp sibling + sync + Win32 replace with
  extended-length/UNC paths). Autosave compares on-disk state against the last
  loaded/saved snapshot; mismatch preserves recovery drafts and requires
  explicit user action. External deletion keeps tabs open.
- **Persistence:** user `config.json` is versioned (`CURRENT_SETTINGS_VERSION`,
  migrated in `EditorConfig::migrate` and written back on load when changed).
  `session.json` restores tabs/workspaces/splits/terminal metadata with
  `session.lock` detecting unclean shutdown. Workspace `.nova-workspace` files
  are versioned (`WORKSPACE_FILE_VERSION`); workspace overrides are layered
  user < root `.nova/settings.json` < workspace-file settings < overrides.
- **Lexical/rendering:** syntax highlighting uses extension-contributed
  TextMate grammars (Nova ships no built-in parsers or language profiles; the
  bundled first-party extensions provide them), and line-based rendering is
  virtualized for large files (`large_file_mode_mb`) and capped where needed.
  Markdown preview is provided by the bundled `nova.markdown-preview`
  extension through the JavaScript host and webview panels, using a bounded
  safe HTML subset renderer with interactive tabs, inputs, and actions;
  terminal parsing handles bounded escape/alternate-screen state.

## Security architecture

- **Workspace trust** (`settings/session.rs`, `app/workspace_ui.rs`) starts
  restricted and gates tasks, run configurations, AI commands/edits, debug
  adapter install/start, and privileged extension capabilities. Trust is
  stored per canonical root and revocable.
- **Command execution** (`tasks/`, `settings/tasks.rs`) allows an optional
  `allowed_commands` wildcard allowlist matched against program/path/stem or
  full command line. Confirmations gate Git push, debug attach, and privileged
  launches. Terminal auto-run has no hook in 1.0 (N/A).
- **Extensions** (`extensions/manifest.rs`, `sandbox.rs`, `signature.rs`,
  `registry.rs`, `marketplace.rs`, `catalog.rs`): declarative packages plus
  optional WASM modules executed in a fresh `wasmi` instance per invocation
  with fuel/memory/I/O/timeout limits; capability checks
  (`ui`, `workspaceRead`, `workspaceWrite`, `network`, `process`); workspace-
  confined paths; host allowlists; Ed25519 package signatures and trust
  policy; bounded `.novaext` ZIP extraction with traversal/CRC/limit checks.
- **Updater** (`platform/updater.rs`): HTTPS-only Ed25519-signed manifests,
  channel/version/size/SHA-256 verification, staging with previous executable
  retained, startup health check via helper mode and automatic rollback.
- **Logging/diagnostics/crash** (`platform/logging.rs`, `crash.rs`,
  `diagnostics.rs`): JSON-line structured logs, rotation, redaction of tokens,
  auth headers, URL credentials/query secrets, private keys, and sensitive
  fields; local crash reports with optional minidump, opt-in HTTPS upload,
  redacted diagnostics ZIP export.
- **Filesystem** (`platform/fs.rs`, `app/files.rs`): long/UNC path handling,
  atomic replacement, missing-parent/locked-file error preservation, recovery,
  workspace confinement for extension/AI patch writes.

See [SECURITY.md](../SECURITY.md) and [THREAT_MODEL.md](THREAT_MODEL.md) for the
authoritative threat model and secure defaults.

## Extension host contract

Manifest API version `2` (`EXTENSION_API_VERSION = 2`;
`SUPPORTED_EXTENSION_API_VERSIONS = [1, 2]`) defines declarative contributions
(commands, keybindings, menus, status bar, configuration schema, languages,
grammars, LSP servers, WASM/external formatters, linters, themes, icon themes,
snippets, workspace templates, debug adapters, task providers), a WASM guest ABI
(`memory`, `nova_alloc`, `nova_run`, `nova_format`, `nova_lint`; host imports
`nova_log`, `nova_fs_read`, `nova_fs_list`, `nova_fs_write`, `nova_http_get`),
and JavaScript extension entry points executed by the Node.js extension host.
The public `@nova/api` package lives in `src/extensions/js_runtime/` (written to
`<data dir>/extensions/js_runtime/` at runtime) and exposes commands, window and
webview/tree providers, workspace APIs/events, language providers, terminals,
output channels, status bar, tasks, debug configuration providers, and env
metadata over JSON-RPC. Registry state (`disabled`, `configuration`, `dev_links`)
persists under `<data dir>/extensions`. Details are in
[EXTENSION_API.md](EXTENSION_API.md).

## Compatibility and migrations

See [MIGRATIONS.md](MIGRATIONS.md). Current versions:

- Settings: `CURRENT_SETTINGS_VERSION = 5` (0.1-era defaults and uppercase
  language keys, v4 UI/diagnostic sanitization, v5 legacy keybinding
  consolidation and trimming).
- Workspace file: `WORKSPACE_FILE_VERSION = 1`; unversioned v0 files migrate
  on load, future versions are rejected with a clear error.
- Extension API: v2 (`EXTENSION_API_VERSION = 2`, accepts API v1 and v2);
  legacy explicit apiVersion 0 migrates to 2 and snake_case aliases normalize,
  while unknown/later API versions are rejected. v2 adds categories,
  dependencies, `debugAdapters`/`taskProviders`, and validated/evaluated `when`
  clauses.
- Extension registry state: per-field serde defaults preserve old minimal
  `state.json` files and unknown extra fields are ignored.

## Build, test, and release infrastructure

- `build.rs` compiles `packaging/Nova.rc` with Windows SDK `rc.exe` to embed
  `packaging/logo.ico`; `branding.rs` extracts the largest PNG for the window
  icon and paints the logo in-shell.
- Tests: 600+ automated tests across modules, headless egui UI tests, ignored
  soak/benchmark suites (`soak_*`, typing/memory budgets) configured via
  `NOVA_SOAK_SECONDS`/`NOVA_SOAK_ITERATIONS`.
- CI (`.github/workflows/ci.yml`): locked all-target check, serial test run,
  short soak smoke, `cargo audit`, SBOM validation, release build, startup
  benchmark with budget enforcement, and typing benchmarks.
- Release (`.github/workflows/release.yml`): tag/manual metadata validation
  against `Cargo.toml`, required signing secrets check, locked build with
  remapped paths, Authenticode signing/verification, portable ZIP/standalone
  package/MSI builds, SBOM/inventory, signed update manifest/trusted keys,
  SHA256SUMS, build provenance attestation, optional GitHub release, and
  always-cleanup of temporary signing material.
- Packaging/scripts: `packaging/wix/Nova.wxs`, `packaging/portable/README.txt`,
  and `scripts/*.ps1` (installer, portable, sign, update manifest, SBOM,
  checksums, soak, startup benchmark). See [RELEASE.md](RELEASE.md) and
  [QUALITY_GATES.md](QUALITY_GATES.md).

## Known 1.0 boundaries

- Windows x64 only; single-instance forwarding is per data directory.
- RTL is partial shell/Settings mirroring with no bidi shaping in egui.
- Extension host supports native `extension.json` packages, declarative
  contributions, WASM ABI v1, and an isolated Node.js process host per
  JavaScript entry point using `@nova/api` (activation events, commands,
  dialogs, workspace/editor APIs, decorations, file watchers, diagnostics,
  language providers, webview panels/view providers, tree providers, output
  channels, terminals, dynamic task providers, and debug configuration
  providers). Bundled Node.js (`node\node.exe`), an embedded compressed payload
  in standalone/installer executables extracted under the data directory,
  `NODE_PATH`, and
  `--allow-addons` support native extension modules; WSL/SSH metadata and
  `nova-remote://` URI mapping run over the local host rather than a remote
  agent. Extension manifests and `when` clauses are evaluated against live
  editor/workspace context; see [EXTENSION_API.md](EXTENSION_API.md).
- Extension network sandbox currently allows plain HTTP to allowlisted hosts
  (prefer HTTPS hosts in manifests); HTTPS host support is noted as a known
  limitation in the threat model.
- Not every background worker uses `catch_unwind`; panics are recorded and
  surfaces fail gracefully as documented in [QUALITY_GATES.md](QUALITY_GATES.md).
- Community beta/rc soak, clean-VM install/upgrade/uninstall checks, updater
  rollback on a real machine, and Windows Narrator/NVDA sign-off remain manual
  release-candidate tasks tracked in [RC_CHECKLIST.md](RC_CHECKLIST.md).
