# Nova Roadmap to 1.0

Nova is currently on the **1.0.0 release candidate line**: the 0.2–0.9 feature
work and the 0.10 platform, distribution, accessibility, security, and
reliability work are implemented, and the rc migrations and documentation
refresh (settings v5/keybindings, `.nova-workspace` v1, extension API v1) are
complete locally. Publishing a tagged 1.0 release still requires the release
signing secrets, clean-machine installer/upgrade verification, updater rollback
test, public beta/rc soak, and final performance/accessibility/security
sign-off tracked in [docs/RC_CHECKLIST.md](docs/RC_CHECKLIST.md). See
[docs/RELEASE.md](docs/RELEASE.md), [docs/RELEASE_NOTES.md](docs/RELEASE_NOTES.md),
[docs/MIGRATIONS.md](docs/MIGRATIONS.md), and [docs/QUALITY_GATES.md](docs/QUALITY_GATES.md).
The 1.0 goal is a mature, dependable daily-driver editor that competes with
established editors on editing quality, language intelligence, Git, terminal
workflows, debugging, AI assistance, extensibility, performance, and polish.

The roadmap is organized by release theme. Releases are sequential in intent, but workstreams may overlap. Every release must meet the quality gates below before it ships.

## Guiding principles

- **Local-first and fast:** opening files, typing, searching, and switching tabs must stay responsive on large repositories.
- **Keyboard-first, mouse-friendly:** core editing never depends on mouse-only controls; panels and toolbars must not steal terminal or editor keystrokes.
- **Safe by default:** atomic saves, crash recovery, explicit review for destructive or AI-proposed changes, and workspace trust for executable features.
- **No hidden behavior:** AI, telemetry, auto-updates, and background commands are explicit, configurable, and auditable.
- **Boring reliability:** a smaller feature that never loses data beats a flashy feature that occasionally does.
- **Measurable quality:** each milestone has exit criteria, tests, performance budgets, and documentation.

## Baseline: 0.1.0

The 0.1 foundation included:

- Native Windows desktop app in Rust using `eframe`/`egui`.
- Tabs, split view, multi-cursor editing, line operations, undo/redo, autosave, configurable shortcuts, themes, and font sizing.
- Tree-sitter syntax highlighting and Markdown preview.
- Explorer with file/folder create, rename, delete, refresh, and workspace tree.
- Find and replace, Find in Files with replacement previews, Quick Open, go to line, and command palette.
- LSP client with completion, signature help, diagnostics, hover, rename preview, references, formatting, code actions, go to definition, document/workspace symbols, and workspace diagnostics.
- Inline diagnostics mirrored to the terminal as clickable locations, plus opt-in automatic AI fixes for new LSP errors.
- Git panel for status, diffs, staging, commits, branches, merges, conflict actions, and push of committed branches.
- Integrated ConPTY terminal with tabs, split panes, ANSI colors, path completion, clickable links/paths, clipboard actions, and shell profiles.
- AI chat through GitHub Copilot CLI or Qoder CLI with reviewed single-file and multi-file edits, build/check follow-up, and automatic error-fix proposals.
- Project Run/Test commands, workspace search that respects ignore files, and benchmark documentation.

## Release progression

| Release | Theme | Primary outcome |
| --- | --- | --- |
| 0.2.0 | Editing confidence | Core editing and file safety feel rock solid |
| 0.3.0 | Workspace maturity | Large projects are easy to navigate and manage |
| 0.4.0 | Language intelligence | LSP features are deep, fast, and reliable across languages |
| 0.5.0 | Git and history | Nova becomes a comfortable daily Git client |
| 0.6.0 | Terminal and tasks | Terminal, shells, and task automation are first-class |
| 0.7.0 | Debugging and testing | Breakpoints, stepping, tests, and coverage work inside Nova |
| 0.8.0 | AI development partner | AI is deeply context-aware, safe, and reviewable |
| 0.9.0 | Extensibility and customization | Users can tailor Nova without forking it |
| 0.10.0 | Platform polish and hardening | Packaging, accessibility, stability, and performance are release-ready |
| 1.0.0-rc | Release candidate | Feature freeze, migrations, docs, and soak testing |
| 1.0.0 | Stable release | Mature, supported, signed, documented Windows editor |

---

## 0.2.0 — Editing confidence

**Goal:** make everyday editing feel comparable to mature editors and eliminate data-loss classes of bugs.

**Status:** implemented in the current 0.2 development line; automated coverage is in `src/app/editor_core_tests.rs` and manual checks are in [MANUAL_VERIFICATION.md](MANUAL_VERIFICATION.md).

### Editing engine

