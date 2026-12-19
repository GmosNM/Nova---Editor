# Nova

Nova is a fast, local-first text editor for Windows, written in Rust.

It combines a modern code editor, language-server intelligence, Git tools, an integrated terminal, and optional AI assistance in one lightweight app.

**Status:** active development (0.3 development line). See [ROADMAP.md](ROADMAP.md) for the plan to 1.0.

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
cargo build --release
```

## What Nova can do

### Edit code comfortably

- Tabs with pinning, preview tabs, groups, reordering, close/reopen actions, and sticky path labels
- Horizontal and vertical split views with minimize/maximize controls and layout presets
- Multi-cursor editing, undo/redo, line operations, code folding, and word wrap
- Syntax highlighting powered by Tree-sitter
- Breadcrumbs, outline sidebar, bookmarks and temporary landmarks
- Find and replace, search editor with multiline regex and capture replacement, go to line, Quick Open (`:` line, `@` symbols, `#` workspace symbols), and a searchable command palette
- Markdown preview with tables, task lists, fenced code, footnotes, and reference links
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

Nova connects to language servers (LSP) for completion, hover help, signature help, diagnostics, formatting, code actions, rename, references, definitions, and symbols.

1. Install the language server you need and make sure it is on `PATH`.
2. Open a file and its workspace.
3. Click the **LSP status** at the bottom left to check status and setup guidance.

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
- ANSI colors, scrollback, alternate screens, and clipboard support
- Path completion: type something like `cd f` or `cd src\`, then use Up/Down and Tab
- Ctrl+click URLs to open them in your browser
- Ctrl+click `path:line:column` text to open it in the editor
- Arrow and Tab keys stay in the terminal instead of moving focus to buttons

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
cargo test
```

See [BENCHMARKS.md](BENCHMARKS.md) for startup, typing, and project-search measurements, and [MANUAL_VERIFICATION.md](MANUAL_VERIFICATION.md) for the manual checks that complement the automated test suite.

### Project layout

- `src/main.rs`: application entry point
- `src/app/`: editor state, GUI, input, files, dialogs, and feature UI
- `src/settings/`: editor, AI, keybinding, terminal, task, LSP, workspace, and session settings
- `src/terminal/`: terminal emulator, PTY, rendering, input, search, and panel
- `src/workspace/`: multi-root workspace model, file filters, indexing, symbols, and path operations
- `src/tasks/`: task detection, variables, process control, and problem matchers
- `src/lsp/`: language-server client, protocol, lifecycle, and diagnostics
- `src/git/`: repository inspection, history, branches, remotes, stash, worktrees, and operations
- `src/platform/`: Windows integration, filesystem helpers, and environment path refresh
- `src/syntax.rs`, `src/markdown.rs`, `src/search.rs`, `src/tabs.rs`: highlighting, preview, search, and tab models
- `src/language.rs`, `src/app/*_tests.rs`: language helpers and domain-focused test suites
