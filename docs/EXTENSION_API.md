# Nova Extension API (v2) and UI Customization

Nova extensions are native packages declared by `extension.json`. They can contribute declarative UI and language features, run sandboxed WebAssembly guests in-process (`wasmi`), or run JavaScript/TypeScript code in a dedicated Node.js extension host through the modern `@nova/api` package.

Language profiles, TextMate grammars, syntax highlighting, folding, editing metadata, and LSP server declarations are extension-driven. Nova core ships no built-in language parsers or LSP server map; the bundled first-party extensions contribute the default language support, and any installed extension can add or replace it.

API v2 adds debug adapter and task-provider contributions, categories and dependencies, richer `when` clause parsing/evaluation for menus and keybindings, and an extension validation/test CLI harness. API v1 manifests remain accepted so existing Nova packages continue to load.

## Package layout and manifest

An extension is a directory containing a native `extension.json` manifest. Nova uses `extension.json` only; other ecosystems' manifests are not imported.

`extension.json` fields use camelCase:

```json
{
  "name": "my-extension",
  "publisher": "acme",
  "displayName": "My Extension",
  "description": "Example",
  "version": "1.0.0",
  "apiVersion": 2,
  "main": "./extension.js",
  "categories": ["Samples"],
  "dependencies": { "acme.base": "1.0.0" },
  "capabilities": ["ui", "workspaceRead"],
  "networkAllowlist": [],
  "activationEvents": ["onCommand:acme.hello", "onLanguage:foo"],
  "contributes": {}
}
```

### Versioned API contract

- Current API is `2` (`EXTENSION_API_VERSION`). Supported manifest versions are `1` and `2` (`SUPPORTED_EXTENSION_API_VERSIONS = [1, 2]`); newer unknown versions are rejected during review/install and manifest loading.
- Legacy explicit `apiVersion: 0` manifests are migrated to API v2 when loaded; snake_case aliases are normalized to canonical camelCase on serialization. API v1 packages load and validate unchanged apart from v2's additional validation. See [MIGRATIONS.md](MIGRATIONS.md) for the full migration policy.
- Optional `categories` (up to 6 non-empty strings of 1–64 characters) drive marketplace filtering.
- Optional `dependencies` maps extension id (`publisher.name`) to a minimum numeric version (empty string allows any installed version). Invalid ids, self-dependencies, and malformed versions are rejected; an extension with an unsatisfied dependency stays inactive until the dependency is installed and enabled (review shows per-dependency status).
- `main` must be a relative path inside the package. JavaScript entry points (`.js`, `.cjs`, `.mjs`) run in the Node.js extension host; `.wasm`/`.wat` guests run in the sandboxed WebAssembly host and are validated when invoked.
- `name` and `publisher` form the extension id `<publisher>.<name>` (lowercase). Versions are numeric `x.y.z` and compared numerically for update detection.
- Snake_case aliases are accepted for manifest fields for compatibility, but new packages should use camelCase.

### Capabilities

Capabilities are displayed during review before install and enforced by the host at runtime.

| Capability | Grants | Trust requirement |
| --- | --- | --- |
| `ui` | Commands, keybindings, menus, status bar items, configuration schema, themes, icon themes, snippets, workspace templates, webviews/tree views | Works in untrusted workspaces |
| `workspaceRead` | Read workspace files via the guest ABI or `@nova/api` (`workspace.fs`, file search/watch) inside open workspace roots | Workspace must be trusted |
| `workspaceWrite` | Create, modify, rename, or delete workspace files (requires `workspaceRead`) | Workspace must be trusted |
| `network` | Network access to hosts on the non-empty `networkAllowlist` (WASM `nova_http_get`; host APIs expose the same allowlist policy) | Workspace must be trusted |
| `process` | Register process-backed LSP servers/formatters/debug adapters/tasks and use extension terminals or external launchers | Workspace must be trusted |

Validation rules enforced by `ExtensionManifest::validate`:

- `workspaceWrite` without `workspaceRead` is rejected.
- `network` without `networkAllowlist` is rejected; allowlist entries must be host names (exact, `*.suffix`, or `.suffix`), with no scheme, path, whitespace, or `@`.
- LSP contributions, external language formatters, debug adapters, and task providers require `process`.
- External formatter commands are spawned directly without a shell; package-relative scripts resolve inside the installed extension directory, input/output/error sizes and a 20 s timeout are enforced.
- Keybinding and menu `when` clauses are parsed and validated; malformed expressions are rejected. See "When clauses" below.
- Debug adapter ids and task provider ids must be unique, commands/args/cwd cannot contain newlines or NULs, launch configurations require a name and `launch`/`attach` request when set, and contributed task names cannot duplicate each other.
- Categories and dependencies follow the limits above.
- Declarative contributions alone need no process capability, except debug adapters/task providers (process-backed) and external formatters/LSP.
- In an untrusted workspace, privileged capabilities are stripped and extensions that require them are not activated. Only `ui`-only extensions remain active.

### Contributions

`contributes` supports:

- `commands`: `command`, `title`, `category`, `shortcut`
- `keybindings`: `command`, `key`, `when`
- `menus`: `command`, `menu`, `group`, `when`
- `statusBar`: `id`, `text`, `tooltip`, `alignment` (`left`/`right`), `command`, `priority`
- `configuration`: object or array of `{ "title", "properties": { "<key>": { "type", "default", "description", "enum", "minimum", "maximum" } } }`
- `languages`: `id`, `label`, `extensions`, `filenames`, `lineComment`, `blockComment` (`{start, end}`), `indentStyle` (`braces`/`python`/`shell`/`ruby`/`yaml`/`sql`/`markup`/`none`), `preferTabs`, `tabSize` (1–16), `indentSize` (1–16), `bracketPairs` (`[["(", ")"]]` single-character pairs), `extraWordChars` (single non-whitespace characters), and `formatter`. Language contributions are the only source of language ids/labels, comment and indentation behavior, bracket/quote auto-closing, word selection, and formatting hints; matching files without a contribution fall back to plain text. Declarative language metadata loads from enabled extensions regardless of trust.
- `grammars`: `language`, `scopeName`, `path` (validated relative package file). Grammars are parsed at runtime by Nova's bounded TextMate JSON subset engine: `match`, `begin`/`end` with nested `patterns`, `repository` `#include` (cycle/depth guarded), `name`/`contentName`, and `captures`/`endCaptures`. Trailing positive lookahead `(?=...)` on `match` patterns is supported; invalid or unsupported patterns are skipped, files are capped at 1 MiB and patterns at 8192 bytes. Extension grammars are Nova's only syntax-highlighting source; they also enable folding for matching documents, and the syntax cache key includes the grammar fingerprint.
- `lsp`: `language`, `name`, `command`, `args`, `languageId`, `fileExtensions`, `installHint`, `installCommand` (requires `process` and a trusted workspace to launch). Nova core has no built-in server map: all server launch commands/args, document language ids, extension matching, install hints/commands, and missing-server status come from extension contributions. Multiple enabled extensions/servers may target the same language and are merged concurrently with capability union and preferred-server routing.
- `formatters`: `language`, `export` (WASM guest export, default `nova_format`)
- `externalFormatters`: `language`, `command`, `args` with `{file}`/`{language}`/`{workspace}` placeholders. Requires the `process` capability and a trusted workspace; the command receives the document on stdin and returns formatted text on stdout (8 MiB input cap, 16 MiB output cap, 20 s timeout). Package-relative executables/arguments are resolved inside the package.
- `linters`: `language`, `export` (WASM guest export, default `nova_lint`)
- `themes`: `id`, `label`, `base` (`dark`/`light`/`highContrast`), `colors` (validated `#rgb`/`#rrggbb`/`#rrggbbaa` overrides)
- `iconThemes`: `id`, `label`, `mappings` (`pattern -> badge`, badges max 4 printable characters)
- `snippets`: `language`, `prefix`, `description`, `body`
- `workspaceTemplates`: `id`, `label`, `description`, `files`, `folders` (paths validated inside workspace, size/count capped)
- `debugAdapters`: `id`, `label`, `languages`, `command`, `args`, `installHint`, `launchConfigurations` (`name`, `request` `launch`/`attach`, `program`, `args`, `cwd`, `mode`, `framework`, `console`, `stopOnEntry`). Requires `process` and a trusted workspace; active extension adapters are exposed to the Debug panel/manager, and contributed launch configurations appear as debug configurations.
- `taskProviders`: `id`, `label`, `languages`, `tasks` (`name`, `command`, `args`, `cwd`, `group`, `problemMatcher`, `dependsOn`, `background`). Requires `process` and a trusted workspace; contributed tasks are merged into the Task Center alongside detected project tasks.

Invalid manifests are rejected with all validation errors listed. Reviews show signature status, categories, dependency satisfaction, requested capabilities, warnings, configuration schema, and theme color preview.

### When clauses

Menu and keybinding `when` expressions are validated at manifest load and evaluated against live editor context before showing a menu item or dispatching a keybinding. Supported syntax:

- Boolean keys, `!`, `&&`, `||`, and parentheses; empty `when` is true.
- Comparisons: `==`, `!=`, and regex match `=~ /pattern/` (or quoted pattern); values may be unquoted words or quoted strings with backslash escapes.
- Context keys include `editorFocus`, `editorTextFocus`/`textInputFocus`, `explorerFocus`, `terminalFocus`, `inDebugMode`, `isWindows`, `isMac`/`isMacOS`, `isLinux`, `isWeb`, `workspaceFolderCount`, `hasWorkspace`, `workspaceTrusted`/`isWorkspaceTrusted`, `resourceIsInWorkspace`/`inWorkspace`, `resourceIsUntitled`/`isUntitled`, `resourceScheme`, `resourceExtname`, `resourceLanguage`, `resourceFilename`, `resourceDirname`, plus extension-defined custom keys.
- Unknown keys are falsy/absent so unsupported expressions fail closed instead of enabling items unexpectedly.

## Guest WASM ABI v1

Guest modules are instantiated fresh for every command/format/lint invocation.

### Required exports

- `memory` - linear memory.
- `nova_alloc(len: i32) -> i32` - allocate `len` bytes for host input.
- `nova_run(ptr: i32, len: i32) -> i64` - default command handler. Input is a JSON envelope:
  `{"apiVersion":2,"extension":"publisher.name","command":"...","workspace":"...","args":[],"settings":{...}}`.
  Output is plain text (shown to the user/logged).
- `nova_format(ptr, len) -> i64` - formatter hook (language contribution / formatter export). Input source text, output formatted text.
- `nova_lint(ptr, len) -> i64` - linter hook. Output must be a JSON array of `{ "line": 1, "column": 1, "severity": "warning", "message": "..." }` (max 500 diagnostics).

Return values pack output pointer and length into an `i64` as `(ptr << 32) | len`; return `0` for empty output.

### Host imports

- `env.nova_log(level, ptr, len)` - always allowed. Level 0 debug, 1 info, 2 warn, 3 error. Logs go to the extension log view/file and are capped.
- `env.nova_fs_read(path_ptr, path_len, out_ptr, out_cap) -> i32` - requires `workspaceRead` and trusted workspace. Relative paths only, canonicalized inside workspace roots; traversal, absolute paths, drive letters, `..` escape, and NUL bytes are rejected.
- `env.nova_fs_list(path_ptr, path_len, out_ptr, out_cap) -> i32` - requires `workspaceRead`; returns a JSON array of names.
- `env.nova_fs_write(path_ptr, path_len, data_ptr, data_len) -> i32` - requires `workspaceWrite` and trusted workspace, confined to workspace roots.
- `env.nova_http_get(url_ptr, url_len, out_ptr, out_cap) -> i32` - requires `network` and trusted workspace. Only plain `http://` URLs to allowlisted hosts are permitted; response size is capped.