- Undo/redo history with grouped typing, selection-aware undo, and durable per-tab history during a session.
- Richer selection model: smart selection expansion/shrink, add next occurrence, select all occurrences, column/box selection, and multi-cursor clipboard behavior.
- Auto-indent, auto-closing brackets/quotes, surround selection, matching-bracket navigation, and rainbow bracket depth.
- Snippet engine with tab stops, placeholders, mirroring, and built-in snippets per language.
- Comment/uncomment improvements: block comments, language-aware comment metadata, and toggle behavior that preserves indentation.
- Line tools: sort, deduplicate, trim whitespace, join/split lines, convert indentation, convert tabs/spaces, and line-ending conversion.
- Case transforms: upper, lower, title, snake_case, camelCase, PascalCase, kebab-case.
- Word wrap improvements, visible whitespace, render whitespace modes, ruler/column guides, and indentation guides.
- Sticky scroll for enclosing scopes, breadcrumb bar, and current-scope highlighting.
- Minimap or optional overview ruler, configurable per user.
- Smooth scrolling, cursor animations, configurable caret width/blink, and reduced-motion support.
- Unicode-correct cursor movement, grapheme-aware selection, emoji and combining-mark safety, and bidi-safe rendering.

### File safety and sessions

- Atomic save strategy with temp-file write, fsync, and rename fallback; write-failure recovery keeps the buffer dirty.
- File watcher with conflict detection when an external program changes an open file.
- Crash recovery journal and restore prompt for unsaved buffers after abnormal exit.
- Session restore: tabs, split layout, cursor positions, scroll positions, terminal sessions metadata, and active workspace.
- Encoding detection and conversion (UTF-8, UTF-8 with BOM, UTF-16 LE/BE, Latin-1 fallback) with clear status indication.
- Line-ending detection (LF, CRLF, CR), mixed-ending warning, and explicit conversion.
- Large-file mode with virtualized rendering, disabled expensive features when needed, and clear limits.
- Read-only protection, file permissions feedback, and external-delete handling.
- Backup/version history for local edits with a restore diff view.
- Drag-and-drop file opening onto tabs/panes, paste-image-to-save support, and safer clipboard handling.

### Customization

- Full command registry where every action is discoverable, searchable, and bindable.
- Keybinding editor with conflict detection, per-command chords, context scopes, and reset-to-default.
- Settings UI split into Editor, Appearance, Files, Terminal, Languages, Git, AI, Keybindings, and Advanced.
- Settings search, validation, import/export, and migration between versions.
- Theme system with built-in light/dark/high-contrast themes and token-level customization.
- Optional font ligatures, font fallback chains, per-language font overrides, and configurable line height.

### Quality gates

- Automated tests for undo/redo, multi-cursor, Unicode editing, encodings, line endings, atomic save, and crash recovery.
- Fuzz/randomized editing tests that assert buffer invariants and round-trip saving.
- Performance budget: 60 fps typing in a 10k-line file and responsive editing in a 100 MB file with large-file mode.
- No known data-loss bugs; external-change and crash-recovery scenarios manually verified.

---

## 0.3.0 — Workspace maturity

**Goal:** make Nova comfortable on real multi-folder, multi-language repositories.

**Status:** implemented in the current 0.3 development line; automated coverage is in `src/app/workspace_tests.rs`, `src/app/explorer.rs`, and `src/workspace/`, and manual checks are in [MANUAL_VERIFICATION.md](MANUAL_VERIFICATION.md).

### Workspace model

- Multi-root workspaces and saved `.nova-workspace` files.
- Workspace trust: restricted mode for untrusted folders that disables tasks, AI commands, debug adapters, and extension execution until approved.
- Per-workspace settings and overrides layered over user settings.
- Multiple windows, each with independent workspace state, shareable process-wide resources.
- Workspace tabs/workspace switcher and recent workspaces with pinning.
- Project templates/workspace presets and a workspace health check command.

### Navigation

- Breadcrumbs driven by LSP document symbols and file path with click-to-navigate.
- Outline sidebar with symbol filtering, follow-cursor mode, and sorting.
- Quick Open upgrades: fuzzy scoring, recent files, go-to-symbol prefix modes, path navigation, preview tabs, and result grouping.
- File tree upgrades: reveal active file, follow-cursor, drag-and-drop move/copy, multi-select, duplicate file, copy path/relative path, open in terminal, and hidden-file toggles.
- Exclude/include filters, file nesting rules, tree indentation guides, and custom file icons.
- Bookmarks and temporary landmarks per workspace.
- Editor split layouts: horizontal/vertical splits, drag tabs between groups, minimize/maximize groups, and layout presets.
- Tabs: pinning, preview tabs, tab groups, drag reorder, close others/right/saved, reopen closed tab, and dirty-state indicators.
- Breadcrumb-based sticky tab labels when many files are open.

### Search and replace

- Project-wide replace with preview, conflict detection, undo across files, and safe write confirmation.
- Search editor with persistent queries, multiline regex, capture-group replacement preview, and include/exclude globs.
- Search in selection, search in open editors, and toggleable result decorations.
- Symbol search across workspace (`@`, `#`, `:` query modes) with LSP-backed fallback indexing.
- Incremental indexing service so Quick Open and symbol search stay fast on huge repositories.

### Quality gates

