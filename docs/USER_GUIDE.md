# Nova user guide

Nova is a local-first code editor for Windows 10/11 (x64), written in Rust.
This guide covers installing, navigating, configuring, and integrating Nova.
For quick feature highlights see [README.md](../README.md); for guided
walkthroughs see [TUTORIALS.md](TUTORIALS.md).

## Install and launch

Nova is distributed as:

- **Custom installer (`NovaSetup.exe`)** — guided per-user setup where you
  choose the install folder, data folder, optional initial workspace, extra
  user environment variables, PATH entry, right-click **Open with Nova** for
  all files and folders, file associations, Start menu/desktop shortcuts, and
  automatic updates. Setup writes `NOVA_HOME`, `NOVA_DATA_DIR`, and (when
  chosen) `NOVA_WORKSPACE` to your user environment so Nova, its terminal, and
  tasks inherit them. Use **Uninstall Nova** from Windows Apps & features or
  run `Nova.exe --uninstall` for the custom uninstaller, which asks why you
  are removing Nova and submits that feedback automatically to the GitHub
  issue tracker (when the feedback service is configured in the build).
- **Per-user MSI** — installs under `%LOCALAPPDATA%\Nova` and registers
  per-user Start menu, file associations, and "Open with Nova".
- **Per-machine MSI** — installs under `%ProgramFiles%\Nova` from an elevated
  shell and registers machine-wide associations.
- **Portable ZIP** — contains `Nova.exe`, a `Nova.portable` marker, and
  `README.txt`; data is stored in `NovaData` next to `Nova.exe`.
- **Standalone signed executable** — used as the update package.

Launch Nova normally, or from a terminal:

```powershell
Nova.exe path\to\file.rs:42:7
Nova.exe --new-window path\to\project
Nova.exe --goto path\to\file.rs:42
Nova.exe --data-dir D:\NovaData
Nova.exe --setup
Nova.exe --uninstall
```

By default, a second launch forwards files/workspaces to the existing Nova
window. Use `--new-instance` to start an independent process and `-n` /
`--new-window` to open targets in a new window. `--portable` forces portable
data storage. Run `Nova.exe --help` for the full option list.

On first run the welcome screen appears with the standard shortcuts. Reopen it
from **Help: Welcome and shortcuts** in the command palette.

## Data locations and portable mode

Default data directory: `%APPDATA%\Nova` (or `%LOCALAPPDATA%\Nova` when
`APPDATA` is unavailable). Override with `--data-dir <path>` or the
`NOVA_DATA_DIR` environment variable. `NOVA_WORKSPACE` selects a folder to
open on first launch (or whenever restored state has no workspace); explicit
CLI targets still take precedence. Portable mode uses
`<folder containing Nova.exe>\NovaData` when `--portable`, `NOVA_PORTABLE=1`,
or a `Nova.portable` marker next to the executable is present. If a portable
folder is read-only, Nova falls back to the normal per-user location.

The data directory contains:

- `config.json` — user settings (`settings_version` tracks migrations).
- `session.json`, `session.lock` — window/workspace/tab restore state.
- `backups/` — local history/backups when enabled.
- `logs/nova.log` (and rotated files) — structured JSON-line logs with
  redaction.
- `crashes/` — local crash reports and optional minidumps.
- `extensions/` — installed packages, marketplace copies, logs,
  `state.json`, `trusted_keys.json`, downloads, and dev links.
- `locales/<locale>.json` — optional user translation overrides.

Workspace-local state lives in `.nova/` inside workspace roots:
`.nova/settings.json` (workspace overrides and custom tasks/tests) and
`.nova/breakpoints.json` (saved breakpoints). Saved multi-root workspaces use
a `.nova-workspace` JSON file with `version`, `name`, `folders`, and optional
`settings`.

## Interface overview

The main shell includes:

- **Custom title bar** (optional; can be switched to native in Settings) with
  Nova branding, window controls, and layout options.
- **Top bar** with workspace name, open/save workspace actions, and tabs.
  Tab layout, navigation style (top bar, activity bar, menu bar), panel sides,
  and compact mode are configurable in **Settings > UI & icons**.
- **Explorer** on the left (or inverted side) with workspace roots, file tree,
  include/exclude filters, hidden-file toggle, nesting, icon themes, drag/drop
  move/copy, duplicate, rename, delete, and reveal active file.
- **Editor** with tabs (pinning, preview tabs, groups, reordering), split
  views, breadcrumbs, minimap, sticky scroll, outline, bookmarks, and optional
  Vim mode.
