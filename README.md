# Nova

A Windows text editor written in Rust.

## Build and run

Install a Rust toolchain for Windows and the Microsoft C++ build tools and Windows SDK. From the project directory, run:

```powershell
cargo run
```

For an optimized build, use `cargo build --release`. Use `cargo test` to run the tests. These commands use your existing Rust and Cargo configuration.

The Windows release requires the Microsoft Visual C++ Redistributable (x64) and a working OpenGL driver. See [BENCHMARKS.md](BENCHMARKS.md) for measured startup, typing, and project-search performance, including current large-file limitations.

## Project layout

- `src/main.rs`: application entry point.
- `src/app/`: editor state and GUI, split into editing, input, file/session handling, dialogs, rendering, and related helpers. Editor tests are in `src/app/tests.rs`.
- `src/lsp.rs`, `src/syntax.rs`, `src/markdown.rs`: language-server integration and highlighting.
- `src/tabs.rs`, `src/search.rs`, `src/settings.rs`, `src/workspace.rs`, `src/terminal.rs`: document and editor subsystems.

## Language servers

Open a supported file and its workspace. Click the LSP status at the bottom left for the current status and installation guidance. Install the named language server separately and make it available on `PATH`, then restart the editor. For Rust installations managed by rustup, `rustup component add rust-analyzer` installs the Rust server. Project indexing can take time.

Completion, signature help, rename, references, formatting and code actions depend on the language server and its capabilities. Use Alt+Shift+F to format and Ctrl+. for code actions. Actions with direct edits apply immediately; actions marked resolvable are resolved through the server (for example, quick fixes that compute edits on demand). Rename opens a preview of every affected file before applying changes, and refuses to apply if documents changed while the preview was open. Use F12 for go to definition, Ctrl+Shift+M for document symbols, and Ctrl+T for workspace symbols. The most severe diagnostic appears after its line when space permits. Current-file LSP diagnostics are also echoed to the integrated terminal as colored, clickable `path:line:column` entries whenever they change, and when the current file gains new LSP errors Nova opens AI chat and requests a reviewed fix automatically (deduplicated per error set and waiting while AI is busy); disable **Auto-fix LSP errors with AI in chat** in chat to use the terminal display only. Open **Language: Workspace diagnostics** from the command palette or click the issue count to see reported issues across the open workspace. Only diagnostics published by language servers are shown; unopened files may not be analyzed.

## Navigation and settings

Use Ctrl+F for find and replace, Ctrl+G for go to line, Ctrl+P for quick open, and the Recent button for previously opened files and workspaces. The search bar has toggles for case sensitivity (`Aa`), whole-word matching (`ab`), and regular expressions (`.*`). Ctrl+G jumps to a line; Alt+Z toggles word wrap. Ctrl+Shift+P opens the searchable command palette; use the arrow keys and Enter to choose an action. Settings lets you change the theme, font size, autosave, terminal shell profile and configurable shortcuts.

Editor shortcuts: Ctrl+Alt+Up/Down adds a cursor above or below, Ctrl+click adds or removes a cursor at the clicked position, Esc clears extra cursors, Ctrl+Shift+D duplicates the current or selected lines, Alt+Up/Down moves the current or selected lines, and the configured comment shortcut toggles line comments (Alt+Shift+F formats when an LSP is active).