Host functions return `0` on success, a byte count for reads/list/HTTP, or negative error codes:

- `-1` invalid arguments
- `-2` permission denied / capability or trust missing
- `-3` IO or host failure
- `-4` resource limit exceeded
- `-5` unsupported (for example HTTPS or non-allowlisted host)

### Sandbox limits and isolation

Enforced per invocation: WASM fuel metering (runaway loops trap and are reported), linear memory limit, table/element limits, cumulative filesystem/network I/O budget, response size cap, HTTP timeout, and capped log buffer. Each call uses a fresh engine/module/store so guests cannot retain state across invocations. Traps, panics in host binding, OOM, and timeouts are returned as `Err(String)` to the caller; tests verify crashes/traps/out-of-fuel do not panic the host.

## Signing and trust

Packages can be signed with Ed25519 (`ring`):

```bash
Nova extension keygen --out nova-key.txt
Nova extension sign ./my-extension --key nova-key.txt
Nova extension verify ./my-extension --trusted-keys trusted_keys.json
```

Signature metadata is stored in `extension.sig` as JSON `{ "algorithm": "ed25519", "key_id", "public_key", "signature" }`. The signature covers the SHA-256 digest of all package files sorted by relative path, excluding root `extension.sig`, `.git`, and `target`.

Nova embeds the official first-party signing anchor (`Nova Extensions`, key id `fb011b4c2e2b9bda`). Official bundled packages and catalog packages are signed with that identity and show **Signed by trusted key `Nova Extensions`** without any user trust setup. User keys in `trusted_keys.json` are merged on top of the built-in anchor.

Trust statuses:

- `SignedTrusted` - installable by default; includes packages signed by the built-in official key.
- `SignedUntrusted` - never installed unless the user explicitly trusts that signer during review (or trust key beforehand).
- `Invalid` - tampered or malformed signature; rejected.
- `Unsigned` - installable only when "Allow unsigned packages" is enabled in the extension manager review/developer flow.

Catalog builds sign official packages automatically: set `NOVA_EXTENSION_SIGNING_KEY` (the private key text produced by `Nova extension keygen`) or pass `--signing-key <file>` to `scripts/build-extension-catalog.py`. Publish builds pass `--require-signature`; pull-request builds without the secret use `--allow-unsigned`. Without an explicit key, the generator reuses and verifies an existing `extension.sig`; `--require-signature` rejects unsigned output. Signed packages and the catalog `signed: true` flag are verified before artifacts are published.

### Publishing community extensions

Third-party developers publish extensions by opening a pull request that adds a signed package folder under `community-extensions/<folder>/` (see `community-extensions/README.md` for the complete upload and signing steps). The catalog workflow builds these packages alongside the official examples:

- Community packages keep the developer's `extension.sig`. The generator never signs them with the official `NOVA_EXTENSION_SIGNING_KEY`; publish builds require a valid developer signature and reject missing, tampered, or officially-keyed community signatures. Pull-request builds without the repository secret may use `--allow-unsigned` for validation only, and publish builds fail unsigned catalog entries.
- Community packages cannot use the reserved `nova` publisher, duplicate an existing extension id (official or community), be marked `verified`/`featured` through `extension-catalog/catalog.json`, or include a private signing key string.
- Catalog entries include `community: true` and the site shows a **Community** badge. In Nova, developer-signed packages show **Signed by untrusted key `<key_id>`** until the user explicitly trusts the signer key in the review dialog (or adds it to `trusted_keys.json`).
- `.gitattributes` marks `community-extensions/**` as binary-like (`-text`) so uploaded bytes and signatures survive Git checkouts unchanged on Windows.

Registry data lives under `<Nova data dir>/extensions`:

- `installed/<publisher.name>` - installed packages
- `marketplace/` - local marketplace packages
- `logs/<id>.log` - extension logs
- `state.json` - disabled ids, saved extension configuration, and persisted dev-link paths (missing sections default cleanly when loading legacy state files)
- `trusted_keys.json` - trusted Ed25519 public keys

Updates preserve disabled state and configuration. Uninstall removes the installed directory and cleans state/dev links. If an update fails manifest validation, state persistence, or installation after staging, the previous version is restored from a retained backup and the failure is recorded in the extension log; automated regression coverage injects a broken update. Dev-linked extensions support hot reload polling (~750 ms), and the Developer tab shows logs, marketplace sources, dev links, and CLI usage.

## JavaScript extension host (`@nova/api`)

JavaScript entry points run in a dedicated Node.js child process speaking newline-delimited JSON-RPC over stdin/stdout. The runtime (transport, extension context, activation host, provider adapters, and the public API package) lives in one folder, `src/extensions/js_runtime/`, and is written into `<Nova data dir>/extensions/js_runtime/` at runtime. Each extension gets an isolated host and isolated `@nova/api` module state.

Import the API with CommonJS `require('@nova/api')` or ESM `import * as nova from '@nova/api'`:

```js
const nova = require('@nova/api');

function activate(context) {
  context.subscriptions.push(
    nova.commands.register('acme.hello', async () => {
      const name = await nova.window.showInput({ prompt: 'Your name?' });
      if (name) nova.window.info(`Hello, ${name}!`);
    }),
  );
  const item = nova.statusBar.create({ id: 'acme.status', text: 'Acme ready', command: 'acme.hello' });
  context.subscriptions.push(item);
}

module.exports = { activate };
```

### Host lifecycle and requirements

