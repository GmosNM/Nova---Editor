# Nova Roadmap

Nova is a fast, local-first text editor for Windows, written in Rust. This
roadmap tracks what is complete, what remains for the 1.0 release line, and the
post-1.0 feature milestones.

**Status snapshot (2026-12-22):**

- [x] 0.1–0.10 feature lines implemented with automated coverage.
- [x] 1.0 migrations, documentation, security/release tooling, and local
  quality gates completed.
- [x] Unsigned prerelease `v1.0.0-rc.9` published from `289b46f` with
  zero-setup Node.js runtime packaging (automatic Node.js resolution, bundled
  `node\node.exe`, embedded compressed runtime in standalone/setup packages,
  fresh-profile bundled-extension coverage, and release docs); 7 assets and
  SHA-256 digests verified. Earlier `v1.0.0-rc.8` was published from `065d94c`
  with the Nova-native extension API/catalog, extension-only language/LSP
  support, official extension signing with missing-language suggestions, and
  developer community publishing; `v1.0.0-rc.7` was published from `ad6804e`
  with packaged icon theme asset/font rendering; `v1.0.0-rc.6` from `8ed5045`
  with the post-rc.5 1.1.0–1.3.0 upgrades (`3bebbc1`) and installer UI polish,
  and `v1.0.0-rc.5` from `a51d760` with development-mode polish (`a85342c`).
- [x] Full locked suite passed on the rc.9 tree: `678 passed, 0 failed, 13
  ignored` (203.14 s).
- [ ] Continued localization/RTL breadth beyond the documented partial scope,
  and signed 1.0.0 release plus remaining external/manual sign-off gates.

**Legend:** `[x]` done/verified, `[ ]` remaining, `(external)` requires
signing secrets, clean VMs, community soak, or human sign-off. Evidence lives
in [docs/RC_CHECKLIST.md](docs/RC_CHECKLIST.md); release details are in
[docs/RELEASE_NOTES.md](docs/RELEASE_NOTES.md) and
[docs/RELEASE.md](docs/RELEASE.md).

## Guiding principles

- **Local-first and fast:** opening files, typing, searching, and switching tabs
  must stay responsive on large repositories.
- **Keyboard-first, mouse-friendly:** core editing never depends on mouse-only
  controls; panels and toolbars must not steal terminal or editor keystrokes.
- **Safe by default:** atomic saves, crash recovery, explicit review for
  destructive or AI-proposed changes, and workspace trust for executable
  features.
- **No hidden behavior:** AI, telemetry, auto-updates, and background commands
  are explicit, configurable, and auditable.
- **Boring reliability:** a smaller feature that never loses data beats a flashy
  feature that occasionally does.
- **Measurable quality:** each milestone has exit criteria, tests, performance
  budgets, and documentation.

## Release progression

- [x] **0.1.0 — Foundation** — done.
- [x] **0.2.0 — Editing confidence** — done.
- [x] **0.3.0 — Workspace maturity** — done.
- [x] **0.4.0 — Language intelligence** — done.
- [x] **0.5.0 — Git and history** — done.
- [x] **0.6.0 — Terminal and tasks** — done.
- [x] **0.7.0 — Debugging and testing** — done.
- [x] **0.8.0 — AI development partner** — core platform done.
- [x] **0.9.0 — Extensibility and customization** — core platform done.
- [x] **0.10.0 — Platform polish and hardening** — local work done.
- [x] **1.0.0-rc** — unsigned rc.1–rc.9 prereleases published.
- [ ] **1.0.0 — Stable release** — external release gates pending.
- [ ] **1.0.x — Stabilization and development polish** — development-mode
  polish done; stabilization and end-to-end verification remaining.
- [x] **1.1.0 — Navigation and workspace intelligence** — implemented and
  included in unsigned prerelease `v1.0.0-rc.6`.
- [x] **1.2.0 — Language intelligence completion** — implemented and included
  in unsigned prerelease `v1.0.0-rc.6`.
- [ ] **1.3.0 — Extension ecosystem and customization depth** — 1.3.0 scope
  implemented and included in unsigned prerelease `v1.0.0-rc.6`, except
  continued localization/RTL breadth.
- [ ] **1.4.0+ — Remote development, cross-platform ports, and team workflows**
  — planned.