For AI chat, install [GitHub Copilot CLI](https://docs.github.com/en/copilot/how-tos/copilot-cli/set-up-copilot-cli/install-copilot-cli) or [Qoder CLI](https://docs.qoder.com/cli/installation). In Settings, select GitHub Copilot or Qoder, set the command to the CLI executable if needed, and click **Sign in with GitHub** or **Sign in with Qoder**. Authorize in your browser; Settings shows the result and any CLI output. For Qoder, after sign-in Nova also runs `qoder status` to fetch your account details, and **Fetch account info** can refresh them at any time; only recognized account fields are shown, never tokens. Each CLI manages its own credentials; Nova does not store them. Existing Copilot/GitHub or `QODER_PERSONAL_ACCESS_TOKEN` environment tokens may take precedence. Save settings to use the configured command for chat.

AI requests run in a background process without opening a console window. Qoder requests use print mode with tools disabled so the CLI only returns text. The entire current buffer and cursor location are sent, along with an open workspace's file list and as many text file contents as fit in the prompt budget; selected-code focus also supplies the selected range. Oversized current files or prompts are rejected rather than sent partially, and omitted workspace files are listed without contents. While a request is running, the provider's reasoning updates stream into the AI chat, and the completed thinking is kept as a Thinking entry. Responses use a small JSON action protocol: chat answers, proposed edits (complete updated file), new workspace files, workspace writes (create or replace multiple files), or a request to run the current file with approval. For edits, Nova previews additions in green and removals in red in the original file tab; workspace writes show a multi-file diff in the editor area. **Apply changes** replaces the file buffer or writes the reviewed workspace files and can be undone for open tabs; **Keep original** discards the proposal. Explorer and Git status refresh after AI file writes. If a file or workspace changed since the request, discard the proposal and request a new edit. AI workspace writes are limited to relative paths inside the open workspace and cannot modify `.git` or files whose contents were omitted from the request.

After an AI edit is accepted, Nova saves that file and offers a build/check command in chat. Approve or skip it; the optional auto-approval checkbox lasts only for the current session. Build commands can execute project scripts, modify files, or download dependencies. Nova shows captured output and sends failed diagnostics to the AI to propose another reviewed fix for the current file; it does not edit other files. Other modified tabs must be saved first; results are rejected if the edited file or workspace changes. Checks time out after two minutes. Automatic detection covers Cargo, Go, npm build scripts, TypeScript with a local compiler, Maven, Gradle, .NET, configured CMake builds, and syntax checks for Python, JavaScript, PHP, Ruby, Lua and Bash. For other projects, configure a build/check command in Settings; it runs in PowerShell in the workspace root. Do not put credentials in this command.

Close tabs using their × button or Ctrl+W. Modified tabs offer Save, Discard, or Cancel; saving an untitled tab opens a file picker. Use Ctrl+Shift+S or **File: Save As** in the command palette to save under another name.

In Settings, choose the indentation width (1–8 spaces) and disable **Vim editing mode** for direct typing without switching modes. Right-click Explorer entries to create files or folders, rename, or permanently delete files and empty folders. Close affected tabs before renaming. Deleting closes affected unmodified tabs automatically; save or close modified affected tabs first.

The welcome screen explains the basics on first launch; reopen it from **Help: Welcome and shortcuts** in the command palette. Command palette entries show configured shortcuts. Press F6 to switch focus between Explorer and the editor, and use Tab and Enter to navigate Explorer controls.

Use Ctrl+Shift+V or **Markdown: Toggle preview** to render the current Markdown buffer, including unsaved edits. Use Ctrl+\\ or **Editor: Toggle split** to view two tabs side by side. Click a line in the inactive pane to edit that file; use either pane's dropdown to choose another open tab.

The Markdown preview supports fenced and indented code blocks, task lists, basic tables, reference links, footnotes, and simple `<details>` sections. If an older version added indentation while pasting, enable **Undo old paste indentation in preview** to try to recover the view; this does not change the file and assumes the current indentation width matches the one used when pasting. Leave it off for normal Markdown. Task checkboxes are read-only. Images are shown as labeled placeholders, and other raw HTML is displayed as text; images and HTML are not loaded or executed.

Ctrl+Shift+F opens Find in Files. With a workspace open, enter a search term and replacement, then choose **Preview replacements**. Searches are case-insensitive, single-line and limited to 5,000 matches; non-UTF-8 and binary files are skipped, and files with mixed line endings cannot be replaced. Select individual matches before applying them. Open unsaved buffers are included, changed files invalidate the preview, and edits are undoable in their editor tabs. Edits are not written directly, but autosave may subsequently save them.

Quick Open, Find in Files, and replacement previews scan in the background. They respect `.gitignore`, `.ignore`, and Git exclude rules; `.git`, `target`, `node_modules`, and `.venv` are always excluded. Find in Files shows up to 500 matches from saved files; replacement previews also use open buffers.

## Git and project commands

Open **Git: Status, diff and stage** from the command palette to inspect repository-wide changes, view staged or unstaged diffs, and explicitly stage individual files. Git must be installed and available on `PATH`. Untracked files have no Git diff until staged.

The Git window also supports committing, branches, and merges. Enter a message and use **Commit staged** to commit only what is currently staged; **Stage all** stages every change including untracked files. Switch branches from the branch dropdown, or enter a name and click **Create & switch** (or press Enter) to create and switch to a new branch. Choose another local branch and click **Merge into current** to merge it into the active branch. If the merge stops with conflicts, the window shows a merge-in-progress notice and conflicted files get **Open**, **Use ours** (take and stage the current branch version), **Use theirs** (take and stage the merged branch version), and **Mark resolved** (stage a manually edited file). Resolve conflicts, stage them, then commit; **Abort merge** abandons an in-progress merge. Git actions run in the background and report errors in the window.

The bottom-right branch indicator shows the current branch and its ahead/behind counts relative to the last fetch. Click it for Git status. Explorer and tab badges show local file states: `U` untracked, `M` modified, `A` added, `D` deleted, `R` renamed, `C` copied and `!` conflicted. `↑` marks net committed file changes since the merge base with the last known upstream, not uncommitted changes. Hover for details. The dot marks unsaved editor changes. Fetch first for current remote information; these badges do not guarantee what the remote currently contains.

The **↑ Push** button pushes the current committed branch to its configured upstream after confirmation. It does not stage, commit, force-push, or include uncommitted changes. A branch without a commit or configured upstream, or a detached HEAD, cannot be pushed from this button. If authentication is required, configure Git credentials separately; failures appear in the editor. Git status refreshes in the background approximately every 15 seconds, and Explorer refresh also requests an update.

Use **Project: Run** (Ctrl+Shift+R) or **Project: Test** (Ctrl+Shift+T) to run a command visibly in a new integrated terminal at the workspace root. Cargo projects use `cargo run` or `cargo test`; npm projects use the `start` or `test` script in `package.json`. Save changes first if they should be included: these actions do not save files. Debugger support is planned for a later milestone.

## Integrated terminal

Open the terminal panel with Ctrl+` and drag its top border to resize it. Tabs opened with `+` run an interactive shell session using Windows ConPTY and a built-in terminal emulator, so you can type commands directly, answer prompts, and run full-screen or interactive tools. The default shell is Windows PowerShell; Settings lets you choose PowerShell 7, Command Prompt, Git Bash, WSL, or a custom command line. The shell tracks the panel size and resizes automatically. ANSI/VT colors, cursor movement, line editing, alternate screens, bracketed paste, and scrollback are supported. **Restart** replaces the shell with a fresh session of the configured shell in the terminal directory, **Clear** clears the screen and scrollback, and **Copy** copies the selected text or all plain-text output. **Split** shows two sessions side by side; click either pane to focus and edit it, and close a tab to stop its shell. Arrow and Tab keys stay inside the terminal (including path-completion selection) and do not move keyboard focus to toolbar or terminal buttons. Closing the panel keeps sessions available until a tab is closed, and the editor closes shells it started when it exits.

Ctrl+click a URL in terminal output to open it in the default browser, or Ctrl+click a file path (optionally with `:line` or `:line:column`) to open it in the editor at that location. Quoted paths with spaces and paths relative to the shell's working directory are supported. Hover with Ctrl held to see the clickable token underlined.

Drag in the terminal to select text. Ctrl+C, Ctrl+Shift+C, the toolbar **Copy** button, or right-click **Copy** copies the selection; with no selection, Ctrl+C interrupts the running command. Ctrl+V or Ctrl+Shift+V pastes, and right-click offers **Copy**, **Copy All**, **Paste**, **Select All**, and **Clear**. The same right-click **Cut**, **Copy**, **Paste**, and **Select All** menu is available in the editor and in text fields throughout Nova, alongside Ctrl+A and Ctrl+Shift+V.

When typing a path argument such as `cd f` or `cd src\`, the terminal suggests matching files and folders from the shell's current directory. Matches are case-insensitive, folders are listed first and completed with `\`, and paths with spaces are quoted. Use Up/Down to choose, Tab to accept, or Esc to dismiss; a single match completes immediately. If no path matches, Tab is sent to PowerShell as usual. Completion is disabled in full-screen alternate-screen programs and does not replace the first word of a command.

**Project: Run** and **Project: Test** open a new terminal tab at the workspace root and run the command there. Output streams live in the terminal, including compiler errors and progress updates; use Ctrl+C to interrupt the command, **Restart** to replace the shell, and the usual terminal selection and clipboard actions. Cargo output is colored and keeps progress updates in the console.

The Explorer shows the open workspace as a tree. Click a folder to expand or collapse it and a file to open it. Use the refresh button to see external changes and the collapse button to close all expanded folders.

Click the chevron beside a function's line number to fold or unfold its body. Folding is available for supported Rust, Python, JavaScript/TypeScript, Go, C/C++, Java and C# files. Moving or selecting into folded code reveals it; editing unfolds functions to keep the view in sync. Alt+Z toggles word wrap.

## Autosave and recovery

Autosave saves modified files only when their disk contents still match what the editor last loaded or saved. If the file changed or cannot be read, autosave leaves it alone and keeps a recovery draft. Explicit save asks before overwriting a changed or unreadable file. Restored drafts are marked modified and require review and an explicit save. Recovery drafts are saved when autosave is enabled; disabling autosave disables automatic draft recovery.