- **Node.js:** Nova resolves Node.js in this order: `NOVA_NODE`, bundled Node.js next to `Nova.exe` (`node\node.exe`, `resources\node\node.exe`, or `runtime\node\node.exe`), an embedded compressed Node.js payload in the standalone/installer executable (extracted on first use to `<data dir>\runtime\node\<digest>\node.exe`), `node` on `PATH`, then standard Windows Node.js install locations. Portable ZIP and MSI builds include `node\node.exe`, and release packaging scripts resolve Node.js automatically (`-NodePath <node.exe>` overrides). The host prepends `<extension>/node_modules` and `<extension>` to `NODE_PATH`, exports `NOVA_EXTENSION_PATH`, and passes `--allow-addons` when supported so native `.node` modules load against the host Node ABI.
- **Activation:** the host starts on demand for `onCommand:<id>`/command dispatch, `onLanguage:<id>`, `workspaceContains:<glob>`, `onStartupFinished`, and `*`. Dependencies activate first. Entry modules export `activate(context)` (and optional `deactivate()`), or export a function directly. CommonJS and ESM (`.mjs` or an `import`-based module) are both supported; ESM `@nova/api` resolution uses Node's synchronous module hooks and needs a modern Node.js release (22.15+). Extension stdout/console output is captured into extension logs so it cannot corrupt protocol frames.
- **Capabilities and trust:** host RPC calls enforce declared capabilities and workspace trust. `workspaceRead` covers workspace file reads/search/watching; `workspaceWrite` covers file mutations/edits; `process` covers terminals and process-backed integrations; `network` is host-allowlisted. Privileged capabilities keep the extension inactive until the workspace is trusted. Configuration updates validate against the contributed schema and persist to `state.json`.
- **Security model:** the JavaScript host is a separate Node.js process, not a WebAssembly sandbox. Trust-gating and the RPC layer enforce Nova capabilities and workspace confinement for APIs routed through the host, but extension JavaScript still has normal Node.js process privileges (including `fs` and `child_process`). Install and trust only extensions whose code you trust. Native WASM extensions continue to use the `wasmi` sandbox.

### `@nova/api` reference (v2.0.0)

Every namespace is available from both CommonJS `require('@nova/api')` and ESM `import '@nova/api'`.

