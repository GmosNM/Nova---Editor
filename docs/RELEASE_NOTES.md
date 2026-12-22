# Nova release notes

This file is the maintained draft/source for the 1.0.0 release candidate and
stable notes. The release workflow writes `dist/RELEASE_NOTES.md` from the
`notes` input (or a default line) and publishes it with the GitHub release; copy
the relevant section below into the workflow dispatch `notes` field or upload
these notes when publishing. Do not claim artifact/soak/sign-off completion in
a published release until the items in [RC_CHECKLIST.md](RC_CHECKLIST.md) are
recorded as complete.

## 1.0.0-rc.9 (unsigned prerelease)

Unsigned prerelease published 2026-12-22 from commit
`289b46f5e193866f7fc5740621ad6c731578e1a4` (`v1.0.0-rc.9`) on `main`. Assets
are checksum-verified only; no Authenticode signatures, MSI packages, or signed
update manifests are included until release signing secrets are configured.

### Changes since 1.0.0-rc.8

#### Zero-setup Node.js runtime packaging

- Release packaging scripts (`build-portable.ps1`, `build-setup.ps1`,
  `build-installer.ps1`) now resolve Node.js automatically (`NOVA_NODE` or
  `node` on `PATH`), with `-NodePath <node.exe>` for explicit overrides.
- Portable ZIPs and MSI installers include `node\node.exe`; the standalone
  update package and `NovaSetup.exe` carry a compressed, SHA-256-verified
  Node.js payload. Standalone/installed executables extract it on first use to
  `<data dir>\runtime\node\<digest>\node.exe`, replacing stale per-version
  runtime directories.
- Installed custom-setup `Nova.exe` keeps the embedded payload so later
  standalone updates carry the matching Node.js runtime without a stale
  adjacent copy.
- A fresh-profile regression test verifies all bundled first-party extensions
  seed enabled offline with language metadata and grammars for Rust, Python,
  Web, systems, and scripting languages.
- Managed LSP setup remains explicit and trust-gated; extension-declared
  install/update commands still require the relevant toolchain, `npm`, or `pip`
  on the machine.

Local verification: `cargo check --locked --all-targets` succeeded; full locked
suite 678 passed, 0 failed, 13 ignored (203.14 s on the rc.9 version bump);
`cargo build --locked --release` succeeds and the binary reports
`Nova 1.0.0-rc.9`; SBOM/dependency export completed with 397 components; 7
release assets uploaded and verified against `SHA256SUMS.txt` and GitHub
digests. Embedded Node.js payloads decompressed to the exact 99,943,752-byte
runtime, and the packaged standalone executable with Node.js removed from
`PATH` passed the Markdown Preview extension CLI test. Push CI and signed
release workflow results for the version-bump commit are tracked in
[RC_CHECKLIST.md](RC_CHECKLIST.md); the signed workflow fails closed while
signing secrets remain unset.

## 1.0.0-rc.8 (unsigned prerelease)

Unsigned prerelease published 2026-12-22 from commit
`065d94c40c37db7d7afa61f53d279bd9080b61c6` (`v1.0.0-rc.8`) on `main`. Assets
are checksum-verified only; no Authenticode signatures, MSI packages, or signed
update manifests are included until release signing secrets are configured.

### Changes since 1.0.0-rc.7

- Nova now uses its own extension API end to end: packages declare native
  `extension.json` manifests (API v2), JavaScript entry points import
  `@nova/api` (CommonJS or ESM, version 2.0.0), and packages publish as
  `.novaext` archives with `extension.json` at the root.
- Third-party marketplace sources, manifest import, examples, and docs were
  removed; the Marketplace tab now uses only the Nova catalog hosted on GitHub
  Pages and GitHub Releases.
- Language support is now fully extension-driven: built-in language profiles,
  built-in Tree-sitter parser integration, and built-in LSP server maps were
  removed. Bundled `nova-rust`, `nova-python`, `nova-web`, `nova-systems`, and
  `nova-scripting` packages contribute language metadata, TextMate grammars,
  and LSP launch/install declarations through the native API.