## Completed baseline and 0.x milestones

### 0.1.0 — Baseline [x]

- [x] Native Windows desktop app in Rust using `eframe`/`egui`.
- [x] Tabs, split view, multi-cursor editing, undo/redo, autosave, configurable
  shortcuts, themes, and font sizing.
- [x] Lexical highlighting and Markdown preview (now extension-contributed
  TextMate grammars and the bundled Markdown Preview extension).
- [x] Explorer create/rename/delete/refresh and workspace tree.
- [x] Find/replace, Find in Files replacement previews, Quick Open, go-to-line,
  and command palette.
- [x] Base LSP client, Git panel, ConPTY terminal, AI chat, project run/test
  commands, and benchmark documentation.

### 0.2.0 — Editing confidence [x]

- [x] Undo/redo history, richer selections, multi-cursor/clipboard behavior,
  auto-indent, brackets/quotes, snippets, comments, line tools, case transforms,
  whitespace/rulers/indent guides, sticky scroll, minimap/overview ruler, smooth
  scrolling, and Unicode/grapheme-safe editing.
- [x] Atomic saves, file watching/conflict detection, crash recovery, session
  restore, encoding and line-ending handling, large-file mode, read-only and
  external-delete handling, local backups/history, drag-and-drop, and paste
  image support.
- [x] Full command registry, keybinding editor, categorized settings with
  search/validation/import/export/migrations, theme system, and font options.
- [x] Automated editing/undo/Unicode/encoding/line-ending/atomic-save/recovery
  tests, invariant/fuzz coverage, and enforced performance budgets.

### 0.3.0 — Workspace maturity [x]

- [x] Multi-root workspaces, saved `.nova-workspace` files, workspace trust,
  layered per-workspace settings, multiple windows, workspace switcher/recent
  pinning, templates, and health checks.
- [x] Breadcrumbs, outline sidebar, Quick Open modes (`:`, `@`, `#`), file tree
  upgrades, filters, nesting, custom icons, bookmarks, split layouts, tab
  pinning/preview/groups/reorder, and sticky tab labels.
- [x] Cross-file replace preview/conflict/apply/undo, search editor with
  multiline regex and capture replacement, selection/open-editor search,
  include/exclude globs, workspace symbol search, and incremental indexing.
- [x] Workspace/search/navigation tests and large-repository performance gates.

### 0.4.0 — Language intelligence [x]

- [x] Multi-server LSP with primary/peer instances, capability union,
  preferred-server routing, merged diagnostics, broadcast document sync, peer
  recovery/shutdown, and fixture tests.
- [x] Document-feature UI for semantic tokens, code lenses, folding ranges, and
  document links with settings, commands, rendering, actions, and language
  status counts.
- [x] Completion, hover, signature help, diagnostics, formatting, code actions,
  rename preview, references, definitions, and document/workspace symbols.
- [x] Clickable terminal diagnostics, optional AI fix proposals, localization
  for LSP controls, and fixture-driven protocol tests.
- [x] Language configurations/highlighting for common languages with graceful
  fallback.

### 0.5.0 — Git and history [x]

- [x] Status/diffs, stage/unstage/discard, commit, branches, merge/conflict
  actions, fetch/pull/push with confirmations, and upstream flows.
- [x] History, commit graph, blame/line history, tags, stash, cherry-pick/revert/
  reset safety, worktrees, submodules, LFS status, credential diagnostics, and
  operation log.
- [x] Disposable-repository tests for conflicts, branches, stashes, worktrees,
  parsing, and destructive-action safeguards.
- [x] Published Git latency benchmark and CI performance enforcement.

### 0.6.0 — Terminal and tasks [x]

- [x] ConPTY terminal with tabs/splits, profiles, per-profile env/cwd/args,
  shell integration for PowerShell/cmd/Git Bash/WSL, scrollback, ANSI/alternate
  screen, search, clipboard, link/path actions, and environment diagnostics.
- [x] Process cleanup, close confirmations, paste safety, clickable locations,
  and remote/WSL boundary warnings.
- [x] Task definitions/detection for major ecosystems, problem matchers, run
  configurations, variables/inputs, dependency chains, background tasks, task
  history/output, and completion notifications.
- [x] Workspace-trust/allowlist enforcement and terminal/task tests.