- **Core values:** `Disposable`, `EventEmitter`, `CancellationTokenSource`, `CancellationError`, `Uri`, `RelativePattern`, `Position`, `Range`, `Selection`, `Location`, `LocationLink`, `DocumentHighlight`/`DocumentHighlightKind`, `Diagnostic`/`DiagnosticRelatedInformation`/`DiagnosticSeverity`/`DiagnosticTag`, `MarkdownString`, `SnippetString`, `ThemeColor`, `ThemeIcon`, `CompletionItem`/`CompletionItemKind`/`CompletionList`/`CompletionTriggerKind`, `Hover`, `SignatureHelp`/`SignatureInformation`/`ParameterInformation`, `DocumentSymbol`, `SymbolInformation`, `SymbolKind`, `CodeAction`/`CodeActionKind`, `CodeLens`, `TextEdit`, `WorkspaceEdit`, `DocumentLink`, `TreeItem`/`TreeItemCollapsibleState`, `FileType`, `FileChangeType`, `FileSystemError`, `FoldingRange`, `SelectionRange`, `InlayHint`/`InlayHintKind`, `SemanticTokens`/`SemanticTokensBuilder`/`SemanticTokensLegend`, `Color`/`ColorInformation`/`ColorPresentation`, `Task`/`TaskDefinition`/`TaskScope`, `TerminalExitReason`, `ConfigurationTarget`, `StatusBarAlignment`, `ViewColumn`, `ProgressLocation`, `LogLevel`, `EndOfLine`, `ExtensionMode`, `QuickPickItemKind`, `TextDocumentSaveReason`, `TextEditorRevealType`.
- **Activation context:** `subscriptions`, `extensionPath`, `extensionUri`, `manifest`, `asAbsolutePath(relative)`, `globalStoragePath`/`globalStorageUri`, `logPath`/`logUri`, `storagePath`/`storageUri`, `extensionMode`, `extension` descriptor, `workspaceState`/`globalState` (key/value `get`, `update`, `keys`), `secrets` (`get`, `store`, `delete`, `onDidChange`), and `environmentVariables` (`replace`, `append`, `prepend`, `get`, `delete`, `clear`, `forEach`, iteration).
- **`nova.commands`:** `register(id, callback, thisArg?)`, `registerEditorCommand(id, callback, thisArg?)`, `execute(id, ...args)`, `list()`. Async callbacks are awaited by the host; editor commands receive the active editor/selection.
- **`nova.window`:** `activeEditor`/`activeTextEditor`, `visibleEditors`/`visibleTextEditors`, `activeTerminal`, `terminals`, `state`; events `onDidChangeActiveEditor`, `onDidChangeVisibleEditors`, `onDidChangeSelection`, `onDidChangeVisibleRanges`, `onDidChangeEditorOptions`, `onDidChangeWindowState`; `showMessage({severity, message, detail, modal, actions})`, `info`/`warning`/`error(message, optionsOrActions)`, `showQuickPick(items, {placeholder})`, `showInput({prompt, value, placeholder})`, `showOpenDialog`/`showSaveDialog(options)`, `showDocument(documentOrUri, options)`, `withProgress(options, task)`, `setStatusMessage(text)`, `createDecorationType(options)`/`setDecorations(type, ranges)`, `createWebviewPanel(viewType, title, {viewColumn, preserveFocus, enableScripts, enableCommandUris, enableForms, retainContextWhenHidden, localResourceRoots})`, `registerWebviewViewProvider(viewId, {resolve(view, context, token)}, options?)`, and `registerTreeProvider(viewId, {children(element), item(element)}, options?)`. Webviews render through Nova's safe HTML subset renderer; scripts and remote resources are not executed or loaded. Interactive panels/views receive host messages through `webview.onDidReceiveMessage`; see "Interactive webview contract" below.
- **`nova.workspace`:** `folders`/`workspaceFolders`, `name`, `rootPath`, `remoteAuthority`, `encode(content)`/`decode(content)`, `isTrusted`/`trusted`, `documents`/`textDocuments`; events `onDidOpenDocument`, `onDidChangeDocument`, `onDidSaveDocument`, `onWillSaveDocument`, `onDidCloseDocument`, `onDidChangeConfiguration`, `onDidChangeFolders`, `onDidGrantTrust`, `onDidCreateFiles`, `onDidDeleteFiles`, `onDidRenameFiles`; `openDocument(input)`, `saveAll()`, `applyEdit(edit)`, `getConfiguration(section, scope)`, `findFiles(include, exclude, maxResults, token)`, `asRelativePath(target, includeFolder?)`, `getFolder(target)`, `watch(pattern, options)` returning `{onCreate, onChange, onDelete, dispose}`; and `workspace.fs` with `readFile`, `writeFile`, `stat`, `exists`, `readDirectory` (returns `{name, type}[]`), `createDirectory`, `delete`, `rename`, `copy`. Path APIs accept strings or `Uri` values; host calls enforce `workspaceRead`/`workspaceWrite`, workspace confinement, 4 MiB file caps, 4096-entry directory caps, and refuse deleting/renaming the workspace root.
- **`nova.languages`:** `createDiagnosticCollection(name)`, `getDiagnostics(resource?)`, `onDidChangeDiagnostics`, `match(selector, document)`, `list()`. Registration methods use modern Nova names: `registerCompletionProvider`, `registerHoverProvider`, `registerSignatureHelpProvider`, `registerDefinitionProvider`, `registerDeclarationProvider`, `registerImplementationProvider`, `registerTypeDefinitionProvider`, `registerReferencesProvider`, `registerDocumentHighlightProvider`, `registerDocumentSymbolProvider`, `registerWorkspaceSymbolProvider`, `registerCodeActionsProvider`, `registerCodeLensProvider`, `registerDocumentLinkProvider`, `registerFormattingProvider`, `registerRangeFormattingProvider`, `registerOnTypeFormattingProvider`, `registerRenameProvider`, `registerFoldingRangeProvider`, `registerSelectionRangeProvider`, `registerInlayHintsProvider`, `registerSemanticTokensProvider`, `registerSemanticTokensRangeProvider`. Trigger options accept an array of characters or `{triggerCharacters: [...]}`; semantic token registration takes a `{tokenTypes, tokenModifiers}` legend.
- **Provider method names:** implement the matching Nova verb on each provider object: `complete`, `hover`, `signatureHelp`, `definition`, `declaration`, `implementation`, `typeDefinition`, `references`, `highlights`, `documentSymbols`, `workspaceSymbols`, `codeActions`, `codeLenses`, `documentLinks`, `formatDocument`, `formatRange`, `formatOnType`, `rename`, `prepareRename`, `foldingRanges`, `inlayHints`, `semanticTokens`, `semanticTokensRange`, `selectionRanges`. Diagnostics feed the Problems UI with related information and tags and are visible to code-action providers.
- **`nova.terminals`:** `create(optionsOrName)` accepting `{name, shell, args, cwd, hidden, env, iconPath}`; `all`, `active`; events `onDidOpen`, `onDidClose`, `onDidChangeActive`, `onDidChangeState`, `onDidStartShellExecution`, `onDidEndShellExecution`, `onDidWriteData`. Terminals map to Nova PTY sessions (`show`, `hide`, `sendText`, `dispose`, rename, process/exit state). Requires `process` and workspace trust for process-backed operations.
- **`nova.output`:** `create(name, {log?: boolean})` returns a channel with `append`, `appendLine`, `write`, `line`, `replace`, `clear`, `show`, `hide`, `info`, `warn`, `error`, `debug`, `trace`, `dispose`, `logLevel` (using `nova.LogLevel`), and `onDidChangeLogLevel`. Channels appear in Nova's Output window; `error` also writes to the extension log.
- **`nova.statusBar`:** `create({id, text, tooltip, command, alignment: 'left'|'right'|1|2, priority, name, visible})` returns a status bar item with `update(patch)`, `show()`, `hide()`, and `dispose()`.
- **`nova.tasks`:** `executions`, `registerProvider(id, {tasks(token)})` (or `provideTasks`), `list(filter?)`, `execute(task)`. Dynamic tasks merge into Nova's Task Center and require `process` plus workspace trust.
- **`nova.debug`:** `activeSession`, `onDidStartSession`, `onDidTerminateSession`, `onDidChangeActiveSession`, `onDidReceiveSessionEvent`, `registerConfigurationProvider(id, {resolve(folder, config, token), resolveWithVariables(folder, config, token)})`. Debug integration bridges to Nova's debug manager and requires `process` plus workspace trust.
- **`nova.env`:** `appName`, `appRoot`, `language`, `uriScheme`, `version` (`2.0.0`), `remoteName`, `shell`, `isPortable`, `clipboard`, `openExternal(target)`.
- **Remote/WSL/SSH metadata:** JavaScript extensions run in the local host while exposing remote metadata. WSL UNC roots (`\\wsl$\<distro>\...`, `\\wsl.localhost\...`) derive `remoteName = "wsl"`, `remoteAuthority = "wsl+<distro>"`, and local/remote mappings; SSH hints derive `ssh-remote`; `NOVA_REMOTE_NAME`/`NOVA_REMOTE_AUTHORITY` override detection. `Uri.file` maps local paths under mapped roots to `nova-remote://` URIs and remote URIs map `.fsPath` back to local paths; `env.remoteName` and `workspace.remoteAuthority` expose the active metadata. This is local-host mapping, not a remote agent host yet.