- Workspace tests cover multi-root paths, trust enforcement, per-workspace settings, and file moves.
- Search remains responsive with 100k+ files and respects ignore rules consistently.
- Navigation to symbols and files remains under interaction latency targets on a large monorepo.

---

## 0.4.0 — Language intelligence

**Goal:** turn the LSP foundation into a complete, resilient language platform.

### LSP client

- Multi-server-per-language support with capability arbitration and priority rules (implemented: concurrent primary/peer servers, capability union, merged diagnostics, request routing, `preferredServers` priority, broadcast document sync, peer recovery/shutdown, and fixture coverage).
- Managed server installation/update flow with user approval and offline fallback.
- Server lifecycle UI: status, logs, restart, crash recovery, workspace folder negotiation, and configuration editing.
- Workspace symbol indexing cache and incremental document synchronization audit.
- LSP progress reporting, cancellation, timeouts, and request tracing.
- Full support for semantic tokens, inlay hints, code lens, folding ranges, document links, call hierarchy, type hierarchy, and selection ranges.
- Advanced code actions: organize imports, fix-all, source actions, refactor extract/rename, and preview-before-apply for all edits.
- Format on save/type/paste options and format range/selection.
- Diagnostics UX: filter by severity/source, quick-fix menu, related information, multiline diagnostic spans, inline severity styling, and problem navigation.
- Diagnostics triage: ignore by rule/source for session/workspace/user, copy diagnostic, and clear workspace diagnostics.
- Language status center showing server, diagnostics, formatting, and indexing state per language.

### Language coverage

- First-class configurations and test suites for Rust, Python, TypeScript/JavaScript, Go, C/C++, C#, Java, JSON, YAML, TOML, Markdown, HTML/CSS, SQL, Bash, and PowerShell.
- Syntax highlighting for a broad language set through tree-sitter with graceful fallback.
- Language-specific defaults for indentation, comments, brackets, word patterns, and formatters.
- Embedded-language highlighting for templates, Markdown code fences, JSON in YAML, and similar mixed content.

### Quality gates

- LSP integration tests use fixture servers and deterministic protocol transcripts.
- Rename/refactor edits apply atomically across files with stale-document protection.
- Diagnostics panel and terminal mirror stay consistent and deduplicated across server restarts.

---

## 0.5.0 — Git and history

**Goal:** provide a complete, safe Git workflow without leaving Nova.

### Repository operations

- Fetch, pull (merge/rebase/ff-only), push with upstream setup, and publish branch flows with clear confirmations.
- Stage/unstage/discard by file, hunk, and selected lines.
- Commit UX: amend, sign-off, co-authored-by, commit templates, recent messages, and commit-and-push option.
- Branch management: create, rename, delete, checkout, compare with working tree/base, and track upstream.
- Tags: list, create lightweight/annotated, delete, and push tags.
- Stash: save, list, apply, pop, drop, and include-untracked option.
- Cherry-pick, revert, reset (soft/mixed/hard with explicit safety warnings), and interactive-style history cleanup alternatives.
- Three-way merge editor for conflicts with incoming/current/base panes and per-hunk accept.
- Interactive commit graph with branches, tags, merge bases, ahead/behind markers, and file change details.
- Blame view and inline blame annotation with commit metadata and navigation to commit.
- Line history and file history view.
- Multi-repository workspace support with a repositories overview.
- Git worktrees: list, open, create, and remove with safety checks.
- Submodule status listing and basic update/open actions.
- Git LFS status and clear warnings when unsupported operations are requested.
- Credential/SSH agent diagnostics surfaced in UI without exposing secrets.
- Repository operation log and undo hints for destructive actions.

### Quality gates

- Integration tests run against disposable repositories covering conflicts, rebases, stashes, and worktrees.
- Destructive actions always require explicit confirmation and show what will be affected.
- Git output parsing is robust across localized environments and non-UTF-8 commit messages.

---

## 0.6.0 — Terminal and tasks

**Goal:** make Nova's integrated terminal and task system powerful enough for real build and DevOps workflows.

**Status:** implemented in the current 0.6 development line; automated coverage is in `src/terminal/`, `src/tasks/`, and `src/app/task_center_tests.rs`, and manual checks are in [MANUAL_VERIFICATION.md](MANUAL_VERIFICATION.md).

### Terminal

- Terminal profiles with per-profile env vars, working directory, shell arguments, icon, and default profile selection.
- Shell integration scripts for PowerShell, cmd, Git Bash, and WSL that expose prompt markers, command boundaries, exit codes, and current working directory.
- Terminal tabs with renaming, colors, reordering, duplicate, split panes, and per-pane resize persistence.
- Search in terminal scrollback with regex and case options.
- Configurable scrollback, font, cursor style, bell behavior, copy-on-select, and right-click behavior.
- Command decoration showing success/failure and duration; rerun command action.
- Clickable link/path detection upgrades: line ranges, symbol anchors, URL schemes, and safe confirmation for non-http schemes.
- Terminal environment diagnostics and shell startup error hints.
- WSL and remote shell profile support with clear filesystem boundary warnings.
- Process tree cleanup and exit confirmation when closing terminals with running jobs.
- Paste safety: multiline paste confirmation option and bracketed-paste correctness.