- Markdown Preview was refined with Preview/Outline/Source tabs, heading
  filtering and outline navigation, task-list checkboxes that edit the source,
  aligned tables, fenced-code language labels, refresh, and document stats;
  webviews gained an interactive HTML contract (`data-nova-message`, tabs and
  panels, named inputs/checkboxes, toolbars, jump-to-tab/scroll actions, and
  disabled states) with `webview/receiveMessage` and
  `webviewView/receiveMessage` delivery through `@nova/api` event emitters.
- Imported VS Code theme JSON supports JSONC comments and `include`
  inheritance; installed color/icon themes are searchable in Settings, and
  downloaded extension review windows stay visible independently of the
  Extensions window.
- Official catalog packages are Ed25519-signed and verified with the official
  trusted signer key; signed packages show the trusted signer and tampered or
  malformed signatures are rejected. When an active file's language has no
  enabled extension, Nova checks disabled installed extensions first, then the
  catalog, and offers Enable/Download/Search marketplace suggestions.
- Third-party developers can publish signed extensions through GitHub pull
  requests under `community-extensions/`; CI preserves developer signatures,
  labels entries **Community**, never signs them with the official key, and
  requires users to trust the developer signer key explicitly. The catalog
  site and submission guide are live at
  <https://gmosnm.github.io/Nova---Editor/>.

Local verification: `cargo check --locked --all-targets` succeeded; full locked
suite 674 passed, 0 failed, 13 ignored (203.12 s on the rc.8 version bump);
`cargo build --locked --release` succeeds and the binary reports
`Nova 1.0.0-rc.8`; 7 release assets uploaded and verified against
`SHA256SUMS.txt` and GitHub digests. Push CI and signed release workflow
results for the version-bump commit are tracked in
[RC_CHECKLIST.md](RC_CHECKLIST.md); the signed workflow fails closed while
signing secrets remain unset.

## 1.0.0-rc.7 (unsigned prerelease)

Unsigned prerelease published 2026-12-22 from commit
`ad6804e40bc9376ce30cd6c0739f96d2582c10e5` (`v1.0.0-rc.7`) on `main`. Assets
are checksum-verified only; no Authenticode signatures, MSI packages, or signed
update manifests are included until release signing secrets are configured.

### Changes since 1.0.0-rc.6

- Installed extension icon themes (`contributes.iconThemes`) now
  render packaged SVG/PNG icon assets and icon fonts in the explorer, with
  qualified `publisher.extension:theme` selection under Settings > UI & icons >
  File icons > Icon theme and preview before saving.
- Supported theme mappings include `iconDefinitions`, file/folder/root/expanded
  defaults, extension/name/language/folder maps, SVG rasterization and PNG
  decoding, ttf/otf icon fonts with characters/colors/size percentages,
  canonical package-root path validation, and bounded theme/asset/font/cache
  limits.
- Note: installing an icon theme extension does not auto-select it; choose a
  valid theme and click Save. A selected theme whose extension package lacks
  referenced assets renders no custom icons.

Local verification: `cargo check --locked --all-targets` clean; full locked
suite 662 tests: 649 passed, 0 failed, 13 ignored (126.03 s on the rc.7 version
bump); `cargo build --locked --release` succeeds and the binary reports
`Nova 1.0.0-rc.7`; 7 release assets uploaded and verified against
`SHA256SUMS.txt` and GitHub digests. Push CI and signed release workflow
results for the version-bump commit are tracked in
[RC_CHECKLIST.md](RC_CHECKLIST.md); the signed workflow fails closed while
signing secrets remain unset.

## 1.0.0-rc.6 (unsigned prerelease)

Unsigned prerelease published 2026-12-21 from commit
`8ed504539416ae1d391ef9e7030e4c9601db1a53` (`v1.0.0-rc.6`) on `main`. Assets
are checksum-verified only; no Authenticode signatures, MSI packages, or signed
update manifests are included until release signing secrets are configured.

### Changes since 1.0.0-rc.5

#### Navigation and workspace intelligence (1.1.0 scope)

- Workspace index cache persisted on disk as content-stamped JSON (atomic
  write/rename) with invalidation, explicit reindex/clear-cache controls, and
  worker-thread refresh with cancellation.
- Incremental index extended to references, diagnostics, and richer symbol
  metadata; new Index status window shows index health, per-root stats, cache
  hits, active-file symbols/references/diagnostics, and reference search.
- Call hierarchy and type hierarchy panels.
- Per-root `.nova/settings.json` settings overlays, per-root trust
  approval/revocation, multi-root index behavior, and 100k-file
  navigation/cache-invalidation tests and latency budgets.