- **Right panels** for Outline, AI chat, and Debug (ordering configurable).
- **Terminal panel** with tabs, split panes, profiles, shell integration, and
  search.
- **Status bar** with LSP status, diagnostics counts, Git/workspace state,
  terminal/debug/test toggles, and update/notification hints.

Use `F6` to move focus between the Explorer and editor, `Ctrl+Shift+P` for the
command palette, and `Esc` to dismiss overlays or clear extra cursors.

## Editing

- Multi-cursor editing: `Alt+Click` adds cursors; add cursor above/below with
  `Ctrl+Alt+Up/Down`; select next occurrence and other commands are available
  in the command palette.
- Undo/redo history is grouped by typing and preserves selections; each tab
  keeps durable in-session history.
- Line operations: duplicate, move up/down, sort, deduplicate, trim
  whitespace, join/split lines, toggle comments (line and block), convert
  indentation, convert tabs/spaces, and line endings (LF/CRLF/CR).
- Selection tools: smart expand/shrink, surround selection, matching-bracket
  jump, rainbow brackets, column/box selection, case transforms, and snippets
  with tab stops/placeholders.
- Formatting and visibility: word wrap, visible whitespace/line-ending
  markers, ruler columns, indent guides, current-scope highlight, font
  family fallbacks, ligatures, line height, per-language font sizes, and
  reduced-motion controls.
- Markdown preview is provided by the bundled `nova.markdown-preview`
  extension through Nova's JavaScript host and interactive webview panels
  (`Markdown: Open Preview`, `Markdown: Open Preview to the Side`, `Markdown:
  Toggle Preview` with `Ctrl+Shift+V`, and `Markdown: Refresh Preview`). It
  renders Preview/Outline/Source tabs with a safe HTML subset: headings with
  an outline filter and jump-to-heading navigation, lists (including task-list
  checkboxes that edit the source), aligned tables, fenced and indented code
  with language labels, blockquotes, links, images, and autolinks, plus
  document stats and Refresh. Footnotes, reference-style links, scripts, and
  remote resources are not supported.
- Encodings: UTF-8, UTF-8 with BOM, UTF-16 LE/BE, and Latin-1 fallback with
  explicit decoding/re-encoding and status indication.
- Large files: files above the large-file threshold (default 64 MB, Settings)
  switch to virtualized rendering and disable expensive features.

### File safety and recovery

Saves write to a temporary sibling file and atomically replace the target
(including long paths and network/UNC paths). Failed saves keep the buffer
dirty and report the error. Autosave only overwrites when disk contents match
what Nova last loaded or saved; external changes prompt **Reload** or **Keep**
for modified buffers. Unsaved buffers and recovery drafts are journaled and
offered for review after an abnormal exit. Local history/backups can be
enabled and limited in Settings, with a restore diff view.

Read-only files are protected from accidental writes; deleting a file on disk
keeps the open tab available for save-as.

## Workspaces and trust

Open a folder, a `.nova-workspace` file, or add multiple workspace roots.
Nova supports:

- Multi-root tabs and a workspace switcher with recent/pinned workspaces.
- Saved `.nova-workspace` files (relative folders when inside the file's
  folder, otherwise absolute paths) with optional workspace settings.
- Per-workspace overrides in `.nova/settings.json` layered over user settings,
  plus workspace overrides stored in the workspace file. Unset fields inherit.
- Workspace health checks and project templates.
- Workspace trust: a newly opened workspace starts in **restricted mode**.
  Approve the trust prompt to enable project tasks, run configurations,
  debugger launches/install, AI edits/commands, and extensions requesting
  workspace/process/network capabilities. Trust is stored per canonical root
  and can be revoked.

The trust boundary is documented in [THREAT_MODEL.md](THREAT_MODEL.md).

## Navigation and search

- **Quick Open** (`Ctrl+P`): fuzzy file open. Prefix `:` to jump to a line,
  `@` for symbols in the active file, `#` for workspace symbols.
- **Go to line** (`Ctrl+G`), **document symbols** (`Ctrl+Shift+M`), and
  **workspace symbols** (`Ctrl+T`).
- **Find and replace** (`Ctrl+F`) in the active editor.
- **Find in Files** (`Ctrl+Shift+F`) with case, whole-word, regex, multiline,
  selection, open-editor, and include/exclude glob options. Preview and apply
  replacements across files, with persistent search editor history and undo.
- Workspace indexing runs incrementally in the background for fast file and
  symbol search and respects `.gitignore`-style ignore rules.