### Tasks and runners

- Task definitions in workspace settings with name, command, args, cwd, env, shell, group, and problem matcher.
- Built-in task detection for Cargo, npm/pnpm/yarn/bun, Python, Go, Maven, Gradle, .NET, CMake, Make, and common test runners.
- Problem matcher engine that converts task output into clickable diagnostics.
- Run configurations: run/debug/test/bench/lint presets with input prompts and variable substitution.
- Task history, rerun last task, background tasks with restart, and task dependency chains.
- Task output panels and notification badges when a task completes while unfocused.
- Pre-launch task support for debugging and test workflows.
- Configurable auto-save handling before tasks so users choose whether tasks see saved or dirty buffers.

### Quality gates

- ConPTY integration tests cover resizing, Unicode output, ANSI sequences, exit codes, shell integration markers, and cleanup.
- Shell integration works without leaking prompts or corrupting full-screen applications.
- Problem matchers are tested with real compiler output fixtures for supported ecosystems.

---

## 0.7.0 — Debugging and testing

**Goal:** let developers debug, run tests, and inspect coverage inside Nova.

**Status:** implemented in the current 0.7 development line; automated coverage is in `src/debug/`, `src/testing/`, and `src/app/{debug_ui,test_ui}.rs`, and manual checks are in [MANUAL_VERIFICATION.md](MANUAL_VERIFICATION.md).

### Debugger (DAP)

- Debug Adapter Protocol client with launch/attach configurations.
- Breakpoints: line, conditional, hit-count, logpoints, function breakpoints, and exception breakpoints.
- Stepping: continue, pause, step over/into/out, restart, stop, and run-to-cursor where supported.
- Debug sidebar with variables (lazy expansion, watch expressions, evaluate console), call stack, threads, loaded sources, and breakpoints.
- Inline values, hover evaluation, and debug console.
- Variable editing and set-next-statement where adapters support it.
- Multi-session debugging with session picker.
- Debug adapter discovery/managed install prompts, logs, and crash recovery.
- Built-in launch configuration generation for Cargo, Python, Node/TypeScript, Go, C/C++ (where a debugger is available), and .NET.
- Breakpoint persistence per workspace and source-map-aware path mapping.
- Safety confirmations for attach and privileged launch configurations.

### Testing

- Test Explorer with tree view, filters, status icons, duration, and failure details.
- Adapters/detectors for Cargo tests, pytest/unittest, Jest/Vitest, Go test, .NET test, and generic command-based test suites.
- Run/debug single test, file, folder, or full suite; rerun failed tests.
- Test output with diffable expected/actual failures and clickable stack frames.
- Code lens and editor gutter decorations for run/debug test.
- Coverage collection when the toolchain provides it, with line/branch heatmap and uncovered-lines navigation.
- Watch mode for supported test runners with debounced reruns.
- CI-oriented test reports export (JUnit XML).

### Quality gates

- DAP protocol fixtures validate breakpoints, stack traces, scopes, and evaluate requests.
- Debug sessions never hang the UI; cancellation and adapter crashes are handled cleanly.
- Test discovery and execution are deterministic across repeated runs and workspace moves.

---

## 0.8.0 — AI development partner

**Goal:** evolve the existing AI chat foundation into a deeply integrated, transparent, and safe assistant.

**Status:** core AI platform implemented (reviewed multi-file edits, context attachments, threads, provider CLIs/HTTP, cancellation/timeouts, patch conflict checks, validation/run loops, terminal risk confirmation, workspace trust gating). See README and `src/ai/` for current capabilities.

### Context and conversation

- Workspace indexing with embeddings/BM25 hybrid retrieval, respect for ignore files and size budgets, and visible index status.
- Context picker: attach files, folders, symbols, diagnostics, terminal selections, Git diffs, and test failures to a prompt.
- Conversation history, searchable threads, rename/delete, export, and per-workspace memory opt-in.
- Editable prompt templates and reusable workflows (explain, refactor, review, test, document, migrate).
- Provider abstraction supporting Copilot CLI, Qoder CLI, custom CLI providers, OpenAI-compatible HTTP endpoints, and local model servers.
- Streaming responses with cancellation, retry, timeout handling, and token/usage visibility when provider reports it.
- Model selection, temperature/context presets, and per-workspace provider overrides.
- Privacy controls: excluded paths, secret redaction preview, no-telemetry guarantee, and local-only mode.

### Editing and review