#### Language intelligence completion (1.2.0 scope)

- Managed LSP install/update flow with explicit per-language approval, PATH
  detection, terminal execution, offline fallback messaging, server lifecycle
  UI/logs, restart, crash recovery, and workspace-folder negotiation.
- Inlay hints, selection ranges, call/type hierarchy, request tracing,
  progress reporting, timeouts, and cancellation controls.
- Advanced code actions/refactors (organize imports, fix-all, source actions,
  extract/rename, format range/selection) with stale-aware preview-before-apply.
- Diagnostics triage with severity/source filters, ignore rules, related
  information, multiline spans, quick-fix menu, and problem navigation.
- First-class language profiles and tests for Rust, Python,
  TypeScript/JavaScript, Go, C/C++, C#, Java, JSON, YAML, TOML, Markdown,
  HTML/CSS, SQL, Bash, and PowerShell.

#### Extension ecosystem and customization (1.3.0 scope)

- Extension API v2 with API v1 compatibility, `when` expression parsing and
  evaluation for menus/keybindings, categories/dependencies, and
  debug adapter/task-provider contributions; native manifests declare these v2
  fields and express capabilities explicitly.
- Marketplace polish: category filters, update detection/actions, dependency
  and capability review, signature/trust review, offline folder install, and
  broken-update rollback with diagnostic logs.
- Extension CLI `validate`/`test` harness with sandbox performance/fuel limits,
  runaway-loop rejection, hook timing/fuel/log output, plus existing hot reload
  and log views.
- Live icon editor with preview and `nova-icons/v1` JSON import/export
  alongside the live theme editor (`nova-theme/v1`).

#### Installer and remaining scope

- Refined `NovaSetup.exe` with a modern card-based UI and a staged install
  progress bar (validation, executable copy, folders, shell integration,
  shortcuts, update preference, environment, uninstaller registration, finish);
  the uninstaller UI was modernized to match.
- Localization/RTL remains intentionally partial and documented in
  [ACCESSIBILITY.md](ACCESSIBILITY.md): built-in catalogs still cover the
  Settings shell, LSP document-feature controls, accessibility/release
  controls, and selected commands, while remaining chrome/dialogs and new
  panels/installer surfaces fall back to English/LTR; epaint/egui 0.38 does not
  shape bidirectional text.
- All external 1.0 release gates (signing secrets, tagged signed workflow, clean
  VM matrix, long soak, community soak/triage, final sign-offs) remain pending
  in [RC_CHECKLIST.md](RC_CHECKLIST.md).

Local verification: `cargo check --locked --all-targets` clean; full locked
suite 654 tests: 641 passed, 0 failed, 13 ignored (113.99 s on the rc.6 version
bump); `cargo build --locked --release` succeeds and the binary reports
`Nova 1.0.0-rc.6`; 7 release assets uploaded and verified against
`SHA256SUMS.txt` and GitHub digests. Push CI and signed release workflow
results for the version-bump commit are tracked in
[RC_CHECKLIST.md](RC_CHECKLIST.md); the signed workflow fails closed while
signing secrets remain unset.

## 1.0.0-rc.5 (unsigned prerelease)

Unsigned prerelease published 2026-12-21 from commit
`a51d7606bee944ce98a607782438c2b0d9553f6c` (`v1.0.0-rc.5`). Assets are
checksum-verified only; no Authenticode signatures, MSI packages, or signed
update manifests are included until release signing secrets are configured.

### Changes since 1.0.0-rc.4

- Polished development update mode with branch and specific-commit targeting:
  select a local branch, enter a ref, or click a commit from the check results;
  clean tracked trees are switched/fast-forwarded or detached safely, remote
  branches create local tracking branches, and dirty trees are refused.
- Streamed Cargo build progress and a redacted build log with step labels and a
  **Cancel build** action that terminates the running process tree.
- Added optional **Run cargo check before building** and **Run cargo test before
  staging** gates before the release build and staging steps.
- Added **Restore previous build** to stage the previous development executable
  through the existing restart, health-check, and rollback backup pipeline.
- Expanded automated coverage for branch/commit selection, cancellation,
  previous-build restoration, and the development-mode settings UI, and updated
  README, roadmap, and rc checklist documentation.

