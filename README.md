# Nova

Nova is a fast, local-first text editor for Windows, written in Rust.

It combines a modern code editor, language-server intelligence, Git tools, an integrated terminal, and optional AI assistance in one lightweight app.

**Status:** 1.0.0 release candidate line. Settings/keybinding/workspace/extension migrations, documentation, release notes, issue templates, and the rc checklist are in place locally; final tagged signed build, clean-machine installer/upgrade runs, updater rollback test, public beta/rc soak, and final sign-offs remain tracked as external items in [docs/RC_CHECKLIST.md](docs/RC_CHECKLIST.md). See [ROADMAP.md](ROADMAP.md) for the full progression.

**Documentation:** [User guide](docs/USER_GUIDE.md), [tutorials](docs/TUTORIALS.md), [troubleshooting](docs/TROUBLESHOOTING.md), [FAQ](docs/FAQ.md), [architecture notes](docs/ARCHITECTURE.md), [migrations](docs/MIGRATIONS.md), [release notes](docs/RELEASE_NOTES.md), [contributing](CONTRIBUTING.md), and [security policy](SECURITY.md).

## Quick start

### Requirements

- Windows 10 or 11 (x64)
- A working OpenGL driver
- Microsoft Visual C++ Redistributable (x64) for release builds

To build from source, also install:

- A Rust toolchain for Windows
- Microsoft C++ Build Tools and the Windows SDK

### Run from source

```powershell
cargo run
```

For an optimized build:

```powershell
cargo build --locked --release
```

### Distribution and portable builds

The release workflow builds signed Windows artifacts:

- `NovaSetup.exe`, a custom GUI installer/uninstaller. Setup lets each user
  choose the install folder, data folder, optional initial workspace, extra
  user environment variables, PATH, right-click "Open with Nova" for all files
  and folders, file associations, shortcuts, and automatic updates. The custom
  uninstaller removes those integrations and asks why Nova is being removed,
  submitting feedback automatically to the GitHub issue tracker when
  `NOVA_UNINSTALL_FEEDBACK_URL` is configured (see
  `services/uninstall-feedback/`).
- Per-user and all-users MSI installers with Start menu shortcuts, clean
  uninstall, file associations, and "Open with Nova" shell integration.
- A portable ZIP containing `Nova.exe`, a `Nova.portable` marker, and
  `README.txt`; data and settings live in `NovaData` next to the executable.
- A standalone signed executable used as the update package, plus signed
  stable/beta update manifests, `SHA256SUMS.txt`, CycloneDX SBOM, dependency
  inventory, and build provenance attestation.
- Automatic updates: Nova checks `GmosNM/Nova---Editor` GitHub Releases by
  default (stable/beta channel aware), verifies the release's
  `SHA256SUMS.txt`/GitHub digest, stages the x64 executable, and installs it on
  the next restart. Custom Ed25519-signed manifests remain available under
  Settings > Updates for operators who prefer a private update endpoint.
- Development mode: select the `development` channel under Settings >
  Diagnostics & updates to check commits from a local Nova source checkout,
  target a branch or specific commit, stream Cargo build progress/logs, cancel
  a running build, optionally run `cargo check`/tests, and restore the previous
  executable for one-click rollback alongside staged restart/health checks.

Build the artifacts locally with `scripts/build-setup.ps1`,
`scripts/build-portable.ps1`, `scripts/build-installer.ps1` (requires WiX
v4/v5), `scripts/sign-release.ps1`, `scripts/new-update-manifest.ps1`,
`scripts/export-sbom.ps1`, and `scripts/write-checksums.ps1`. See
[docs/RELEASE.md](docs/RELEASE.md).

## Command line

```text
Nova.exe [path[:line[:column]] ...]
Nova.exe --new-window <path>
Nova.exe --goto <path:line[:column]>
Nova.exe --new-instance
Nova.exe --portable
Nova.exe --data-dir <path>
Nova.exe --setup
Nova.exe --uninstall
Nova.exe --export-diagnostics [bundle.zip]
Nova.exe --register-shell
Nova.exe --unregister-shell
Nova.exe --help
Nova.exe --version
```