### Interactive webview contract

Nova's webview renderer supports interactive HTML/CSS-subset panels and views without executing scripts or loading remote resources. Extensions build buttons, tabs, filters, checkboxes, and layouts with ordinary HTML plus `data-nova-*` attributes; Nova renders native egui controls, keeps per-panel UI state (active tabs and named inputs), and delivers actions to the extension's JavaScript host.

- **Layout classes:** `.nova-toolbar` (or `data-nova-toolbar`) lays contained controls out horizontally; `.nova-tabs` arranges tab buttons in a row; `.nova-muted` renders muted inline text. Standard headings, paragraphs, lists, tables, blockquotes, code blocks (fenced with `data-language` or `code.language-*`), inline styles/emphasis, and links render through the safe subset renderer.
- **Tabs and panels:** give tab buttons `data-nova-tab="<id>"` and `data-nova-tab-group="<group>"` (default group `main`), and panels `data-nova-tab-panel="<id>"` with the same optional group. Mark the initial tab/panel with `data-nova-active="true"` or `aria-selected="true"`. Clicking a tab updates host UI state without emitting a message unless the tab also carries `data-nova-message`.
- **Navigation actions:** `data-nova-goto-tab="<id>"` (with optional `data-nova-goto-group`) switches the active tab; `data-nova-scroll-to="<anchor>"` scrolls the panel to an element with that `id` (leading `#` accepted). Both combine with `data-nova-message` if the extension also wants an action.
- **Buttons and messages:** `data-nova-message='{"type":"refresh"}'` attaches a JSON payload; a plain string becomes a string message. If a button has no message, clicking emits `{"type":"click","label":"<button text>","id":"<data-nova-id|id|name>"}`. Every emitted object receives an `"inputs"` object containing all named input values.
- **Inputs:** text/search/checkbox inputs register state when they carry `data-nova-input="<name>"` or `name="<name>"`; `value`, `checked`, and `data-nova-checked` seed defaults. Text inputs submit their `data-nova-message` payload with `"value"` on Enter; checkboxes emit their payload with `"value": true|false` on toggle. `disabled`, `data-nova-disabled`, and `data-nova-id` work on buttons, links, and inputs.
- **Receiving host messages:** register `panel.webview.onDidReceiveMessage(listener)` on panels from `nova.window.createWebviewPanel` (or `view.webview.onDidReceiveMessage(listener)` on views from `registerWebviewViewProvider`). Host actions arrive via `webview/receiveMessage` / `webviewView/receiveMessage` and fire the listener with the message object. Update `webview.html` in response to re-render; panel and view state persists while the panel/view remains open.
- **Safe rendering limits:** scripts, style/script/svg/template contents, and remote images/resources are not loaded or executed. Images render as alt-text placeholders, and HTML is escaped in text content and attribute values. The bundled `nova.markdown-preview` extension is the reference implementation, using tabs, outline filtering, scroll-to-heading actions, and task checkboxes that apply workspace edits to the Markdown source.

## Developer mode and CLI

```bash
Nova extension scaffold my-extension --dir ./extensions
Nova extension validate ./my-extension [--trusted-keys trusted_keys.json]
Nova extension test ./my-extension [--fuel 40000000] [--workspace ./workspace]
Nova extension keygen --out nova-key.txt
Nova extension sign ./my-extension --key nova-key.txt
Nova extension verify ./my-extension --trusted-keys trusted_keys.json
Nova extension list [registry-dir]
```

- `scaffold` creates `extension.json`, `guest.wat`, and `README.md` with a valid API v2 starter (including `categories`).
- `validate` loads and migrates the manifest, validates all contributions/`when` clauses/paths, reports warnings, and checks signature status against optional trusted keys; exit code is non-zero on validation or invalid/untrusted signature errors.
- `test` validates the package and invokes its declared hooks: WASM packages run `nova_run`, formatter exports, and linter exports in the sandbox with performance limits, printing timing, fuel usage/percentage, output size, and capped guest logs (`--fuel` overrides the fuel budget, clamped 1,000–1,000,000,000; runaway loops fail via fuel exhaustion). JavaScript packages run each contributed command in the Node.js extension host with a temporary registry and workspace and print timing, output, notifications, and recent logs. Declarative-only packages pass validation without executing code.
- Link the folder from the Extensions > Developer tab to enable hot reload while editing; view logs and clear them from the Logs tab. The bundled first-party examples live in:

- `examples/extensions/nova-samples` - runnable WAT extension with commands, keybinding, menu, status bar, configuration schema, `sample` language with grammar/formatter/linter hooks, theme, icon theme, snippet, and workspace template.
- `examples/extensions/nova-rust` - first-party **Rust Tools** extension (`nova.rust`) built on Nova's Node.js extension host. Contributes the Rust language profile, TextMate grammar, and `rust-analyzer` LSP declaration, plus status bar/quick-pick commands for Cargo check, build, run, test, clippy and fmt in a reusable integrated terminal, `E####` error-code docs links, Rust macro hover help, snippets, check-on-save, and `nova.rust.*` settings.
- `examples/extensions/nova-python` - first-party **Python Tools** extension (`nova.python`) built on Nova's Node.js extension host. Contributes the Python language profile, TextMate grammar, and Pyright/basedpyright/pylsp LSP declarations, plus running the active file or selection (base64 transport), pytest, virtual-environment creation, `requirements.txt` installation, REPL, Ruff/Black formatting, format-on-save, builtin hover docs, snippets, and `nova.python.*` settings.
- `examples/extensions/nova-web` - first-party **Web Languages** extension (`nova.web`) contributing JavaScript, TypeScript, TSX, JSON, HTML, XML, CSS, and Markdown profiles, TextMate grammars, and LSP server declarations (`typescript-language-server`, `vscode-*-language-server`, `marksman`).
- `examples/extensions/nova-systems` - first-party **Systems & JVM Languages** extension (`nova.systems`) contributing C, C++, C#, Java, Go, Dart, Kotlin, and Swift profiles, TextMate grammars, and LSP server declarations.
- `examples/extensions/nova-scripting` - first-party **Scripting & Data Languages** extension (`nova.scripting`) contributing Bash, PowerShell, Ruby, PHP, SQL, YAML, TOML, Lua, Haskell, LaTeX, and INI profiles, TextMate grammars, and LSP server declarations.
- `examples/extensions/markdown-preview` - first-party **Markdown Preview** extension (`nova.markdown-preview`) using the JavaScript host and interactive webview panels. Provides Preview/Outline/Source tabs, heading filtering and outline navigation, task-list checkboxes that update the source document, aligned tables, fenced-code language labels, document stats, refresh, and safe HTML escaping.
- `extension-catalog/catalog.json` and `examples/extensions/*/extension.json` show publishable native packages with metadata, media, capabilities, and contributions.