Local verification: release binary reports `Nova 1.0.0-rc.5`; full suite passed
(`625 passed, 0 failed, 13 ignored`); 7 release assets uploaded and verified
against `SHA256SUMS.txt` and GitHub digests. Push CI and signed release workflow
results for the version-bump commit are tracked in
[RC_CHECKLIST.md](RC_CHECKLIST.md); the signed workflow fails closed while
signing secrets remain unset.

## 1.0.0-rc.4 (unsigned prerelease)

Unsigned prerelease published 2026-12-21 from commit
`625a90088c8c8215574ec8c38163ce771af36777` (`v1.0.0-rc.4`). Assets are
checksum-verified only; no Authenticode signatures, MSI packages, or signed
update manifests are included until release signing secrets are configured.

### Changes since 1.0.0-rc.3

- Added the `development` update channel under Settings > Diagnostics & updates
  with **Check commits** and **Add commits & build** controls. Development mode
  reads a local Nova source checkout, lists upstream commits, fast-forwards a
  clean tracked worktree, builds `Nova.exe` with `cargo build --locked
  --release`, and stages it through the existing restart, health-check, and
  rollback update flow without downloading a release artifact.
- Added LSP document-feature UI: semantic tokens, code lenses, folding ranges,
  and document links with settings, commands, rendering, actions, language
  status counts, and fixture tests.
- Expanded localization coverage for Settings/LSP document-feature strings and
  added catalog parity/duplicate/empty-value/fallback tests.
- Enforced typing/large-file benchmark budgets, added memory/idle benchmark
  assertions and CI steps, and fixed idle repaint and language-status viewport
  clipping issues found in CI.
- Expanded the post-1.0 roadmap in [ROADMAP.md](ROADMAP.md) through 1.0.x
  development-mode polish, workspace navigation, language intelligence,
  extensions, remote development, cross-platform ports, and team workflows.

Local verification: release binary reports `Nova 1.0.0-rc.4`; full suite passed
(`622 passed, 0 failed, 13 ignored`); 7 release assets uploaded and verified
against `SHA256SUMS.txt` and GitHub digests. Push CI and signed release workflow
results for the version-bump commit are tracked in
[RC_CHECKLIST.md](RC_CHECKLIST.md); the signed workflow fails closed while
signing secrets remain unset.

## 1.0.0-rc / 1.0.0 (draft)

Nova 1.0 is the stable Windows x64 release line. This candidate is in feature
freeze: remaining work is release-blocker fixes, migration verification,
documentation, clean-machine checks, signed artifact publication, soak/triage,
and final sign-off.

### Highlights

- Native Windows code editor built with Rust and `eframe`/`egui`, distributed
  as a custom `NovaSetup.exe` installer/uninstaller, per-user and per-machine
  MSI installers, a portable ZIP (`NovaData` beside the executable), and a
  standalone executable/update package (Authenticode-signed in signed release
  builds; unsigned rc prereleases are checksum-verified only). Setup uses a
  modern card-based UI with a staged progress bar and configures install/data/
  workspace folders, `NOVA_HOME`/`NOVA_DATA_DIR`/`NOVA_WORKSPACE` and extra
  user environment variables, PATH, right-click "Open with Nova" for all files
  and folders, file associations, shortcuts, and automatic updates; the
  custom uninstaller asks why Nova is being removed and submits feedback to
  the GitHub issue tracker through the optional feedback relay.
- Multi-root workspaces with saved `.nova-workspace` files, workspace trust
  (restricted by default), layered workspace settings, workspace switcher
  tabs, pinning, templates, and health checks.
- Fast editing with tabs/groups/splits, multi-cursor, undo/redo history,
  snippets, line/case/whitespace tools, syntax highlighting and Markdown preview
  (since moved to extension-contributed TextMate grammars and the bundled
  Markdown Preview extension), large-file mode, atomic saves, external-change
  detection, local history/backups, encoding/line-ending handling, and crash
  recovery.
- Language intelligence through external LSP servers, including concurrent
  multi-server support per language: completion, hover, signature help,
  diagnostics, code actions/quick fixes, rename preview, references,
  definitions, formatting, document/workspace symbols, semantic tokens, code
  lenses, folding ranges, and document links, with clickable diagnostics in
  the terminal and optional AI fix proposals.