`-n`/`--new-window` and `--goto` forward to an existing instance by default
(single-instance mode); `--new-instance` starts a separate process. The
`Nova update` CLI manages update keys, manifest signing/verification, and
update checks; `Nova extension` provides extension packaging/validation
commands.

## Platform, accessibility, and reliability

- **Updates:** automatic GitHub Releases checks on startup and every 6 hours
  (stable/beta channels, `SHA256SUMS.txt`/GitHub digest verification, staged
  executable with startup health check and rollback) plus optional custom
  Ed25519-signed manifests. Manual checks remain available in Settings.
- **Shell integration:** per-user file associations for 27 source/config
  extensions, "Open with Nova" context menus for any file, folder, and folder
  background, Start menu/taskbar integration with AUMID `Gmos.Nova.Editor`,
  jump list recent files, and Open with Nova.
- **Diagnostics:** structured JSON-line logs with redaction and rotation,
  local crash reports with optional minidump, opt-in HTTPS crash upload,
  diagnostics bundle export, and **Copy diagnostics**.
- **Security:** workspace trust gates tasks, AI commands, debug adapters, and
  privileged extension capabilities; task command allowlists; Ed25519
  extension signatures and WASM sandbox; see [SECURITY.md](SECURITY.md) and
  [docs/THREAT_MODEL.md](docs/THREAT_MODEL.md).
- **Accessibility and i18n:** keyboard focus rings, screen-reader roles and
  live announcements, high-contrast theme, color-blind-safe diagnostic
  palettes, 75–200% UI scaling, reduced-motion toggles, built-in translations
  for English, Spanish, French, German, Portuguese (Brazil), and Arabic with
  user locale overlays. See [docs/ACCESSIBILITY.md](docs/ACCESSIBILITY.md).
- **Quality:** CI runs locked checks, the full test suite, short soak smoke,
  `cargo audit`, startup, enforced typing/large-file/memory/idle, and Git
  benchmarks, and SBOM validation. See [docs/QUALITY_GATES.md](docs/QUALITY_GATES.md),
  [docs/DEPENDENCY_AUDIT.md](docs/DEPENDENCY_AUDIT.md), and
  [BENCHMARKS.md](BENCHMARKS.md).

## What Nova can do

### Edit code comfortably

- Tabs with pinning, preview tabs, groups, reordering, close/reopen actions, and sticky path labels
- Horizontal and vertical split views with minimize/maximize controls and layout presets
- Multi-cursor editing, undo/redo, line operations, code folding, and word wrap
- Syntax highlighting powered by extension-contributed TextMate grammars and language profiles
- Language support, editing metadata, and LSP server declarations come from enabled extensions; Nova bundles first-party packages for Rust, Python, Web, Systems, and Scripting languages
- Breadcrumbs, outline sidebar, bookmarks and temporary landmarks
- Find and replace, search editor with multiline regex and capture replacement, go to line, Quick Open (`:` line, `@` symbols, `#` workspace symbols), and a searchable command palette
- Markdown preview provided by the bundled `nova.markdown-preview` extension via the JavaScript host and webview panels (interactive Preview/Outline/Source tabs, heading filter, task-list toggles, tables, fenced code, blockquotes, safe HTML subset)
- Built-in welcome guide and configurable shortcuts

### Work with projects

- Multi-root workspaces, saved `.nova-workspace` files, workspace trust, and per-workspace settings overrides
- Workspace switcher, recent workspaces with pinning, project templates, and a workspace health check
- Browse projects in the Explorer with hidden-file toggles, include/exclude filters, nesting rules, custom icons, multi-select, drag-and-drop move/copy, duplicate, and reveal active file
- Create, rename, and delete files and folders from the Explorer right-click menu
- Search across files with case, whole-word, regex, multiline, selection, open-editor, and include/exclude glob options
- Preview, conflict-check, apply, and undo replacements across files with a persistent search editor
- Incremental workspace indexing for fast Quick Open and symbol search
- Run and test projects in the integrated terminal

### Get language help