## Language intelligence (LSP)

Language support is extension-driven: enabled extensions declare language
profiles, editing metadata, TextMate grammars, and LSP server declarations,
and Nova core has no built-in language parsers or LSP server map. Bundled
first-party extensions cover Rust (`nova-rust`), Python (`nova-python`), web
and markup/data languages (`nova-web`), systems/JVM languages (`nova-systems`),
and scripting/data languages (`nova-scripting`); install or author extension
packages to add languages.

When you open a file whose language is not covered by an enabled extension,
Nova detects it from the filename/extension and shows a banner above the editor.
If the language extension is installed but disabled, the banner offers to enable
it; otherwise it matches the remote catalog's language metadata and offers to
download the extension through the normal review flow, or to search the
marketplace when no catalog entry matches. Plain-text files and suggestions you
dismiss are ignored for the session, and the status-bar language control shows
the detected language.

Nova runs external language servers declared by enabled extensions and shows
status in the lower-left **LSP** control. Install the server executable named
in the LSP status panel's setup guidance and ensure it is on `PATH`, then open
a folder/file. Features include completion, hover, signature help,
diagnostics, formatting, code actions/quick fixes, rename preview, references,
definitions, and document/workspace symbols. Semantic tokens, code lenses,
folding ranges, and document links from the server render in the editor
(toggle them under **Settings > Language servers > Document features**; use
**Language: Open document link at cursor** or Ctrl+Click and **Language: Run
code lens at cursor**). Concurrent extension-configured servers per language
are merged with capability union, merged diagnostics, and preferred-server
routing. Diagnostics also appear as clickable `path:line:column` links in the
terminal; optional auto-fix proposals open AI chat with a reviewable change.
LSP server-specific initialization options can be configured via
`lsp.server_settings` in settings.

## Git

Open **Git: Status, diff and stage** from the command palette. Nova inspects
repositories with the system `git` executable:

- status, staged/unstaged diffs, history, branches, remotes, tags, stash,
  worktrees, submodules, LFS status, and conflict actions
- stage/unstage, commit, branch create/switch/merge, and push committed
  branches to the configured upstream (with confirmation)
- credential handling is delegated to Git configuration/helpers

Ensure `git.exe` is on `PATH`.

## Terminal