- Multi-file patch proposals with per-hunk accept/reject, edit-before-apply, and conflict revalidation.
- Inline AI actions in the editor: explain selection, fix diagnostic, generate tests, document symbol, refactor selection.
- Inline completion/ghost text as an opt-in feature with debouncing, cancellation, and explicit accept/reject keys.
- AI commit message generation from staged diff with editable preview.
- AI-assisted search/replace and code migration previews.
- Check/test-fix loops that can run approved commands, parse failures, and propose iterative fixes with full review.
- AI terminal command suggestions with risk classification and confirmation before execution.
- Safety policy engine: block writes outside workspace, protect `.git` and secrets, require approval for shell commands, and maintain an action audit log.
- Undo-aware apply flow that groups AI edits into a single undo transaction per file/workspace.

### Quality gates

- AI edits are always reviewable, never apply silently, and are rejected if files change during generation.
- Secret scanning/redaction tests run before any context reaches a remote provider.
- Provider integration tests use fixture CLIs/servers and cover malformed output, streaming errors, timeouts, and cancellation.
- Prompt-injection defenses treat file contents, diagnostics, and repository text as untrusted data.

---

## 0.9.0 — Extensibility and customization

**Goal:** make Nova extensible without compromising stability or security.

**Status:** extension platform implemented: WASM-sandboxed extensions with capabilities and limits, signed packages, marketplace catalog/download, declarative contributions (commands, keybindings, menus, themes, languages, grammars, settings, snippets, templates, status items), UI/title-bar/layout customization, and extension CLI; see [docs/EXTENSION_API.md](docs/EXTENSION_API.md).

### Extension platform

- Sandboxed extension host (WASM-first) with capability-based permissions and resource limits.
- Extension manifest, activation events, commands, keybindings, menus, settings contributions, status bar items, and configuration schemas.
- Language extension API: grammars, language configuration, LSP server registration, and formatter/linter hooks.
- Theme and icon-theme API with preview and validation.
- Snippet extension contributions and workspace template contributions.
- Extension registry/local marketplace UI with install, update, disable, uninstall, and signature verification.
- Extension security review model: requested capabilities displayed before install, workspace trust integration, and crash isolation.
- Developer mode: extension scaffolding CLI, hot reload for development, and extension logs.
- First-party extension examples and API reference documentation.

### UI customization

- Customizable layout presets, panel docking/reordering, activity bar vs. menu layout, and compact mode.
- Status bar item configuration and visibility toggles.
- Custom title bar/traffic-light-equivalent layout options and optional native menu bar.
- Per-language editor settings (tab size, word wrap, rulers, formatter, diagnostics).
- Theme editor with live preview and import/export.
- Full icon set and file-type icon mapping customization.

### Quality gates

- Extensions run out-of-process or in a sandbox; a crashing extension cannot crash the editor.
- API compatibility tests and versioned extension API contract.
- Malicious-extension test cases verify permission enforcement and filesystem/network isolation.

---

## 0.10.0 — Platform polish and hardening

**Goal:** close the gap between "feature-rich" and "trustworthy 1.0 software."

**Status:** implemented in the 1.0.0 development line: signed per-user and
per-machine MSI packaging, portable ZIP, stable/beta signed updater with
rollback and manual checks, shell integration/jump list/Open with Nova, CLI
and single-instance forwarding, crash reporter/diagnostics/logging,
accessibility and localization controls, enforced startup/typing/large-file/memory/idle/Git benchmarks, worker
threads with cancellation, multi-hour soak suite, file-system hardening,
workspace trust/allowlists, extension and update signature verification,
SBOM/dependency audit, and CI/release workflows. See `docs/` for audit notes;
partial RTL UI mirroring is implemented for the main shell chrome and Settings
navigation, while code, terminal output, Markdown preview, custom-painted
tree/list rows, and most standalone dialogs stay left-to-right and egui lacks
bidirectional text shaping (see [docs/ACCESSIBILITY.md](docs/ACCESSIBILITY.md)).

### Platform and distribution

- Signed Windows installer (MSI or MSIX) with per-user and all-users options, clean uninstall, and file associations.
- Portable ZIP build with settings stored next to the executable option.
- Auto-update channel (stable/beta) with signature verification, rollback on failed update, and manual update check.
- Start menu/taskbar integration, jump list recent files, and "Open with Nova" shell integration.
- CLI launcher (`nova <path>`, `nova --new-window`, `nova --goto file:line:col`) and single-instance forwarding.
- Crash reporter with local crash dumps, opt-in upload, and a diagnostics bundle export.
- Structured logging with redaction, log rotation, and "Copy diagnostics" command.
- Release channels and reproducible/audited release pipeline.

### Accessibility and internationalization

- Full keyboard navigation for every UI surface, including visible focus rings and logical tab order where focus is appropriate.
- Screen-reader labels, roles, and live announcements for diagnostics, tasks, chat, and terminal events.
- High-contrast themes, color-blind-safe diagnostic palettes, and configurable font scaling.
- Reduced-motion mode and animation toggles.
- Localization framework with translatable UI strings; initial translations based on community demand.
- RTL layout audit for text rendering where applicable.

### Performance and reliability