- Search and navigation: Quick Open (lines/symbols/workspace symbols), Find
  and replace, Find in Files with regex/multiline/selection/globs, persistent
  search editor, cross-file replace preview/apply/undo, and background
  workspace indexing.
- Git workbench using system Git: status, staged/unstaged diffs, history,
  branching/merging, conflict actions, remotes/push with confirmation, tags,
  stash, worktrees, submodules, LFS status, and oplog.
- Integrated ConPTY terminal with tabs/splits, ANSI/alternate screen, search,
  profile editor (shell/args/cwd/env/icon/color/remote warning), shell
  integration for PowerShell/cmd/Git Bash/WSL, path completion, clickable
  URLs/locations, and Environment Diagnostics.
- Task Center and run configurations with project detection (Cargo,
  npm/pnpm/yarn/bun, Python, Go, Maven, Gradle, .NET, CMake, Make), variables,
  dependency chains/input prompts, problem matchers, background tasks, and a
  workspace-trust/allowlist execution model.
- Debug Adapter Protocol support: adapter discovery/install prompts, launch
  and attach configurations, line/function/exception breakpoints with
  conditions/hit counts/logpoints, stepping, call stacks, lazy variables,
  watches, evaluate console, loaded sources, adapter logs, multiple sessions,
  and source-map path mappings.
- Test Explorer with Cargo/pytest/unittest/Jest/Vitest/Go/.NET detection and
  custom suites: run/debug scopes, rerun failed, failure diffs/output, Watch
  mode, LCOV/Go coverage heatmap, and JUnit export.
- Optional AI chat via user-installed GitHub Copilot CLI or Qoder CLI (plus
  OpenAI-compatible/local endpoints): streamed chat, workspace-scoped context,
  secret redaction/excluded paths, cancellable requests, and reviewable diffs
  with stale-file/conflict validation. Provider credentials are never stored by
  Nova.
- Sandboxed extension platform: native `extension.json` packages with
  declarative contributions plus WASM ABI v1 (`wasmi`, fresh per-invocation
  sandbox, capabilities, fuel/memory/I/O/timeout limits), Ed25519
  signatures/trust policy, local marketplace sources, the Nova catalog
  (GitHub Pages + GitHub Releases) with bounded `.novaext` extraction,
  Extension API v2 (debug adapter/task-provider contributions,
  categories/dependencies, `when` contexts, v1 compatibility),
  category/offline/update/rollback marketplace flows, developer scaffold/hot
  reload/validate/test CLI, bundled samples, and the Node.js JavaScript host
  with the `@nova/api` package.
- Customization: Dark/Light/High contrast themes, extension themes, token color
  overrides, live theme/icon editors with `nova-theme/v1` and `nova-icons/v1`
  import/export and preview, UI/layout presets, status-bar item visibility, icon
  styles/icon themes/custom badges, per-language overrides, keybinding editor
  with chords/scopes/conflicts/reset, and settings search/import/export.
- Platform hardening: CLI targets/actions (`--goto`, `--new-window`,
  `--new-instance`, `--portable`, `--data-dir`, `--setup`, `--uninstall`,
  `--export-diagnostics`, `--register-shell`/`--unregister-shell`),
  single-instance forwarding, per-user shell integration and file associations
  with any-file/folder "Open with Nova" context menus, structured redacted
  logging with rotation, local crash reports/optional minidump, opt-in HTTPS
  crash upload, diagnostics ZIP bundles, automatic GitHub Releases updates
  (stable/beta channels, `SHA256SUMS.txt`/GitHub digest verification, staged
  health check/automatic rollback) plus optional custom Ed25519-signed update
  manifests and a local `development` channel that checks commits, builds, and
  stages from a Nova source checkout.
- Accessibility and localization: keyboard navigation/focus rings, AccessKit
  roles/labels, polite live announcements, high-contrast theme, color-blind
  diagnostic palettes, 75–200% UI scaling, reduced-motion controls, built-in
  English/Spanish/French/German/Portuguese (Brazil)/Arabic catalogs and user
  overlay JSON, plus partial RTL shell/Settings mirroring.