## UI customization

Settings includes two dedicated sections:

### UI & icons

- Layout presets: Default, Focus (compact, right panels first), Classic (menu bar, explorer left), Custom.
- Explorer panel show/hide and dock side (left/right).
- Right-panel ordering (Outline, AI chat, Debug) with Up/Down controls.
- Navigation style: top bar buttons, activity bar, or menu bar. Menu bar can also be enabled independently.
- Compact mode and custom title bar styles: native, integrated custom title bar (drag + minimize/maximize/close), traffic-light buttons.
- Status bar item visibility toggles for all built-in items plus extension status bar contributions, with reset.
- Icon style: colored badges, minimal monochrome, hidden; extension icon themes dropdown; custom `pattern=badge` file-type icon mappings; built-in icon coverage for common source, config, doc, media, archive, font, lockfile and Docker/Make files.
- Icon editor: icon style (colored badges, minimal, hidden), extension icon theme selection, custom `pattern=badge` mappings, a live preview of explorer entries using the draft style/mappings, and icon-theme-only JSON import/export (`nova-icons.json` format `nova-icons/v1` with `icon_theme`, `icon_style`, `custom_icons`; aliases `iconTheme`, `iconStyle`, `customIcons`, or `ui/icon_theme` accepted on import).
- Theme editor: base theme, extension themes, per-token color overrides, live preview while editing, and theme-only JSON import/export (`nova-theme.json` format `nova-theme/v1`) in addition to full settings import/export.

### Languages

Per-language overrides keyed by file extension (for example `py`, `rs`, `md`) or `*` for all files:

- Tab size (1-16)
- Word wrap (inherit/on/off)
- Rulers (comma-separated columns 1-2000)
- Formatter (`lsp`, `extension`, `none`, or an extension id)
- Diagnostics enabled (inherit/on/off)
- Format on save (inherit/on/off)

Formatter routing at document format, selection format, and format-on-save: `none` disables formatting, `lsp` uses the active language server, `extension` uses a contributed extension formatter hook, and extension ids target a specific extension formatter. Diagnostics off suppresses LSP and extension diagnostics for matching files.

## Remote catalog and Marketplace

The Marketplace tab searches Nova's catalog hosted on GitHub Pages + GitHub Releases. It does not query third-party marketplaces or import third-party package formats.

- Toolbar controls edit the catalog URL, reset to the default, and toggle **Show images**. The catalog URL persists in `config.json` under `extensions.catalog_url` and the media preference under `extensions.show_media`.
- Default catalog URL: `https://gmosnm.github.io/Nova---Editor/extensions/index.json`. Override process-wide with `NOVA_EXTENSION_CATALOG_URL` or interactively in the Marketplace toolbar. Catalog URLs must be HTTPS on a `*.github.io` host.
- Local search, category/tag filtering, **Install from folder (offline)...**, and install/update labels remain available. Local packages with a newer version show **Update available**; remote entries with a newer version show **Download update & Review**. Installed extensions update through the same review/signature flow, and failed updates roll back to the previous version.
- Remote cards and review windows show icons and screenshots when media is enabled (images are fetched on background threads through `curl`, capped at 3 MiB, cached in memory, and only loaded from the catalog host). Cards show downloads, rating, version, categories, verified/source badges, and installed/update state.
- Review windows show categories, capability descriptions, dependency satisfaction rows (with warnings when dependencies are missing/disabled/too old), and signature/trust status; unsigned packages require opting in, untrusted signers require explicit trust, and invalid signatures are blocked.
- Catalog queries fetch JSON through `curl` (HTTPS-only, 20 s timeout, 4 MiB cap), validate `schemaVersion: 1`, reject entries with invalid ids/versions/checksums or unsupported `minApiVersion`, restrict downloads to `github.com/<owner>/<repo>/releases/download/...` or GitHub Pages URLs, and filter/search/paginate locally. Relative `icon`/`screenshots` paths resolve against the catalog URL and must stay on the catalog's GitHub Pages host. Live download counts merge from `https://api.github.com/repos/<repository>/releases?per_page=100` by release tag and asset name; when the API is unavailable the catalog's baseline `downloads` value is shown.
- Selecting "Download & Review" downloads the selected `.novaext` package on a background thread into `<Nova data dir>/extensions/downloads`, requires a valid 64-hex SHA256 checksum from the catalog, and fails before extraction on mismatch.
- `.novaext` archives are bounded ZIP files with `extension.json` at the package root. Nova's extractor accepts stored and deflated entries only, verifies CRC32, rejects encrypted entries, ZIP64, symlinks, duplicate files, traversal/absolute/Windows-reserved paths, and enforces 4096 files, 64 MiB per file, and 128 MiB total extracted limits. `node_modules` is preserved so extensions can ship bundled dependencies; `.git`/`target` are skipped.
- Downloaded packages pass through the same review window, capability/signature policy, and registry installer as local packages. Declarative contributions load, WASM guests run in the sandbox, and JavaScript entry points run in the Node.js extension host (requires Node.js and a trusted workspace for privileged capabilities). Staging directories are removed when the review is closed, installed, cancelled, or fails.
- Remote downloads require outbound HTTPS access and `curl` on `PATH`. Nova does not preinstall or vendor remote catalog extensions, so startup time and runtime cost stay tied to the extensions the user chooses to download.
- Language auto-detection: when the active file's extension/filename is not covered by an enabled extension, Nova checks disabled installed extensions first (offering **Enable**), then fetches the configured catalog once on a background thread and matches its `languages` metadata (offering **Download** through the normal review flow). If the catalog has no matching language extension, Nova offers to **Search marketplace** for the file extension. Suggestions appear in a dismissible banner above the editor and are not shown for plain-text files (`.txt`, `.text`, `.log`) or files already supported by an enabled extension. The status-bar language control shows the detected extension language name (or **Plain Text**).