Language profiles, TextMate grammars, and language server declarations are extension-driven. Nova bundles first-party `nova-rust`, `nova-python`, `nova-web`, `nova-systems`, and `nova-scripting` packages covering Rust, Python, JavaScript/TypeScript, JSON, HTML/XML/CSS/Markdown, C/C++/C#/Java/Go/Dart/Kotlin/Swift, and Bash/PowerShell/Ruby/PHP/SQL/TOML/YAML/INI/Lua/Haskell/LaTeX; install marketplace extensions to add more. Nova itself has no built-in language parsers or LSP server map. When you open a file whose language is not covered by an enabled extension, Nova auto-detects it and offers to enable or download the matching extension from the catalog. Third-party developers can publish signed extensions through a pull request under `community-extensions/` (see [community-extensions/README.md](community-extensions/README.md)); community packages keep the developer's signature and appear in the catalog with a **Community** badge.

Nova connects to language servers declared by extensions (LSP) for completion, hover help, signature help, diagnostics, formatting, code actions, rename, references, definitions, and symbols.

1. Enable the extension for your language and install the server it declares (for example `rust-analyzer` or `pyright`) so it is on `PATH`.
2. Open a file and its workspace.
3. Click the **LSP status** at the bottom left to check server state, setup guidance, and install commands.

LSP errors also appear in the integrated terminal as clickable `path:line:column` links. When new errors appear, Nova can open AI chat and request a reviewed fix automatically. Turn this off with **Auto-fix LSP errors with AI in chat** in chat.

### Use Git

Open **Git: Status, diff and stage** from the command palette to:

- View staged and unstaged diffs
- Stage files, commit, and switch or create branches
- Merge branches and resolve conflicts
- Push committed branches to the configured upstream

Git must be installed and available on `PATH`. Configure Git credentials separately if a push asks for authentication.

### Use the integrated terminal

