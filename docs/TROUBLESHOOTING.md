# Troubleshooting

This guide covers common Nova problems. Before reporting a bug, collect the
version (`Nova.exe --version`), Windows version, artifact type (MSI, portable
ZIP, update package, or source build), steps to reproduce, and a redacted
diagnostics bundle (`Nova.exe --export-diagnostics <path>` or Settings >
Diagnostics > **Copy diagnostics**).

## First checks

- Confirm you are running Windows 10/11 x64 and have a working OpenGL driver.
  Release builds also need the Microsoft Visual C++ Redistributable (x64).
- Check `<data dir>\logs\nova.log` (JSON lines; rotated as `nova.log.1`, etc.)
  for subsystem errors. Logs are redacted but review them before sharing.
- Inspect `<data dir>\crashes\` for local crash reports if Nova crashed. Crash
  upload is disabled unless you opt in with an HTTPS endpoint.
- Verify the data directory you expect: default `%APPDATA%\Nova`; portable
  `<exe dir>\NovaData` when `Nova.portable`/`--portable` is used; or the path
  passed with `--data-dir` / `NOVA_DATA_DIR`. Run `Nova --new-instance --data-dir <path>`
  to isolate a fresh profile without touching your normal settings.

## Nova does not start or the window is blank

- **OpenGL:** update the graphics driver or try a machine with hardware OpenGL.
  Remote desktop sessions can restrict OpenGL; test locally.
- **Locked binary during source builds:** a running `target\release\Nova.exe`
  locks the executable. Close Nova before rebuilding release, or use debug
  builds/tests while it is open.
- **Corrupt or incompatible config:** rename `config.json` to
  `config.json.bak` in the data directory and relaunch. Nova creates defaults
  and runs migrations on load; keep the backup for diagnosis.
- **Portable folder read-only:** portable mode falls back to the normal
  per-user data directory when `NovaData` cannot be created. Move the folder
  somewhere writable or remove `Nova.portable`.
- **Invalid CLI arguments:** run `Nova.exe --help`; errors print usage and exit
  with code 2. From PowerShell, launch GUI-subsystem builds with redirected
  streams or `Start-Process` if you need to capture CLI output.

## Second launch opens the wrong window or nothing happens

By default Nova runs single-instance and forwards files/arguments to the
existing window over a named pipe scoped to the data directory.

- Use `--new-instance` to start a separate process.
- Use `--new-window`/`-n` to open targets in a new window of the running
  instance.
- If forwarding fails, Nova logs a warning and starts normally; check logs for
  `single-instance` messages. Different data directories intentionally use
  separate instance pipes.

## A workspace opens in restricted mode / tasks, debug, or AI are blocked

This is expected for untrusted workspaces. Approve the **Workspace trust**
prompt after reviewing the project. Restricted mode blocks project tasks,
run configurations, AI commands/edits, debug adapter installation/launches,
and extensions requesting workspace/process/network capabilities. Trust is
stored per canonical root; revoke it from the workspace UI if needed.

For tasks after trust:

- `tasks.allowed_commands` restricts task programs/command lines. An empty
  allowlist allows all commands after trust, which is intentional but
  permissive. Add patterns such as `["cargo", "python*"]` for unfamiliar
  projects.
- Attach/privileged debug configurations always require additional
  confirmation.

## Language server features are missing

1. Click the **LSP status** control at the bottom left to see server state and
   setup guidance.
2. Confirm the server executable is on `PATH` (or configured through the
   server-specific settings) and starts from a normal terminal.
3. Restart the server from the LSP status panel or reload the workspace.
4. Check `<data dir>\logs\nova.log` for spawn/initialize errors.
5. Verify `lsp.server_settings` is valid JSON and that per-language
   `diagnostics` / `formatter` overrides in Settings > Languages are not set to
   `none`.
6. Open **Settings > Languages** to confirm the file extension resolves to the
   expected language/formatter route.

## Git commands fail

- Ensure `git.exe` is on `PATH` (`git --version` in a terminal).
- Push failures usually come from missing upstream configuration or
  credentials. Configure Git credentials/credential manager separately; Nova
  does not store remote credentials.
- Nova asks for confirmation before pushing. If a repository operation is
  rejected, inspect the Git output/status panel and run the same command in a
  terminal to compare environment/credential behavior.

## Terminal problems

- Use **Terminal: Environment Diagnostics** from the command palette. It
  reports executable resolution, working directory, shell integration, profile
  environment keys, PATH availability, remote/WSL filesystem warnings, and live
  session state.
- **Shell not found:** verify the configured shell exists (for example
  `pwsh.exe`, `powershell.exe`, `cmd.exe`, `bash.exe`, `wsl.exe`) and is on
  `PATH`, or use a custom command in Settings > Terminal.
- **Profile environment looks wrong:** `${workspaceFolder}`,
  `${workspaceRoot}`, `%VAR%`, and `${env:VAR}` are expanded when the profile
  is used. Check profile definitions in Settings > Terminal.
- **Wrong keys or focus:** terminal input captures printable keys, navigation,
  function keys, Tab completion, Ctrl+C/Ctrl+V, and search; Esc dismisses
  terminal search/overlays. If a dialog is open, close it with Esc first.
- **WSL paths:** verify the WSL mount root and that `wsl.exe` is available.
  Remote/WSL profiles are marked in the UI.
- **Terminal sessions never auto-run commands on open:** this is by design in
  1.0. Start tasks/run configurations explicitly after granting trust.

## Tasks or problem matching do not behave as expected

- Open the Task Center to inspect raw output, history, and parsed problems.
- Confirm `problem_matcher` matches a supported parser (Rust, Python/ESLint,
  Java/Maven/Gradle, CMake, TypeScript/tsc, MSBuild, Go, GCC/C/C++). An empty
  matcher enables generic parsing heuristics.
- Check `${workspaceFolder}`, `${file}`, `${fileBasename}`, `${fileDirname}`,
  `${input:name}`, and `${env:VAR}` variables and task `cwd`/`env`.
- Confirm the workspace is trusted and the command is allowed by
  `tasks.allowed_commands`.
- Background tasks and task status badges appear in the Task Center and status
  area; completion is announced through the live region when enabled.

## Debugging does not start

- Run **Debug: Toggle debug sidebar** and use **Refresh adapters** to discover
  installed adapters. Missing adapters show an install prompt with a command
  you can copy or run yourself.
- Verify the selected launch configuration's adapter id and `program`/`module`
  paths. For Rust, build the binary first; the built-in configuration points at
  `target/debug/<name>`.
- Check that workspace trust is granted and that attach/privileged
  configurations were confirmed.
- Inspect adapter logs in the Debug sidebar and `<data dir>\logs\nova.log`.
  Source-map path mappings can be configured on launch configurations for
  translated outputs.
- Breakpoints persist in `.nova/breakpoints.json`; corrupted workspace state
  can be diagnosed by comparing that file with the Debug sidebar list.

## Test Explorer misses tests or coverage

- Ensure the relevant toolchain is installed (`cargo`, `python`/`pytest`,
  Node test runner, `go`, or `dotnet`) and available on `PATH`.
- For custom suites, check `test_suites` in `.nova/settings.json`; quote paths
  containing spaces and use `cwd` correctly.
- For Cargo coverage, install `cargo llvm-cov`; for custom coverage, configure
  `coverage_command`/`coverage_args` to emit LCOV or Go coverprofile output.
- Use rerun failed and inspect captured output/diffs in the Test Explorer.

## AI chat does not start or edits are rejected

- Confirm the selected provider CLI is installed, the command path in Settings
  > AI is correct, and you have signed in using the CLI itself (for GitHub
  Copilot CLI or Qoder CLI).
- Nova does not store API keys. For OpenAI-compatible/local endpoints, verify
  endpoint/model settings and local server availability; credentials come from
  the provider environment as documented in Settings.
- AI commands/edits require workspace trust. For rejected/conflicting patches,
  close stale dialogs, reload the changed files, and retry so Nova can
  revalidate disk contents.
- Check workspace AI overrides/excluded paths if a workspace behaves
  differently from user settings.

## Extensions fail to install, load, or run

- Review the Extensions > Developer logs and `<data dir>\extensions\logs\`.
- **Untrusted signer:** sign packages with a trusted key
  (`Nova extension keygen`, `Nova extension sign`) and trust the public key in
  Extensions > Security, or install with the unsigned policy explicitly
  enabled.
- **Validation errors:** run `Nova extension verify <dir>` and check the
  manifest against [EXTENSION_API.md](EXTENSION_API.md). Packages must contain
  `extension.json`; `apiVersion` must be supported (`1` or `2`);
  `workspaceWrite` requires `workspaceRead`; `network` requires a non-empty
  host allowlist; LSP/external formatter contributions require `process`.
- **Extension inactive:** confirm it is enabled, the workspace is trusted for
  privileged capabilities, and the manifest has at least one contribution or
  valid WASM/JavaScript entry point. JavaScript entry points run in Nova's
  Node.js extension host on command dispatch or matching activation events
  (`*`, `onStartupFinished`, `workspaceContains:`, `onLanguage:`); extensions
  declaring `workspaceRead`, `workspaceWrite`, `process`, or `network` require a
  trusted workspace.
- **JavaScript extension does not start:** install Node.js LTS and make sure
  `node` is on `PATH`, set `NOVA_NODE` to the Node executable, or use a
  release build (portable ZIP includes `node\node.exe`; standalone and
  `NovaSetup.exe` contain an embedded Node.js runtime extracted on first use;
  Nova also checks `resources\node\node.exe`, `runtime\node\node.exe`, and
  standard Windows install locations). Check the extension log for "Node.js
  was not found" or extraction errors. Entry points must exist inside the
  package; ES module entry points need Node.js 22.15+. Import the API with
  `require('@nova/api')` or `import '@nova/api'`. Native modules (`*.node`)
  load from the extension's `node_modules` via `NODE_PATH`/`--allow-addons`
  when built for the active Node.js ABI. The Node.js host is separate from the
  WASM sandbox and is intended for trusted extensions; see
  [EXTENSION_API.md](EXTENSION_API.md#javascript-extension-host-novaapi).
- **Webview, tree, task, or debug extension UI missing:** confirm the
  extension activated, the workspace is trusted for `process`-backed actions,
  and the provider was registered with the Nova `@nova/api` methods. WSL/SSH
  workspaces expose remote metadata over the local host with `nova-remote://`
  URI mapping; there is no remote agent host yet.