Press ``Ctrl+` `` to toggle the integrated ConPTY terminal.

- Tabs and split panes, ANSI colors, scrollback, alternate screens, clipboard,
  search, and clickable URLs/paths/`path:line:column` locations.
- Shell profiles (PowerShell, PowerShell 7, cmd, Git Bash, WSL, custom) with
  per-profile arguments, working directory, environment variables, icon,
  color, remote/WSL warning, and default profile. Variables such as
  `${workspaceFolder}`, `${workspaceRoot}`, `%VAR%`, and `${env:VAR}` expand.
- Shell integration for PowerShell, cmd, Git Bash, and WSL with prompt
  markers, command boundaries, exit codes, and working-directory tracking.
- Path completion (type `cd f` or `cd src\`, then Up/Down/Tab).
- **Terminal: Environment Diagnostics** reports executable resolution, cwd,
  shell integration, profile environment keys, PATH availability, and live
  session state.
- Terminal sessions are always user-initiated; Nova 1.0 has no project-file
  or startup auto-run hook.

## Tasks, run configurations, and problem matchers

Open the **Task Center** from the command palette to manage tasks, run
configurations, output, history, and parsed problems.

- Nova detects Cargo, npm/pnpm/yarn/bun, Python, Go, Maven, Gradle, .NET,
  CMake, and Make projects automatically.
- Define tasks in workspace `.nova/settings.json` (or workspace file settings):
  `name`, `command`, `args`, `cwd`, `env`, `shell`, `group`,
  `problem_matcher`, `depends_on`, `background`.
- Run configurations support `run`, `test`, `lint`, `bench`, or `debug` kinds,
  input prompts, pre-launch tasks, and optional auto-save before tasks.
- Variables: `${workspaceFolder}`, `${file}`, `${fileBasename}`,
  `${fileDirname}`, `${input:name}`, `${env:VAR}`.
- Problem matchers parse compiler/linter output into clickable diagnostics.
- Tasks require workspace trust. `tasks.allowed_commands` can restrict
  commands by program name/stem or full command-line wildcard patterns; an
  empty allowlist permits any command after trust.

## Debugging (DAP)

Open the Debug sidebar from the status bar or run **Debug: Toggle debug
sidebar**. Nova speaks the Debug Adapter Protocol to adapters available on
`PATH` (for example `lldb-dap`, Python `debugpy`, Node, Go `dlv`, .NET).

- Launch/attach configurations (`launchConfigurations` in workspace settings)
  for Cargo, Python, Node/TypeScript, Go, C/C++, and .NET; launch config fields
  include `name`, `adapter`, `request`, `program`, `module`, `args`, `cwd`,
  `env`, `stopOnEntry`, `preLaunchTask`, `sourceMaps`, `attachPid`,
  `privileged`, `adapterArgs`, and `framework`/`mode`.
- Breakpoints: line, function, and exception filters; conditions, hit counts,
  and logpoints; persisted per workspace in `.nova/breakpoints.json`.
- Sessions: threads, call stacks, lazy variables, watches, evaluate console,
  loaded sources, adapter logs, multiple concurrent sessions with picker, and
  continue/pause/step/restart/stop/set-next-statement/run-to-cursor where
  supported.
- Attach and privileged launch configurations require confirmation; debug
  starts and adapter installation require workspace trust.

## Testing and coverage

Open **Test Explorer** from the status bar or command palette. Nova detects
Cargo, pytest/unittest, Jest/Vitest, Go test, and .NET tests, and supports
custom command suites via `test_suites` in `.nova/settings.json`
(`name`, `framework`, `command`, `args`, `cwd`, `env`, `cases`,
`coverage_command`, `coverage_args`).

Run/debug tests at test, file, folder, suite, or framework level; rerun failed
tests; inspect durations, diffs, stack frames, and captured output. Enable
**Coverage** for Cargo (`cargo llvm-cov` LCOV), Go coverprofiles, and custom
LCOV/Go coverage commands to see a heatmap. Enable **Watch** to rerun on
debounced edits, and **Export JUnit** to write `.nova/test-results.xml`.

## AI chat (optional)

AI assistance uses a user-installed CLI, not a hosted Nova account:

- GitHub Copilot CLI
- Qoder CLI

Open **Settings > AI**, choose the provider, configure the CLI command if
needed, sign in with the CLI, and save. Nova does not store provider API keys.
AI responses stream into chat; proposed file edits are shown as reviewable
diffs and applied only after approval, with stale-file and conflict checks.
Chat threads can be searched, renamed, deleted, and exported; prompt templates
and optional per-workspace memory are available, along with opt-in inline
ghost-text completion, staged-diff AI commit message generation, per-hunk
review, and an action audit log. Workspace trust gates AI commands/edits, and
prompts/context are workspace scoped with optional secret redaction and
excluded paths. Local OpenAI-compatible endpoints are available as an advanced
configuration option.

## Extensions and customization

Open the Extensions view from the command palette/top bar. Tabs cover:

- **Installed / Marketplace** — bundled examples, local marketplace sources,
  the Nova catalog (GitHub Pages + GitHub Releases, configurable catalog URL),
  category/tag filters, extension icons and screenshots, download counts,
  offline folder install, update actions, and dependency/capability review.
  Review capabilities, signature status, images, warnings, configuration
  schema, and theme colors before install.
- **Developer** — scaffold extensions, link a folder for hot reload, view
  logs, manage signing/trust, see CLI usage, and open the community
  publishing guide. Third-party developers submit signed extensions through a
  pull request under `community-extensions/` in the Nova repository; after
  review and merge, CI builds the `.novaext` release asset and publishes it in
  the catalog with a **Community** badge. Community packages keep the
  developer's signature, are never re-signed with Nova's official key, and
  require users to trust the developer's key during install review. See
  [community-extensions/README.md](../community-extensions/README.md).
- **Security** — trusted keys and unsigned-package policy.

Extensions are native `extension.json` packages (API v2) that may contribute
declarative features, sandboxed WebAssembly modules (`wasmi`), or JavaScript
entry points run in a separate Node.js extension host through `@nova/api`.
Signatures use Ed25519; untrusted signers, unsigned packages (unless explicitly
allowed), and tampered packages are rejected by policy. Privileged
capabilities require a trusted workspace. JavaScript extensions require
Node.js (bundled `node\node.exe`, embedded in standalone/installer builds and
extracted on first use, `NOVA_NODE`, `PATH`, or standard Windows installs) and can contribute commands, language features, webviews, tree views,
output channels, status bar items, terminals, dynamic tasks, and debug
configuration providers. API v2 adds categories/dependencies, debug
adapter/task-provider contributions, and validated/evaluated menu/keybinding
`when` clauses while continuing to accept API v1 manifests. See
[EXTENSION_API.md](EXTENSION_API.md) for the package contract, `@nova/api`
reference, security model, and developer CLI:

```text
Nova extension scaffold <name> [--dir <parent>]
Nova extension validate <dir> [--trusted-keys <file>]
Nova extension test <dir> [--fuel <n>] [--workspace <dir>]
Nova extension keygen [--out <file>]
Nova extension sign <dir> --key <file>
Nova extension verify <dir> [--trusted-keys <file>]
Nova extension list [registry-dir]
```

### Themes, icons, and settings UI

Settings sections include General, Appearance, Typography, Keys, AI, Language
servers, Workspace, Terminal, Files & safety, UI & icons, Languages,
Accessibility, and Diagnostics & updates. Settings can be searched, imported,
and exported. Theme options include Dark, Light, High contrast, extension
themes, and token-level color overrides; the live theme editor previews changes
and imports/exports theme-only JSON (`nova-theme.json`, `nova-theme/v1`). The
icon editor previews explorer icons live and imports/exports icon-only JSON
(`nova-icons.json`, `nova-icons/v1`). Language overrides are keyed by extension
(for example `py`, `rs`) or `*` and control tab size, wrap, rulers, formatter
(`lsp`, `extension`, `none`, or an extension id), diagnostics, and
format-on-save.

Extension `when` clauses support documented editor/resource/platform/workspace
context keys (unknown keys are falsy); extension HTTP allowlists currently
permit plain HTTP to declared hosts (prefer HTTPS hosts).

Keybindings include per-command chords and context scopes, conflict
detection, reset-to-default, and per-command reset.

## Accessibility, themes, and localization

- Visible focus rings, keyboard traversal, AccessKit roles/labels on custom
  controls, and polite live announcements for diagnostics, terminal, tasks,
  AI, and update events.
- High-contrast theme, color-blind-safe diagnostic palettes, 75–200% UI scale,
  and reduced-motion controls.
- Built-in locales: English, Spanish, French, German, Portuguese (Brazil), and
  Arabic, plus optional `<data dir>/locales/<locale>.json` overrides. Built-in
  catalogs cover the Settings shell, section titles/subtitles, accessibility
  and release controls, document-feature controls, and selected command labels;
  remaining strings fall back to English or your locale overlay.
- RTL locales mirror the main shell and Settings navigation; the code editor,
  terminal output, extension webviews/preview, Explorer rows, and most dialogs remain
  LTR in 1.0 because egui does not shape bidirectional text. See
  [ACCESSIBILITY.md](ACCESSIBILITY.md) for the audit and manual checklist.

## Updates and shell integration

- **Updates:** automatic GitHub Releases checks on startup and periodically
  every 6 hours (can be disabled in Settings > Updates; Settings > Release also
  has manual checks). By default Nova checks `GmosNM/Nova---Editor` releases
  for the selected stable/beta channel (`stable` prefers the newest stable
  release and falls back to the newest prerelease only while no stable release
  exists; `beta` accepts both), verifies `SHA256SUMS.txt` and the
  GitHub asset digest when present, and stages the x64 executable for
  installation on the next restart. Nova checks the GitHub Releases API and
  automatically falls back to the public `releases.atom` feed with direct
  release asset downloads if the API is unavailable or rate-limited. The previous executable is retained and
  restored if the staged build fails its startup health check. Custom
  Ed25519-signed manifests remain available under **Custom signed update
  manifest (optional)** for operators who prefer a private update endpoint
  (`Nova update check <manifest-url> --trusted-keys <file> --channel stable|beta`).
  Crash upload remains off by default.
- **Shell integration:** installers and `Nova --register-shell` register
  per-user file associations for common source/config extensions, "Open with
  Nova" right-click entries for any file, folder, and folder background, Start
  menu integration with AUMID `Gmos.Nova.Editor`, and jump-list recent files.
  Remove with `Nova --unregister-shell`, the custom uninstaller, or MSI
  uninstall.
- **Diagnostics:** `Nova --export-diagnostics [bundle.zip]` or **Copy
  diagnostics** in Settings exports redacted configuration and recent logs;
  crash reports are local by default and upload is opt-in with an HTTPS
  endpoint.

## Getting help

See [TROUBLESHOOTING.md](TROUBLESHOOTING.md), [FAQ.md](FAQ.md), and
[RELEASE.md](RELEASE.md). Report bugs with the repository issue templates and
include redacted logs/diagnostics. Report security issues privately using
[SECURITY.md](../SECURITY.md).