- Release engineering: CI quality gates (locked checks, tests, short soak
  smoke, `cargo audit`, SBOM validation, release build, startup budget
  benchmark, enforced typing/large-file benchmarks, memory/idle checks, and Git
  operation latency benchmark), signed Windows release workflow with
  Authenticode/update signing secrets, MSI/portable/standalone artifacts,
  CycloneDX SBOM/dependency inventory, provenance attestation, and
  `SHA256SUMS.txt`.

### Compatibility and upgrades

- User settings migrate automatically to `settings_version` 5: legacy
  keybinding fields/custom overrides are consolidated, language keys are
  normalized, and invalid legacy UI/log settings are reset to safe defaults.
- `.nova-workspace` files are versioned (v1); unversioned v0 files migrate on
  load, and files from newer unsupported versions are rejected with a clear
  error instead of being guessed.
- Extension manifests use API v2 (`EXTENSION_API_VERSION = 2`); API v1 packages
  remain accepted, explicit legacy `apiVersion: 0` migrates to 2, snake_case
  aliases normalize to canonical camelCase, and unknown/later API versions are
  rejected. v2 adds categories, dependencies, `debugAdapters`/`taskProviders`,
  and validated/evaluated `when` clauses for menus and keybindings. Nova
  packages use `extension.json` only; other manifest formats are not imported.
  Extension registry state defaults missing sections while preserving
  disabled/configuration/dev-link data.
- See [MIGRATIONS.md](MIGRATIONS.md) for full details and test references.

### Known limitations in 1.0

- Windows 10/11 x64 only; macOS/Linux ports are post-1.0 direction.
- RTL mirroring is partial (main shell and Settings navigation) with no bidi
  text shaping; editor, terminal output, Markdown preview, Explorer rows, and
  most dialogs remain LTR.
- JavaScript extensions run through `@nova/api` in the Node.js host; newer or
  third-party controller surfaces outside the documented API are not exposed.
  Extension menu and keybinding `when` clauses support the documented context
  keys/operators; unsupported context keys evaluate falsy. Extension HTTP
  allowlist currently permits plain HTTP to allowlisted hosts (prefer HTTPS
  hosts).
- Terminal auto-runs are N/A in 1.0 (no project/startup auto-run hook).
- Automatic uninstall feedback submission requires deploying
  `services/uninstall-feedback/` and setting `NOVA_UNINSTALL_FEEDBACK_URL`
  before building the release; builds without it still uninstall normally and
  show a local warning.
- Not every background worker uses `catch_unwind`; panics are reported and
  affected surfaces fail gracefully (see `docs/QUALITY_GATES.md`).
- Built-in translation catalogs currently cover the Settings shell, section
  titles/subtitles, language-server document-feature controls, accessibility/
  release controls, and selected command labels; remaining chrome/dialogs and
  newer extension/index-status/language-status/installer surfaces fall back to
  English or user locale overlays. RTL mirroring remains partial (main shell
  and Settings navigation) with no bidi shaping in egui 0.38.
- Unsigned prerelease builds (such as `v1.0.0-rc.6`) ship with
  `SHA256SUMS.txt` checksums but without Authenticode signatures, MSI packages,
  or signed update manifests until release signing secrets are configured.

### Release verification

Before publishing rc/stable, complete [RC_CHECKLIST.md](RC_CHECKLIST.md) and
the manual checklist in [RELEASE.md](RELEASE.md): tagged signed build, clean
VM per-user/per-machine install/uninstall and portable checks, upgrades from
every previously published release, stable/beta update rejection and rollback
tests, community beta/rc soak with crash/issue triage, and final
performance/accessibility/security sign-off.

### Downloads

Signed release builds are produced by the release workflow and verified with
`SHA256SUMS.txt`; unsigned prerelease builds publish the subset built without
signing secrets (for example standalone/setup executables, portable ZIP,
SBOM/dependency inventory, checksums, and notes) and are checksum-verified only:

- `NovaSetup.exe` (custom installer/uninstaller with user environment,
  workspace, context-menu, and uninstall-feedback configuration)
- `Nova-<version>-x64-perUser.msi`
- `Nova-<version>-x64-perMachine.msi`
- `Nova-<version>-x64-portable.zip`
- `Nova-<version>-x64.exe` (standalone/update package)
- `update-<channel>.json`, `update-trusted-keys.json`
- `Nova-<version>-sbom.cdx.json`, `Nova-<version>-dependencies.json`
- `SHA256SUMS.txt`, `RELEASE_NOTES.md`