- **Marketplace download fails:** remote catalog search/download requires
  outbound HTTPS, `curl` on `PATH`, and access to the configured GitHub Pages
  catalog and GitHub Releases hosts. Check that the catalog's SHA256 checksum
  matches the `.novaext` asset and disk space is available.
- **External formatter does nothing:** verify the workspace is trusted, the
  extension is enabled with `process`, the language route allows formatting,
  and the configured formatter command is installed.
- **WASM command fails:** traps, out-of-fuel, memory limits, capability
  denials, and timeouts are reported as errors without crashing Nova. Check the
  extension log for the specific limit or denied host call.

## Updates fail or an update rolled back

- Automatic checks run at startup and every 6 hours by default and can be
  disabled in Settings > Updates. Trigger a manual check in Settings > Release
  or use
  `Nova update check <manifest-url> --trusted-keys <file> --channel stable|beta`
  for a custom signed manifest.
- By default Nova uses GitHub Releases (`GmosNM/Nova---Editor`). Check that
  `api.github.com` and `github.com` are reachable, the release has a matching
  `Nova-<version>-x64.exe` and `SHA256SUMS.txt`, and the selected channel
  matches the release type (stable prefers stable releases and falls back to
  prereleases only while no stable release exists; beta accepts both). If the
  public GitHub API is unavailable or rate-limited (HTTP 403), Nova
  automatically retries through the public `releases.atom` feed and direct
  release asset URLs; check the updater log line for both errors if it still
  fails.