- Startup budget: warm start under 1 second and cold start target tracked in CI benchmarks.
- Memory budget and leak checks for long-running sessions with many tabs and terminals.
- Incremental rendering and syntax highlighting for very large files.
- Background indexing, search, Git status, and LSP work on worker threads with cancellation.
- Soak tests: multi-hour editing, terminal, Git, LSP restart, and AI session stress runs.
- Error-boundary strategy so subsystem failures degrade gracefully with clear user feedback.
- File-system edge cases: network drives, long paths, case-insensitive collisions, permissions, locked files, and removable drives.

### Security

- Workspace trust enforcement across tasks, debug adapters, and extensions; terminal auto-runs are **N/A** in 1.0 because Nova has no project-file/startup auto-run hook and terminal sessions are user-initiated (see [docs/THREAT_MODEL.md](docs/THREAT_MODEL.md)).
- Command execution allowlists/confirmations and environment-variable redaction in logs.
- Update signature verification and extension signature verification.
- Dependency audit process and security policy/SECURITY.md.
- Threat model and secure defaults review before 1.0.

### Quality gates

- All critical user journeys covered by automated tests and manual release checklists.
- Accessibility audit completed for editor, explorer, palette, terminal, Git, and chat.
- No open severity-1 data-loss, security, or crash bugs.
- Performance benchmarks within agreed budgets on reference hardware.
- Settings migration tested from 0.1 through current release.

---

## 1.0.0-rc and 1.0.0 — Stable release

