# Tutorials

These walkthroughs use Nova's actual command palette actions, settings, and
CLI. Commands assume the repository/build being edited is open as a workspace
and, where tasks/debug/extensions need elevated behavior, that the workspace
trust prompt has been approved.

## 1. Edit, format, and recover a file

1. Launch `Nova.exe path\to\file.rs:42:7` or start Nova and open a workspace
   folder.
2. Make an edit, press `Ctrl+F` to search, and `Ctrl+H`/replace controls in
   the find bar or command palette for replacements.
3. Use `Alt+Z` to toggle word wrap, `Alt+Shift+F` to format with the active
   LSP/extension formatter, and `Ctrl+.` for quick fixes.
4. Save with `Ctrl+S` (or `Ctrl+Shift+S` for Save As). Edits are grouped in
   undo history; `Ctrl+Z`/`Ctrl+Y` undo and redo.
5. To test external-change safety, modify the same file in another program:
   a clean tab reloads; a dirty tab prompts **Reload** or **Keep**.
6. If Nova exits unexpectedly, reopen it and review the recovery draft prompt
   before saving over disk contents.

## 2. Navigate a project and search across files

1. Open the project folder (`Ctrl+Shift+O` for Open Folder / workspace).
2. Press `Ctrl+P` and type part of a filename. Prefix with `:42` to jump to a
   line, `@` for symbols in the current file, or `#` for workspace symbols.
3. Press `Ctrl+Shift+F` to open Find in Files. Try `case`, whole-word, regex,
   and include/exclude globs from the search options.
4. Preview replacements, apply them, then use the search editor/undo action if
   you need to revert a multi-file replacement.
5. Press `F6` to focus the Explorer; use the context menu to create, rename,
   duplicate, move/copy, and delete files or folders.
6. Mark important locations with `F9` bookmarks and jump between them with
   `F10`/`Shift+F10`; bookmarks persist in the session.

## 3. Get language intelligence for your language

1. Enable the extension that declares support for your language (the bundled
   `nova-rust`, `nova-python`, `nova-web`, `nova-systems`, and
   `nova-scripting` packages cover the built-in language profiles and LSP
   declarations) or install a language extension from the Marketplace, then
   install the server executable it declares (for example `rust-analyzer` for
   Rust, `pyright-langserver`/`pylsp` for Python, `typescript-language-server`
   for TypeScript, `gopls` for Go, or `jdtls` for Java) and make sure it is on
   `PATH`.
2. Open a file inside the workspace. Click the **LSP status** at the bottom
   left to see server state, errors, and setup hints.
3. Hover (`Ctrl+K` by default), complete (`Ctrl+Space`), press `F12` for
   definition, `Shift+F12` for references, `F2` to rename, and
   `Ctrl+Shift+Space` for signature help.
4. If a server needs custom initialization options, set `lsp.server_settings`
   to a JSON string in settings, for example:
   `{"rust-analyzer":{"checkOnSave":true}}`.
5. Open **Settings > Languages** to set per-extension tab size, wrap, rulers,
   formatter routing (`lsp`, `extension`, `none`, or an extension id),
   diagnostics, and format-on-save.

## 4. Create a multi-root workspace with settings and tasks

1. Open the first folder, then add a second folder through the workspace
   controls. The status/top bar shows both roots.
2. Open the workspace switcher to switch between workspace tabs, pin recent
   workspaces, or save the layout as `<name>.nova-workspace`.
3. Add workspace overrides in `.nova/settings.json` inside a root. Example:

```json
{
  "font_size": 14.0,
  "word_wrap": true,
  "tasks": [
    {
      "name": "check",
      "command": "cargo",
      "args": ["check", "--workspace"],
      "cwd": "${workspaceFolder}",
      "group": "build",
      "problem_matcher": "rustc"
    }
  ],
  "run_configurations": [
    {
      "name": "Check workspace",
      "kind": "run",
      "task": "check"
    }
  ]
}
```

4. Approve workspace trust. Open the **Task Center** from the command palette
   and run `check`. The output pane shows parsed Rust problems; task history
   and completion badges update when it finishes.
5. To restrict project task execution, add an allowlist in user settings:
   `"tasks": {"allowed_commands": ["cargo", "python*"]}`.
6. Save the workspace file from the workspace UI. The saved file records
   `version: 1`, `name`, `folders`, and optional `settings`; legacy
   unversioned files are migrated on load.

## 5. Run a Git workflow

1. Ensure `git.exe` is on `PATH` and configure credentials separately if your
   remote needs authentication.
2. Run **Git: Status, diff and stage** from `Ctrl+Shift+P`.
3. Inspect staged/unstaged diffs, stage files, write a commit message, and
   commit.
4. Create or switch branches, merge branches, and resolve conflicts from the
   conflict UI.
5. Push the committed branch. Nova asks for confirmation before contacting the
   remote; no remote credentials are stored by Nova.

## 6. Use the terminal and shell profiles