- Verify a custom manifest URL is HTTPS, the channel matches, the version is
  newer, and the trusted public key matches the manifest signer. Wrong channel,
  tampered package digest, wrong size, or untrusted keys are rejected before
  staging.
- A staged build that fails its startup health check triggers automatic
  rollback to the previous executable. Check logs around `updater` and the
  crash directory, then verify the release artifact/signature.
- If manual recovery is needed, reinstall the previous signed installer or
  replace the executable from a verified portable ZIP while Nova is closed;
  preserve `config.json`/`session.json` for reference.

## Custom setup or uninstaller issues

- **Uninstall feedback could not be submitted:** the build was made without
  `NOVA_UNINSTALL_FEEDBACK_URL`, the relay is unreachable, or the relay's
  GitHub token lacks Issues write access. Uninstall continues regardless; see
  `services/uninstall-feedback/README.md`.
- **Uninstall cannot remove `Nova.exe`:** close all running Nova windows and
  click **Retry**. The uninstaller keeps its registry metadata until the
  executable is removed so a retry can finish cleanup.
- **`Nova.exe` / `nova` not found in a terminal after setup:** open a new
  terminal so it inherits the updated user environment, or confirm the install
  folder is present in your user `Path`. Setup writes `NOVA_HOME`,
  `NOVA_DATA_DIR`, optional `NOVA_WORKSPACE`, and any extra `KEY=VALUE` lines
  to your user environment.