### 0.7.0 — Debugging and testing [x]

- [x] DAP client with launch/attach, line/function/exception breakpoints with
  conditions/hit counts/logpoints, stepping, pause/restart/stop, next-statement,
  run-to-cursor, call stack, lazy variables, watches, evaluate console, loaded
  sources, inline values, hover evaluation, and multiple sessions.
- [x] Adapter discovery/install prompts, generated configurations for supported
  ecosystems, source maps/path mappings, persistence, logs, and trust-safe
  confirmations.
- [x] Test Explorer for Cargo, pytest/unittest, Jest/Vitest, Go, .NET, and
  custom suites with tree grouping, filtering, failure diffs/output, run/debug
  scopes, rerun failed, Watch mode, coverage heatmap, code lens/gutter actions,
  and JUnit export.
- [x] Deterministic discovery/execution, protocol fixtures, and crash-safe debug
  session tests.

### 0.8.0 — AI development partner [x] (core platform)

- [x] Workspace indexing/context attachments, threads/history, workspace-scoped
  prompts, secret redaction/excluded paths, prompt-injection warnings, and
  local-first privacy defaults.
- [x] Provider support for GitHub Copilot CLI, Qoder CLI, custom commands, and
  OpenAI-compatible/local HTTP endpoints with streaming, cancellation, and
  timeout handling.
- [x] Reviewed multi-file patches with conflict/stale-file checks, inline
  actions, search/replace previews, terminal command suggestions with risk
  confirmation, commit-message generation, and check/test-fix loops.
- [x] Workspace-trust gating, fixture CLI/server tests, malformed output,
  cancellation/timeout tests, and safety review expectations.

### 0.9.0 — Extensibility and customization [x] (core platform)

- [x] Sandboxed WASM extension host with fresh per-invocation sandbox,
  capabilities, fuel/memory/I/O/timeout limits, and Ed25519 signatures/trust
  policy.
- [x] Declarative manifests/contributions for commands, keybindings, menus,
  themes, languages, grammars, settings, snippets, templates, and status items;
  legacy manifest/API migration and extension registry defaults.
- [x] Native extension API/catalog, bounded `.novaext` packaging/extraction,
  extension CLI, scaffold/hot reload/logs, bundled samples, and
  [EXTENSION_API.md](docs/EXTENSION_API.md).
- [x] Themes, token overrides, theme/icon styles, layout/status-bar presets,
  per-language editor overrides, keybinding editor, and settings import/export.

### 0.10.0 — Platform polish and hardening [x] (local)

- [x] Custom `NovaSetup.exe` installer/uninstaller, portable ZIP, per-user and
  per-machine WiX MSI sources, shell integration/associations, jump list/AUMID,
  CLI/single-instance forwarding, crash reports, redacted logs/rotation,
  diagnostics export, and uninstall feedback relay service.
- [x] GitHub Releases auto-updates for stable/beta channels with checksum/
  digest verification, staged health check/rollback, Atom-feed fallback, and
  optional Ed25519-signed custom manifests.
- [x] Keyboard navigation/focus rings, AccessKit roles/labels, live
  announcements, high-contrast theme, color-blind-safe palettes, UI scaling,
  reduced motion, six built-in locale catalogs, overlays, and partial RTL
  shell/Settings mirroring.
- [x] Startup, typing, large-file, memory/idle, search, and Git benchmarks with
  enforced budgets; worker-thread cancellation; soak infrastructure; file-system
  hardening; workspace trust/allowlists; signature verification; SBOM/dependency
  audit; CI/release workflows.
- [x] Migration tests, accessibility/security/release docs, issue templates, and
  manual verification documentation.

## 1.0.0 stable — finish release gates

### Done locally

- [x] `Cargo.toml`/`Cargo.lock` versioned `1.0.0-rc.9`.
- [x] Settings v5, keybinding, `.nova-workspace` v1, and extension API v1
  migrations documented and tested.
- [x] User guide, tutorials, troubleshooting, FAQ, architecture, migrations,
  release notes, security/threat model, accessibility, quality-gate, and
  checklist documentation refreshed.
- [x] Local check, full test suite, formatting hygiene, locked release build,
  benchmark coverage, and `git diff --check` green.