### Hosting the Nova catalog

The repository ships the source metadata, gallery assets, generator, and workflow for the official catalog:

- `extension-catalog/catalog.json` - catalog name/repository/release tag, site copy, and per-extension gallery metadata (verified/featured flags, categories/tags, ratings, baseline downloads, and icon/screenshot source paths).
- `community-extensions/` - developer-submitted extension packages plus the community submission guide (`community-extensions/README.md`); packages are built from source with the developer's own `extension.sig`.
- `extension-catalog/assets/` and `extension-catalog/site/` - gallery SVGs for example extensions plus the catalog landing-page template and stylesheet.
- `python scripts/build-extension-catalog.py` (options `--out-site`, `--out-releases`, `--config`, `--examples`, `--community`, `--signing-key`, `--require-signature`, `--allow-unsigned`) scans `examples/extensions/*` for official native `extension.json` packages and `community-extensions/*` for developer submissions, builds deterministic `.{version}.novaext` ZIP archives with `extension.json` at the root into `dist/extension-releases/`, signs official packages with Ed25519 or preserves/verifies developer `extension.sig` files for community packages, verifies each archive and signature, computes SHA256 checksums, copies icons/screenshots into `dist/extension-site/extensions/`, and writes `dist/extension-site/extensions/index.json` plus the landing page, `.nojekyll`, `SHA256SUMS.txt`, release notes, and a copy of the catalog for release assets.
- Catalog schema (`schemaVersion: 1`): `{ schemaVersion, name, repository, updated, extensions: [{ id, publisher, name, displayName, description, version, categories, tags, languages, icon, screenshots, downloads, rating, ratingCount, verified, featured, signed, community, releaseTag, asset, downloadUrl, sha256, minApiVersion }] }`. `languages` lists contributed `{ id, label, extensions, filenames }` metadata used for search and auto-detection; `signed` reports whether the package carries a verified signature; `community` is `true` for developer submissions under `community-extensions/` (never signed by the official key or marked verified/featured). `downloadUrl` may be omitted when `repository`, `releaseTag`, and `asset` are supplied; Nova derives `https://github.com/<repository>/releases/download/<releaseTag>/<asset>`. Every entry must include a 64-hex `sha256`. `icon` and `screenshots` are relative to the catalog directory (for example `icons/nova.rust-icon.svg`) or absolute same-host GitHub Pages URLs.
- `.github/workflows/extensions.yml` runs on changes to `examples/extensions/**`, `community-extensions/**`, `extension-catalog/**`, or the generator, and on manual dispatch (`release_tag`, `publish_release`, `deploy_pages` inputs). Configure the repository secret `NOVA_EXTENSION_SIGNING_KEY` with the official extension private key text so publish builds sign every official package, verify developer signatures on community packages, and verify that the catalog entries are signed and contain `extension.sig`; publishing fails when the secret is missing or a package is unsigned (pull-request validation builds may build unsigned packages with `--allow-unsigned`). It uploads `.novaext` packages and checksums to the GitHub Release identified by `extensions-v1` (configurable), and deploys the site artifact to GitHub Pages. Enable GitHub Pages in repository settings with **Source: GitHub Actions** before the deploy job can publish; the release job uploads assets regardless of Pages configuration.

## First-party tests and compatibility gates

The test suite covers API contract validation (v1/v2 acceptance, legacy 0 migration, newer-version rejection, manifest schema, camelCase fields, categories/dependencies, `when` parsing/evaluation and malformed-clause rejection, debug adapter/task provider validation), sandbox permission enforcement (filesystem capability, traversal/escape rejection, write confinement, network allowlist/capability, memory/fuel limits, trapped/crashing extensions), Node.js extension host lifecycle (activation, commands, workspace file operations and confinement, configuration persistence, notifications, dynamic status items, capability denials, ESM entry points, deactivation, JavaScript test CLI, language providers, message/file dialogs and workspace folder picking, decorations, workspace edits, document feature injection, extension terminals, output channels, tree/webview providers, dynamic task providers, and debug configuration providers) when Node.js is available, signature tampering/trust policy, registry install/update/disable/uninstall/dev reload and broken-update rollback, extension CLI validate/test harness (including fuel-limited runaway rejection), theme/icon validation and import/export, Nova catalog parsing/resolution/media-host/download-count/SHA256 handling, remote image decoding (PNG/SVG) and package asset path confinement, `.novaext` extraction security/limits and end-to-end review/install, `@nova/api` CommonJS/ESM surface and remote URI mapping, bundled native example packages, and settings validation for customizations and language overrides.