**Status:** `Cargo.toml` is set to `1.0.0-rc.5`; unsigned prerelease
`v1.0.0-rc.5` was published from `a51d760` (including `a85342c`
development-mode polish: branch/specific-commit targeting, streamed Cargo
progress/logs, cancellation, optional `cargo check`/`cargo test`, and
previous-build restore). The rc.5 release build reports `Nova 1.0.0-rc.5`, the
full local suite passed (625 passed, 0 failed, 13 ignored), and all 7 uploaded
assets matched `SHA256SUMS.txt`/GitHub digests. The previous unsigned
prerelease `v1.0.0-rc.4` was published from `625a900` (including `e0eb55a`
Development update channel, `5a25707` LSP document-feature
UI/localization/enforced benchmark budgets, `1e046ca` idle
repaint/language-status CI fixes, and `dc5663d` expanded post-1.0 roadmap).
The earlier unsigned prerelease `v1.0.0-rc.3` was published from `1bd5deb`
(including `d5179cb` multi-server LSP and Git benchmark work plus `416443c`
GitHub Releases API rate-limit feed fallback). Push CI run
[`50752303894`](https://github.com/GmosNM/Nova---Editor/actions/runs/50752303894)
on `1e046ca` passed all three jobs (Tests and soak smoke, Dependency audit, and
Startup/typing/memory/Git/SBOM validation). Earlier run `50685262554` on
`467b39c` exposed a CI temp-path alias mismatch in the multi-server
`diagnostics_for_path` assertion (fixed with canonicalized/normalized path and
root matching plus aliased-path regression assertions), and run `50688373086`
on `5a25707` exposed language-status viewport clipping and an idle benchmark
clock reset that restarted egui animations (fixed by enlarging the panel and
keeping the benchmark clock monotonic/isolating update checks). Signed Release
workflow run `50786893660` for rc.5 failed at `Prepare signing material`
because signing secrets are unset (earlier rc.4 run `50780675897` and rc.3 run
`50684873541` failed identically). Release workflows and local release tooling
are ready;
migrations and documentation are complete locally (see
[docs/MIGRATIONS.md](docs/MIGRATIONS.md), [docs/USER_GUIDE.md](docs/USER_GUIDE.md),
[docs/TUTORIALS.md](docs/TUTORIALS.md), [docs/TROUBLESHOOTING.md](docs/TROUBLESHOOTING.md),
[docs/FAQ.md](docs/FAQ.md), [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md),
[docs/RELEASE_NOTES.md](docs/RELEASE_NOTES.md), and [CONTRIBUTING.md](CONTRIBUTING.md)).
Local rc follow-up gaps are closed: concurrent multi-server LSP support
(capability union, merged diagnostics, request routing, preferred-server
priority, broadcast sync, fixture tests) plus LSP document-feature UI (semantic
tokens, code lenses, folding ranges, document links with settings, commands,
rendering, and tests), catalog localization coverage with key-parity/duplicate/
empty-value tests, enforced typing/large-file/memory/idle benchmark budgets
and CI memory steps, and documentation consistency. Remaining rc/stable work
is tracked with evidence fields in [docs/RC_CHECKLIST.md](docs/RC_CHECKLIST.md):
tagged build with signing secrets, clean-machine install/upgrade/uninstall
runs, upgrades from every prior published release, updater rollback test,
community beta/rc soak and triage, and final performance, accessibility, and
security sign-off.

### 1.0.0-rc

- Feature freeze except release blockers.
- Complete settings, keybinding, workspace, and extension API migrations.
- Documentation refresh: user guide, tutorials, troubleshooting, FAQ, architecture notes, and CONTRIBUTING/SECURITY docs.
- Installer/update end-to-end tests on clean Windows machines and upgrade tests from every prior release.
- Community beta/rc soak period with crash and issue triage.
- Final performance, accessibility, and security sign-off.

### 1.0.0 definition of done

Nova 1.0 ships when all of the following are true:

- **Stable editing core:** no known data-loss bugs; undo, files, encodings, sessions, and large files are thoroughly tested.
- **Reliable language intelligence:** LSP works across supported languages with crash recovery, concurrent multi-server support, complete diagnostics UX, and document features (semantic tokens, code lenses, folding ranges, document links) implemented and fixture-tested.
- **Complete developer loop:** edit, navigate, search, run tasks, debug, test, inspect Git changes, and use AI assistance without leaving Nova.
- **Trustworthy AI:** all AI edits are reviewable, cancellable, workspace-scoped, and protected from stale-file application; context redaction and prompt-injection defenses are tested.
- **Extensible:** a documented sandboxed extension API with themes, languages, commands, and settings contributions.
- **Safe distribution:** signed installer, verified updates, portable mode, CLI/file associations, crash diagnostics, and clear release notes.
- **Accessible and themeable:** keyboard-complete workflows, screen-reader labels, high-contrast themes, and localization infrastructure with built-in catalogs covering the Settings shell, LSP document-feature controls, accessibility/release controls, and selected command labels plus key-parity tests.
- **Performance under budget:** measured startup, typing, memory/idle, search, Git, and large-file performance meet published targets, enforced by assertions in the four typing/large-file benchmarks, memory/idle benchmarks, and `git_operations_latency_benchmark` (see `docs/QUALITY_GATES.md` and `BENCHMARKS.md`).
- **Documented and supported:** user documentation, release notes, migration guides, security policy, and issue-reporting workflow are in place.
- **Quality signal:** automated tests, enforced benchmark tracking, soak testing, catalog parity checks, and release checklists are consistently green once external gates are recorded.

## Post-1.0 roadmap

The 1.0 platform is the base; the next releases deepen daily-driver quality,
local development workflows, language intelligence, extensibility, remote
work, platform coverage, and team features. Release order is priority order,
but workstreams may overlap.

### Immediate: finish the 1.0 release gates

Do not start new feature scope until the external items in
[docs/RC_CHECKLIST.md](docs/RC_CHECKLIST.md) are recorded:

- Configure release signing secrets and complete the signed release workflow
  (Authenticode, update manifests, MSIs, portable ZIP, SBOM, checksums).
- Run the clean Windows 10/11 VM install/upgrade/uninstall matrix and the
  controlled updater rollback reproducer.
- Run the 7200 s soak suite and record performance/accessibility/security
  sign-off evidence.
- Deploy the uninstall-feedback endpoint and finish the remaining release
  notes/issue-triage checks.
- Tag and publish **1.0.0 stable**; only release blockers go into this window.

### 1.0.x — Stabilization and development-mode polish

**Goal:** make the released editor dependable and make local iteration fast.

**Status:** the development-mode polish items below are implemented on `main`
and included in `v1.0.0-rc.5` (`a85342c`/`a51d760`) with automated coverage:
branch/commit target selection, streaming build progress/logs with cancellation,
optional `cargo check`/`cargo test`, and one-click previous-executable restore
through the existing health-check/rollback backup. Remaining 1.0.x work is
stabilization fixes and soak triage.

- Development channel upgrades: choose a branch or specific commits, cancel a
  running Cargo build, show build progress/logs, and optionally run
  `cargo check`/tests before staging.
- Keep the previous development executable available for one-click rollback
  alongside the normal update health-check/rollback path.
- Fix crashes, data-loss reports, update failures, and accessibility issues
  found during the 1.0 soak; keep diagnostics and crash reports actionable.
- Tighten startup, typing, memory, and Git budgets with regression tests for
  every fixed performance issue.

**Exit criteria:** no open severity-1 data-loss/security/crash issues; all
automated suites, short soak smoke, and release checks green; development-mode
workflow verified end to end on Windows.

### 1.1.0 — Navigation and workspace intelligence

**Goal:** make large, multi-root repositories feel instantly navigable.

- Incremental workspace index for file names, symbols, references, and
  diagnostics, stored in a cache and refreshed on worker threads with
  cancellation.
- Quick Open upgrades: recent files, fuzzy ranking, preview tabs, and `@`
  symbol / `#` workspace / `:` line modes.
- Follow-cursor outline and breadcrumbs, bookmarks, call/type hierarchy panel,
  and symbol search across workspace folders.
- Multi-root workspace polish: per-root settings, include/exclude filters, file
  nesting, trust state per root, and index health/reindex controls.
- Search editor with persistent queries, include/exclude globs, regex capture
  replacements, preview-before-apply, and cross-file undo.

**Exit criteria:** navigation remains responsive on 100k-file fixtures;
index-cache invalidation and multi-root behavior are covered by tests.

### 1.2.0 — Language intelligence completion

**Goal:** close the remaining distance between Nova's LSP client and mature
editors across first-class languages.

- Managed LSP installation/update with explicit approval, offline fallback,
  server lifecycle UI, logs, restart, crash recovery, and workspace-folder
  negotiation.
- Full semantic tokens, inlay hints, code lens, folding ranges, document links,
  selection ranges, call hierarchy, and type hierarchy with settings and
  fixture coverage.
- Advanced code actions and refactors: organize imports, fix-all, source
  actions, extract/rename refactors, format range/selection, and
  preview-before-apply for every edit.
- Diagnostics triage: filter by severity/source, ignore by rule/source, related
  information, multiline spans, quick-fix menu, and problem navigation.
- First-class language profiles and tests for Rust, Python, TypeScript/
  JavaScript, Go, C/C++, C#, Java, JSON, YAML, TOML, Markdown, HTML/CSS, SQL,
  Bash, and PowerShell.

**Exit criteria:** fixture servers validate every new request/apply path;
rename/refactor edits are atomic with stale-document protection; diagnostics
stay deduplicated across restarts and multiple servers.

### 1.3.0 — Extension ecosystem and customization depth

**Goal:** let users and teams tailor Nova safely without forking it.

- Extension API v2: LSP server/formatter/linter registration hooks, debug
  adapter and task-provider contributions, richer menu/keybinding contexts,
  and a compatibility contract with fixture extensions.
- Marketplace polish: search, categories, updates, dependency/capability
  review, signature verification, offline install from package files, and
  rollback of broken updates.
- Extension developer workflow: scaffolding CLI, hot reload, extension test
  harness, performance limits, and clear logs; keep the WASM sandbox and
  malicious-extension test suite enforced.
- Theme/icon editor with live preview, import/export, per-language editor
  overrides, layout presets, and customizable status/title-bar items.
- Continue localization coverage and RTL layout work for remaining chrome and
  dialogs; document any egui shaping limitations.

**Exit criteria:** API compatibility tests pass; a crashing or malicious
extension cannot crash the editor or escape its granted capabilities.

### 1.4.0 — Remote development

**Goal:** edit and run projects on remote machines and containers from Nova.

- SSH remote workspaces and WSL/container targets with a small remote agent;
  open folders, browse files, search, edit/save, and resolve paths across the
  boundary.
- Remote terminal, LSP, debug adapter, task, and test execution routed through
  the remote agent with reconnect/resume and visible connection status.
- Port forwarding, remote environment management, connection diagnostics, and
  clear filesystem-boundary warnings.
- Workspace trust and capability confirmations extended to remote targets;
  redact credentials and remote paths from logs.

**Exit criteria:** disconnect/reconnect recovery tests pass; remote edits use
atomic saves and stale-file protection; no secrets appear in diagnostics.

### 1.5.0 — Cross-platform ports

**Goal:** bring Nova's core editing experience to macOS and Linux.

- Platform abstraction for paths, shells, terminals, file watchers, process
  cleanup, accessibility, and native menus/shortcuts.
- Linux and macOS packaging, installers/portable builds, update channels, and
  signing/notarization paths.
- CI matrix running `cargo check`, tests, and enforced startup/typing/memory
  benchmarks on Windows, Linux, and macOS.
- Platform-native shell integration and file associations where supported.

**Exit criteria:** daily editing, Git, terminal, LSP, debugging, tests, AI, and
extensions work on all three platforms; packaging is installable from clean
machines and updates verify correctly.

### 1.6.0 — Team workflows and sync

**Goal:** support collaborative teams without compromising local-first data.

- Optional end-to-end encrypted settings/snippets/templates/workspace sync with
  explicit opt-in, conflict resolution, and export/import fallback.
- PR/review integration: open pull requests, compare branches, review diffs,
  leave comments, and check CI status from Nova with provider authentication
  kept outside logs and settings files.
- Shared workspace conventions and team extension catalogs with signed
  packages and policy controls.
- Experimental live collaboration session with explicit sharing controls;
  never enabled by default.

**Exit criteria:** sync/conflict and auth-expiry tests pass; local-only mode
remains the default; no repository content leaves the machine without an
explicit user action.

### Continuous quality tracks

Every post-1.0 milestone must keep the 1.0 quality bar:

- Automated tests for new behavior, plus fixtures for external protocol and
  tool adapters.
- Enforced startup, typing, large-file, memory/idle, search, and Git benchmark
  budgets; investigate regressions before merge.
- Accessibility verification (keyboard-only, Narrator/NVDA, high contrast,
  reduced motion) and localization key parity.
- Security review for new process, network, extension, sync, or remote
  boundaries; keep dependency audits and SBOM generation current.
- Soak and crash-report monitoring after each release; no severity-1 known
  data-loss, security, or startup/editing crash issues.