- **Right-click "Open with Nova" missing:** rerun `NovaSetup.exe` with the
  context-menu option enabled, or run `Nova.exe --register-shell`.
- Corporate proxies/firewalls may block `curl` HTTPS requests; configure the
  system proxy/environment so `curl` can reach the update host.

## Shell integration or file associations are missing

- Run `Nova.exe --register-shell` for per-user associations and **Open with
  Nova**; remove with `Nova.exe --unregister-shell`.
- MSI installs register per-user or per-machine integration during setup; if
  another application owns an association, Windows may prompt you to choose a
  default app.
- Portable mode does not register associations automatically.
- Jump list recent files depend on Windows taskbar integration and the
  `Gmos.Nova.Editor` AUMID from the installer/shell registration.

## Display, scaling, RTL, and input issues

- Adjust UI scale (75–200%) and editor font size in Settings. Reset
  `config.json` if an imported setting is extreme; migrations sanitize legacy
  out-of-range values on load.
- Enable **High contrast** or a color-blind diagnostic palette if diagnostic
  colors are hard to distinguish; enable **Reduce motion** to disable smooth
  scrolling/caret/blink animations.
- Under Arabic and other RTL locales, the main shell and Settings navigation
  mirror, but the editor, terminal output, extension webviews/preview, Explorer rows,
  and most dialogs stay left-to-right because egui 0.38 does not shape
  bidirectional text. This is a known 1.0 limitation documented in
  [ACCESSIBILITY.md](ACCESSIBILITY.md).
- If keyboard shortcuts conflict or do nothing, open Settings > Keybindings to
  review conflict warnings, scopes, and reset options.

## Performance and large files

- Files above `large_file_mode_mb` (default 64 MB) use large-file mode to keep
  typing responsive and disable expensive features. Increase the threshold only
  if you need those features on a large file.
- Startup and typing budgets are tracked in [BENCHMARKS.md](../BENCHMARKS.md).
  First launch after an update or with a cold disk cache is slower; compare
  with the benchmark scripts in [QUALITY_GATES.md](QUALITY_GATES.md).
- If indexing/search/Git/LSP feels busy, check status messages and close
  unused large workspaces/terminals. Background work runs off the UI thread;
  subsystem failures should degrade gracefully rather than hang the editor.
- Memory growth over long sessions can be measured with the ignored soak
  tests (`scripts/run-soak.ps1`); include results in release reports.

## Recovering unsaved work

- After an abnormal exit, reopen Nova and review the recovery draft prompt;
  recovery drafts require explicit review and saving.
- Autosave preserves recovery drafts when external disk contents do not match
  the last loaded/saved state; it will not silently overwrite external edits.
- Local history/backups (`backups/` in the data directory) can restore
  previous saved versions with a diff view when enabled.
- If a save fails due to a locked file, missing drive, read-only file, or
  permissions, the buffer stays dirty. Resolve the filesystem issue and retry
  or use Save As.

## Reporting a problem

Open a GitHub issue using the bug or crash report template and include:

- Nova version/artifact, Windows version, repro steps
- Redacted logs and diagnostics bundle path/content
- Workspace trust state, extensions involved, LSP/Git/AI CLI versions
- Expected vs actual behavior and any workaround tried

For security vulnerabilities, follow [SECURITY.md](../SECURITY.md) instead of
opening a public issue.