1. Press ``Ctrl+` `` to open the terminal and run a command such as
   `cargo test`.
2. Open Settings > Terminal to add a profile: choose shell, args, working
   directory, environment variables, icon, and color. Use
   `${workspaceFolder}` or `${env:VAR}` placeholders.
3. Start typing `cd s` then press Up/Down and `Tab` to test path completion.
4. Ctrl+click a `path:line:column` line in terminal output to jump to it in
   the editor (LSP diagnostics are clickable this way).
5. Run **Terminal: Environment Diagnostics** from the command palette to check
   shell resolution, working directory, shell integration, profile variables,
   and WSL/remote filesystem warnings.

## 7. Debug a program

1. Make an available debug adapter discoverable (for example `lldb-dap`,
   `debugpy`, Node's `node --inspect` adapter, `dlv`, or `.NET` debugger).
2. Open the Debug sidebar from the status bar or run **Debug: Toggle debug
   sidebar**. Use **Refresh adapters**; missing adapters show an install
   prompt with a command you can review/copy/run.
3. Define or select a launch configuration. Example for a Rust binary:

```json
{
  "launch_configurations": [
    {
      "name": "Debug app",
      "adapter": "lldb-dap",
      "request": "launch",
      "program": "${workspaceFolder}/target/debug/app",
      "args": [],
      "cwd": "${workspaceFolder}",
      "stopOnEntry": true
    }
  ]
}
```

4. Set a line breakpoint with `F9` or click the gutter; use `Alt+F9` to edit
   condition, hit count, or log message. Function breakpoints and exception
   filters are available in the Debug sidebar.
5. Start debugging with `F5` (continue/start), step with `F10`/`F11`/
   `Shift+F11`, and stop/restart with `Shift+F5`/`Ctrl+Shift+F5`.
6. Inspect threads, call stacks, variables, watches, evaluate console, and
   adapter logs. Attach and privileged configurations ask for confirmation;
   breakpoints persist in `.nova/breakpoints.json`.

## 8. Run tests and inspect coverage

1. Open **Test Explorer** from the status bar or command palette. Nova detects
   Cargo, pytest/unittest, Jest/Vitest, Go, and .NET tests.
2. Expand the tree and run a single test, file, folder, or suite. Use rerun
   failed tests to focus on failures; inspect durations, diffs, stack frames,
   and output.
3. For custom suites add `test_suites` to `.nova/settings.json` with `name`,
   `command`, `args`, `cwd`, optional `cases`, and `coverage_command` /
   `coverage_args`.
4. Enable **Coverage** to view the line/branch heatmap, and **Watch** to rerun
   the last scope on debounced edits.
5. Use **Export JUnit** to write `.nova/test-results.xml` for CI.

## 9. Ask AI for a reviewed edit

1. Install GitHub Copilot CLI or Qoder CLI and sign in using that CLI's own
   login flow.
2. Open **Settings > AI**, select the provider, set the CLI command if it is
   not on `PATH`, and save.
3. Open AI chat, ask for a focused change in the open workspace, and review
   the proposed diff. Approve only the files/edits you want; Nova revalidates
   file contents before applying to avoid stale patches.
4. Workspace trust is required for AI commands/edits. Configure excluded
   paths and redaction options if the workspace contains secrets.

## 10. Build, sign, and install an extension

1. Scaffold a package:

```powershell
Nova extension scaffold my-extension --dir .\extensions
```

2. Inspect `extensions\my-extension\extension.json` and `guest.wat`. The
   starter declares API v2 (with a `categories` entry) and exports
   `nova_alloc`, `nova_run`, `nova_format`, and `nova_lint`.
3. Validate and test the package in the sandbox, then generate a signing key
   and sign it:

```powershell
Nova extension validate .\extensions\my-extension
Nova extension test .\extensions\my-extension --fuel 40000000
Nova extension keygen --out .\nova-key.txt
Nova extension sign .\extensions\my-extension --key .\nova-key.txt
Nova extension verify .\extensions\my-extension --trusted-keys .\trusted-keys.json
```

4. Open Nova's Extensions view > Developer, link the folder for hot reload,
   and inspect logs while editing. Or copy the package into a local
   marketplace source and install it from the Extensions view after reviewing
   capabilities and signature status.
5. For a JavaScript extension, ship a native `extension.json` with
   `"apiVersion": 2`, a relative `"main"` entry point, explicit `capabilities`,
   and `require('@nova/api')` (or `import '@nova/api'`). Place the package in a
   local marketplace folder or publish it to the Nova catalog; see
   [EXTENSION_API.md](EXTENSION_API.md#javascript-extension-host-novaapi) and
   `examples/extensions/nova-rust` or `nova-python` for complete examples.
6. Use `examples/extensions/markdown-preview` to see a native webview panel
   extension, and run `Nova extension validate <dir>` / `Nova extension test
   <dir>` before publishing a `.novaext` package.

## 11. Configure, migrate, and export

1. Open Settings (`Ctrl+Shift+P` > Settings). Search for a setting, adjust
   Editor/Appearance/UI & Icons/Languages/Keybindings/Terminal/Git/AI/Release
   options, and save.
2. Keybindings: edit a command binding, review conflict warnings, set an
   optional scope, or reset one command / all commands.
3. Export settings (`nova-settings.json`) or theme-only JSON
   (`nova-theme.json`, `nova-theme/v1`) from Settings. Importing a legacy
   settings file runs the current migration path automatically.
4. Put custom translations in `<data dir>\locales\<locale>.json`; missing keys
   fall back to built-in catalogs and English.
5. Run `Nova.exe --export-diagnostics .\nova-diagnostics.zip` to prepare a
   redacted bundle for issue reports.