Press ``Ctrl+` `` to open the terminal.

- Full interactive shell sessions with tabs and split panes
- Windows PowerShell by default; choose PowerShell 7, Command Prompt, Git Bash, WSL, or a custom shell in Settings
- Terminal profiles with per-profile environment variables, working directory, shell arguments, icon, color, remote/WSL warning, and default profile selection; `${workspaceFolder}`, `${workspaceRoot}`, `%VAR%`, and `${env:VAR}` expand in profile values
- Shell integration for PowerShell, cmd, Git Bash, and WSL with prompt markers, command boundaries, exit codes, and working-directory tracking
- ANSI colors, scrollback, alternate screens, and clipboard support
- Path completion: type something like `cd f` or `cd src\`, then use Up/Down and Tab
- Ctrl+click URLs to open them in your browser
- Ctrl+click `path:line:column` text to open it in the editor
- Arrow and Tab keys stay in the terminal instead of moving focus to buttons
- **Terminal: Environment Diagnostics** from the command palette or Terminal Manager reports executable resolution, working directory, shell integration, profile environment keys, PATH availability, remote/WSL filesystem warnings, and live session state

### Run tasks

Open the **Task Center** from the command palette to manage workspace tasks, run configurations, output, history, and parsed problems.

- Define tasks in workspace settings with command, arguments, working directory, environment, shell, group, background mode, dependencies, pre-launch tasks, and problem matcher
- Built-in detection for Cargo, npm/pnpm/yarn/bun, Python, Go, Maven, Gradle, .NET, CMake, and Make projects
- Variables such as `${workspaceFolder}`, `${file}`, `${fileBasename}`, `${fileDirname}`, `${input:name}`, and `${env:VAR}` plus dependency chains and input prompts
- Run configurations for run, test, lint, and bench workflows with optional auto-save before tasks
- Problem matchers turn compiler and linter output into clickable diagnostics for Rust, TypeScript/ESLint, Python, Go, C/C++, Java/Maven/Gradle, CMake, and MSBuild
- Task commands run inside the embedded terminal; completion badges appear when a task finishes while unfocused

### Debug code (DAP)

Open the Debug sidebar from the status bar or run **Debug: Toggle debug sidebar**. Nova starts debug adapters with the Debug Adapter Protocol, shows threads, call stacks, lazy-expanded variables, watches, an evaluate console, loaded sources, breakpoints, and adapter logs, and supports multiple concurrent sessions with a session picker.

- Launch and attach configurations generated for Cargo, Python, Node/TypeScript, Go, C/C++, and .NET when an adapter is available; **Refresh adapters** re-discovers installed adapters and missing adapters show an install prompt with a managed command you can copy or run in the terminal
- Line breakpoints, function breakpoints, and exception filters; edit line breakpoints for conditions, hit counts, and logpoints
- Continue, pause, step over/into/out, restart, stop, set-next-statement, and run-to-cursor where the adapter supports it
- Inline values, hover evaluation, variable editing, and a debug console while paused
- Breakpoints persist per workspace in `.nova/breakpoints.json`; source-map path mappings translate local breakpoint paths and adapter stack-frame paths
- Attach and privileged launch configurations require confirmation; workspace trust gates debug starts and adapter installation

### Test and measure coverage

Open the **Test Explorer** from the status bar or command palette. Run tests from the Explorer, editor code lens, or gutter markers.

- Detects Cargo tests, pytest/unittest, Jest/Vitest, Go test, and .NET tests; add generic command-based test suites in `.nova/settings.json`
- Tree grouped by framework, file, and suite with filters, status icons, durations, and failure details including expected/actual diffs, clickable stack frames, and captured output
- Run or debug a single test, file, folder, suite, or framework; rerun failed tests
- Enable **Coverage** to collect line and branch coverage from Cargo (`cargo llvm-cov` LCOV), Go coverprofiles, and custom suites that emit LCOV/Go coverage output, then inspect the heatmap in the Coverage tab and jump to uncovered lines
- Enable **Watch** to rerun the last scope after debounced workspace edits
- **Export JUnit** writes `.nova/test-results.xml` for CI systems

### Use AI chat (optional)

Install one of these command-line tools:

- [GitHub Copilot CLI](https://docs.github.com/en/copilot/how-tos/copilot-cli/set-up-copilot-cli/install-copilot-cli)
- [Qoder CLI](https://docs.qoder.com/cli/installation)

Then open **Settings**, select the provider, set the CLI command if needed, sign in, and save.

AI can answer questions, propose complete-file edits, create or update workspace files, and suggest build or check commands. Every change is shown as a reviewable diff before you apply it. Nova does not store provider credentials.

## Keyboard shortcuts

| Action | Shortcut |
| --- | --- |
| Command palette | `Ctrl+Shift+P` |
| Quick Open | `Ctrl+P` |
| Find and replace | `Ctrl+F` |
| Find in Files | `Ctrl+Shift+F` |
| Search editor | `Ctrl+Shift+H` |
| Go to line | `Ctrl+G` |
| Save As | `Ctrl+Shift+S` |
| Close tab | `Ctrl+W` |
| Reopen closed tab | `Ctrl+Shift+U` |
| Toggle bookmark | `F9` |
| Next/previous bookmark | `F10` / `Shift+F10` |
| Toggle terminal | ``Ctrl+` `` |
| Toggle split view | `Ctrl+\` |
| Toggle word wrap | `Alt+Z` |
| Format document | `Alt+Shift+F` |
| Code actions | `Ctrl+.` |
| Go to definition | `F12` |
| Document symbols | `Ctrl+Shift+M` |
| Workspace symbols | `Ctrl+T` |
| Run project | `Ctrl+Shift+R` |
| Test project | `Ctrl+Shift+T` |
| Start/continue debugging | `F5` |
| Stop / restart debugging | `Shift+F5` / `Ctrl+Shift+F5` |
| Step over / into / out | `Alt+F10` / `F11` / `Shift+F11` |
| Run to cursor | `Shift+F9` |
| Toggle / edit breakpoint | `Ctrl+F9` / `Alt+F9` |
| Add cursor above/below | `Ctrl+Alt+Up/Down` |
| Duplicate line | `Ctrl+Shift+D` |
| Move line up/down | `Alt+Up/Down` |
| Switch Explorer/editor focus | `F6` |
| Clear extra cursors | `Esc` |

All shortcuts can be reviewed through the command palette.

## Tips and troubleshooting

- **Command palette:** not sure where a feature is? Press `Ctrl+Shift+P` and search for it.
- **Welcome screen:** reopen it from **Help: Welcome and shortcuts** in the command palette.
- **Language server not working:** click the LSP status at the bottom left, install the missing server, add it to `PATH`, and restart Nova.
- **Git push fails:** make sure Git is on `PATH` and credentials are configured for your remote.
- **AI chat does not start:** confirm the selected CLI is installed, the command path is correct, and you are signed in.
- **Autosave and recovery:** autosave only overwrites files when disk contents match what Nova last loaded or saved. Recovery drafts require review and an explicit save.
- **Explorer not updating:** use the refresh button in the Explorer.

## Development

Run tests:

```powershell
cargo test --locked -- --test-threads=1
```

Short soak smoke, startup benchmark, and release artifact validation:

```powershell
./scripts/run-soak.ps1 -Seconds 8 -Iterations 1
./scripts/benchmark-startup.ps1 -ExePath target/release/Nova.exe -ColdRuns 2 -WarmRuns 5
./scripts/export-sbom.ps1 -OutputPath dist/Nova-sbom.cdx.json -InventoryPath dist/Nova-dependencies.json
```

See [BENCHMARKS.md](BENCHMARKS.md) for typing, startup, and project-search
measurements, [MANUAL_VERIFICATION.md](MANUAL_VERIFICATION.md) for the manual
checks that complement the automated test suite, [docs/RELEASE.md](docs/RELEASE.md)
for signing and release steps, [docs/RELEASE_NOTES.md](docs/RELEASE_NOTES.md)
for the 1.0.0-rc/1.0.0 draft notes, [docs/RC_CHECKLIST.md](docs/RC_CHECKLIST.md)
for the tracked rc/stable sign-off checklist, [CONTRIBUTING.md](CONTRIBUTING.md)
for contributor setup and review expectations, [docs/QUALITY_GATES.md](docs/QUALITY_GATES.md)
for quality gates and soak/error-boundary details, [docs/MIGRATIONS.md](docs/MIGRATIONS.md)
for persisted-format migrations, [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md)
for module and runtime architecture, [docs/ACCESSIBILITY.md](docs/ACCESSIBILITY.md)
for the accessibility audit, and [docs/EXTENSION_API.md](docs/EXTENSION_API.md)
for the extension contract.

### Project layout

- `src/main.rs`: application entry point
- `src/app/`: editor state, GUI, input, files, dialogs, and feature UI
- `src/settings/`: editor, AI, keybinding, terminal, task, LSP, workspace, and session settings
- `src/terminal/`: terminal emulator, PTY, rendering, input, search, and panel
- `src/workspace/`: multi-root workspace model, file filters, indexing, symbols, and path operations
- `src/tasks/`: task detection, variables, process control, and problem matchers
- `src/lsp/`: language-server client, protocol, lifecycle, and diagnostics
- `src/git/`: repository inspection, history, branches, remotes, stash, worktrees, and operations
- `src/debug/`, `src/testing/`: debug adapter client and test explorer/coverage/JUnit support
- `src/extensions/`: declarative manifests, WASM sandbox, signing, marketplace, remote Nova catalog, and external tools
- `extension-catalog/`: catalog metadata, gallery assets, and GitHub Pages landing-page template for first-party extensions
- `community-extensions/`: developer-submitted extension packages and the community publishing guide
- `src/ai/`: provider CLI/HTTP integration, chat threads, workspace indexing, and patches
- `src/platform/`: Windows integration, filesystem helpers, CLI, shell integration, crash/diagnostics, logging, and updater
- `src/i18n.rs`: localization catalogs and locale/RTL helpers
- `src/syntax.rs`, `src/markdown.rs`, `src/search.rs`, `src/tabs.rs`: highlighting, preview, search, and tab models
- `src/language.rs`, `src/app/*_tests.rs`: language helpers and domain-focused test suites
- `packaging/`: WiX MSI source and portable README
- `scripts/`: release, signing, custom setup, installer, portable, SBOM, benchmark, soak, update manifest, checksum, and extension catalog packaging helpers
- `services/uninstall-feedback/`: optional Cloudflare Worker relay that creates GitHub issues from uninstaller feedback server-side
- `.github/workflows/`: CI, release, and extensions catalog (GitHub Pages + Releases) pipelines
- `docs/`: user guide, tutorials, troubleshooting, FAQ, architecture, migrations, release notes, rc checklist, security, release, threat model, accessibility, dependency audit, quality gates, and extension API documentation