- [x] Unsigned prereleases `v1.0.0-rc.1` through `v1.0.0-rc.9` published with
  checksum-verified artifacts; rc.9 release (zero-setup Node.js runtime
  packaging):
  [v1.0.0-rc.9](https://github.com/GmosNM/Nova---Editor/releases/tag/v1.0.0-rc.9);
  rc.8 release (Nova-native extension API, extension-driven languages,
  signed/community catalog):
  [v1.0.0-rc.8](https://github.com/GmosNM/Nova---Editor/releases/tag/v1.0.0-rc.8);
  rc.7 release (packaged icon theme asset/font rendering):
  [v1.0.0-rc.7](https://github.com/GmosNM/Nova---Editor/releases/tag/v1.0.0-rc.7);
  rc.6 release (including 1.1.0–1.3.0 upgrades and installer UI polish):
  [v1.0.0-rc.6](https://github.com/GmosNM/Nova---Editor/releases/tag/v1.0.0-rc.6).

### Remaining release gates

- [ ] Configure repository secrets `WINDOWS_CERT_PFX_BASE64`,
  `WINDOWS_CERT_PASSWORD`, and `NOVA_UPDATE_SIGNING_KEY`; keep them uncommitted
  and unlogged. **(external)**
- [ ] Deploy `services/uninstall-feedback/` and set
  `NOVA_UNINSTALL_FEEDBACK_URL` for automatic uninstall feedback issues.
  **(external)**
- [ ] Complete the tagged signed `Release` workflow: Authenticode signing/
  verification, MSIs, portable ZIP, signed update manifests/trusted keys, SBOM,
  checksums, and provenance attestation. **(external)**
- [ ] Run the clean Windows 10/11 VM install/upgrade/uninstall matrix for custom
  setup, per-user MSI, per-machine MSI, portable ZIP, and upgrades from every
  prior published release. **(external)**
- [ ] Run the controlled updater rollback reproducer on a clean VM and record
  logs/evidence. **(external)**
- [ ] Run the 7200 s (~10 h) soak suite and record memory/handle/frame results.
  **(external)**
- [ ] Complete community beta/rc soak, issue triage, and severity-1 closure.
  **(external)**
- [ ] Record final performance, accessibility (Narrator/NVDA/keyboard/high
  contrast/scale/RTL), and security sign-offs. **(external)**
- [ ] Tag and publish **1.0.0 stable**, updating [RC_CHECKLIST.md](docs/RC_CHECKLIST.md)
  and [RELEASE_NOTES.md](docs/RELEASE_NOTES.md) with final evidence.

## 1.0.x — Stabilization and development-mode polish

### Development-mode work [x]

- [x] `development` update channel under Settings > Diagnostics & updates with
  local source checkout validation, commit checks, and staged builds through the
  normal restart/health-check/rollback flow.
- [x] Branch and specific-commit targeting: local/remote branch selection,
  commit-list selection, manual ref entry, safe switch/fast-forward/detach,
  dirty-tracked-tree refusal, and ref validation.
- [x] Streaming Cargo build progress, step labels, redacted log output, and
  **Cancel build** with process-tree termination.
- [x] Optional **Run cargo check before building** and **Run cargo test before
  staging** gates.
- [x] **Restore previous build** through the existing backup and rollback
  pipeline, including toggle-back behavior.
- [x] Persisted development options and automated updater/UI tests for parsing,
  commit logs, branch/commit selection, dirty-tree handling, cancellation,
  staging, restore, and settings controls.
- [x] Included in unsigned prerelease `v1.0.0-rc.5` (`a85342c`/`a51d760`).

### Remaining 1.0.x work

- [x] Verify the full development-mode workflow end to end on Windows using the
  rc.5 release build (branch/commit build, cancel, check/test gates, restore).
  Recorded 2026-12-21 in [docs/RC_CHECKLIST.md](docs/RC_CHECKLIST.md#post-rc6-windows-development-mode-end-to-end-verification).
- [ ] Fix crashes, data-loss reports, update failures, and accessibility issues
  found during the 1.0 soak; keep diagnostics and crash reports actionable.
- [ ] Tighten startup, typing, memory, Git, and search budgets with regression
  tests for every fixed performance issue.
- [ ] Exit criteria: no open severity-1 issues; automated suites, short soak
  smoke, and release checks green; Windows development-mode verification
  recorded.

## Post-1.0 milestones

### 1.1.0 — Navigation and workspace intelligence

Already in 1.0 baseline:

- [x] Base incremental workspace file/symbol indexing and Quick Open line/
  symbol/workspace modes.
- [x] Outline/breadcrumbs, bookmarks, preview tabs, split layouts, and
  multi-root workspaces with filters, nesting, and workspace trust.
- [x] Search editor with persistent queries, multiline regex, capture
  replacements, globs, cross-file preview/apply/undo.

Remaining upgrades:

- [x] Persist the workspace index cache on disk (content-stamped JSON cache
  under the Nova data directory with atomic writes) and refresh it on worker
  threads with cancellation, invalidation, and explicit reindex/clear-cache
  controls.
- [x] Extend the incremental index to references, diagnostics, and richer symbol
  metadata; add index health/status UI with per-root stats, cache hits, active
  file details, references, and diagnostics.
- [x] Add call hierarchy and type hierarchy panels.
- [x] Polish per-root settings/filters/trust state and multi-root index
  behavior, including `.nova/settings.json` overlays and per-root trust
  approval/revocation.
- [x] Add 100k-file navigation/index-cache invalidation tests and latency
  budgets.

### 1.2.0 — Language intelligence completion

Already in 1.0 baseline:

- [x] Concurrent multi-server LSP with capability union, preferred-server
  routing, merged diagnostics, broadcast sync, and peer recovery.
- [x] Completion, hover, signature help, diagnostics, formatting, code actions,
  rename preview, references, definitions, symbols, semantic tokens, code lenses,
  folding ranges, and document links.
- [x] Fixture-driven LSP tests and clickable terminal diagnostics.

Included in unsigned prerelease `v1.0.0-rc.6`:

- [x] Managed LSP installation/update with approval, offline fallback, server
  lifecycle UI, logs, restart, crash recovery, and workspace-folder negotiation.
- [x] Inlay hints, selection ranges, call hierarchy, type hierarchy, request
  tracing, progress reporting, timeouts, and cancellation UI.
- [x] Advanced code actions/refactors: organize imports, fix-all, source actions,
  extract/rename refactors, format range/selection, and preview-before-apply.
- [x] Diagnostics triage: severity/source filters, ignore rules, related
  information, multiline spans, quick-fix menu, and problem navigation.
- [x] Complete first-class language profiles/tests for Rust, Python,
  TypeScript/JavaScript, Go, C/C++, C#, Java, JSON, YAML, TOML, Markdown,
  HTML/CSS, SQL, Bash, and PowerShell.

### 1.3.0 — Extension ecosystem and customization depth

Already in 1.0 baseline:

- [x] Sandboxed WASM extension host, capabilities/limits, signed packages,
  declarative contributions, manifest/API migration, security enforcement, and
  malicious-extension tests.
- [x] Extension CLI/scaffolding/hot reload, Nova catalog and `.novaext`
  packages, Node.js host with `@nova/api`, bundled examples, and API reference.
- [x] Base theme/UI customization, keybinding editor, settings search/import/
  export, and partial localization/RTL.

Included in unsigned prerelease `v1.0.0-rc.6`:

- [x] Extension API v2: LSP server/formatter/linter registration hooks, debug
  adapter and task-provider contributions, richer menu/keybinding contexts
  (`when` expression parser/evaluator), categories/dependencies, and fixture
  compatibility tests while accepting API v1 packages.
- [x] Marketplace polish: search/categories/updates, dependency and capability
  review, signature verification UX, offline package install, and broken-update
  rollback with logs.
- [x] Extension test harness (`Nova extension validate`/`test` with sandbox
  performance limits), hot-reload polish, and clear diagnostic logs.
- [x] Live theme/icon editor with preview and import/export (`nova-theme/v1`,
  `nova-icons/v1`).

Included in unsigned prerelease `v1.0.0-rc.7`:

- [x] Extension icon themes (`contributes.iconThemes`) render
  packaged SVG/PNG assets and ttf/otf icon fonts in the explorer, with
  qualified theme selection in Settings > UI & icons > File icons, bounded
  assets/fonts/caches, and package-root path validation.

Included in unsigned prerelease `v1.0.0-rc.8`:

- [x] Nova-native Extension API v2 end to end (`extension.json`, `@nova/api`,
  `.novaext` archives) and first-party catalog; third-party marketplace
  sources/manifest import removed.
- [x] Language support fully extension-driven (no built-in language profiles,
  Tree-sitter parser integration, or LSP server maps); bundled Rust, Python,
  Web, Systems, and Scripting extensions contribute language metadata, TextMate
  grammars, and LSP declarations; interactive webview contract and refined
  Markdown Preview.
- [x] Ed25519-signed official extension packages verified with the official
  trusted signer key; missing-language suggestions for disabled installed
  extensions, catalog downloads, and marketplace search.
- [x] Community extension publishing via signed PRs under
  `community-extensions/`: developer signatures preserved, Community labeling,
  explicit signer trust, publish-build signature enforcement, reserved/duplicate/
  private-key rejection, and live catalog/site guide.

Included in unsigned prerelease `v1.0.0-rc.9`:

- [x] Zero-setup Node.js runtime packaging: release scripts auto-resolve Node.js
  and bundle `node\node.exe` in portable ZIP/MSI builds; standalone and
  `NovaSetup.exe` embed a compressed SHA-256-verified runtime extracted on first
  use to `<data dir>\runtime\node\<digest>\node.exe`; installed custom setup
  retains the payload across updates; fresh-profile test seeds bundled language
  extensions offline.

Still partial:

- [ ] Continue localization coverage and RTL layout work for remaining chrome
  and dialogs; [ACCESSIBILITY.md](docs/ACCESSIBILITY.md) documents the current
  partial catalogs/RTL mirroring scope and epaint/egui 0.38's lack of
  bidirectional text shaping. New extension/marketplace/index-status/
  language-status surfaces and the standalone installer/uninstaller still fall
  back to English/LTR.

### 1.4.0 — Remote development

- [ ] SSH remote workspaces and WSL/container targets with a small remote agent
  for open/browse/search/edit/save and cross-boundary paths.
- [ ] Remote terminal, LSP, debug adapter, task, and test execution with
  reconnect/resume and visible connection status.
- [ ] Port forwarding, remote environment management, connection diagnostics,
  and filesystem-boundary warnings.
- [ ] Extend workspace trust/capability confirmations to remote targets and
  redact credentials/remote paths from logs.
- [ ] Exit criteria: disconnect/reconnect recovery, atomic remote saves,
  stale-file protection, and no secrets in diagnostics.

### 1.5.0 — Cross-platform ports

- [ ] Platform abstraction for paths, shells, terminals, file watchers, process
  cleanup, accessibility, and native menus/shortcuts.
- [ ] Linux and macOS packaging, installers/portable builds, update channels,
  and signing/notarization paths.
- [ ] CI matrix for `cargo check`, tests, and enforced startup/typing/memory
  benchmarks on Windows, Linux, and macOS.
- [ ] Platform-native shell integration and file associations where supported.
- [ ] Exit criteria: daily editing, Git, terminal, LSP, debugging, tests, AI,
  and extensions work on all three platforms with installable packaging and
  verified updates.

### 1.6.0 — Team workflows and sync

- [ ] Optional end-to-end encrypted settings/snippets/templates/workspace sync
  with explicit opt-in, conflict resolution, and export/import fallback.
- [ ] PR/review integration: open pull requests, compare branches, review diffs,
  leave comments, and inspect CI status with credentials kept out of logs and
  settings files.
- [ ] Shared workspace conventions and team extension catalogs with signed
  packages and policy controls.
- [ ] Experimental live collaboration session with explicit sharing controls,
  never enabled by default.
- [ ] Exit criteria: sync/conflict and auth-expiry tests pass; local-only mode
  remains default; no repository content leaves the machine without explicit
  user action.

## Continuous quality tracks

- [x] Automated tests and fixtures for new behavior and external protocols.
- [x] Enforced startup, typing, large-file, memory/idle, search/Git benchmark
  budgets and CI checks.
- [ ] Accessibility verification (keyboard-only, Narrator/NVDA, high contrast,
  reduced motion) for every new surface.
- [x] Security review process for process/network/extension/sync/remote
  boundaries, dependency audits, and SBOM generation.
- [ ] Post-release soak and crash-report monitoring with zero open severity-1
  data-loss, security, or startup/editing crash issues.
