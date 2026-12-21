# Nova Extension API (v2) and UI Customization

Nova extensions are declarative packages plus optional sandboxed WebAssembly modules. They run in-process in a fresh `wasmi` sandbox per invocation with explicit capabilities, workspace confinement, resource limits, and signature verification. A crashing, trapping, or runaway extension returns an error to Nova and cannot crash the editor process.

API v2 extends the v1 contract with debug adapter and task-provider contributions, categories/dependencies, richer `when` clause parsing/evaluation for menus and keybindings, and an extension validation/test CLI harness. API v1 packages remain accepted for compatibility.

## Package layout and manifest

An extension is a directory containing either:

- `extension.json` - native Nova manifest, or
- `package.json` - VS Code-style package manifest converted by the declarative importer.

For native manifests, `extension.json` fields use camelCase:

```json
{
  "name": "my-extension",
  "publisher": "acme",
  "displayName": "My Extension",
  "description": "Example",
  "version": "1.0.0",
  "apiVersion": 2,
  "main": "guest.wat",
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
- `main` must be a relative path inside the package and point to `.wasm` or `.wat` text format. The guest is validated when invoked.
- `name` and `publisher` form the extension id `<publisher>.<name>` (lowercase). Versions are numeric `x.y.z` and compared numerically for update detection.
- Snake_case aliases are accepted for manifest fields for compatibility, but new packages should use camelCase.

### Capabilities

Capabilities are displayed during review before install and enforced by the host at runtime.

| Capability | Grants | Trust requirement |
| --- | --- | --- |
| `ui` | Commands, keybindings, menus, status bar items, configuration schema, themes, icon themes, snippets, workspace templates | Works in untrusted workspaces |
| `workspaceRead` | `nova_fs_read` and `nova_fs_list` inside trusted workspace roots | Workspace must be trusted |
| `workspaceWrite` | `nova_fs_write` inside trusted workspace roots (requires `workspaceRead`) | Workspace must be trusted |
| `network` | `nova_http_get` to hosts on the non-empty `networkAllowlist` | Workspace must be trusted |
| `process` | Register external LSP servers/formatters, debug adapters, and task providers run as separate processes | Workspace must be trusted |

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
- `languages`: `id`, `label`, `extensions`, `filenames`, `lineComment`, `blockComment`, `tabSize`, `indentSize`, `formatter`
- `grammars`: `language`, `scopeName`, `path` (validated relative package file). Grammars are parsed at runtime by Nova's bounded TextMate JSON subset engine: `match`, `begin`/`end` with nested `patterns`, `repository` `#include` (cycle/depth guarded), `name`/`contentName`, and `captures`/`endCaptures`. Trailing positive lookahead `(?=...)` on `match` patterns is supported; invalid or unsupported patterns are skipped, files are capped at 1 MiB and patterns at 8192 bytes. Contributions take precedence over built-in tree-sitter/token highlighting for matching files, and the syntax cache key includes the grammar fingerprint.
- `lsp`: `language`, `command`, `args`, `fileExtensions`, `installHint` (requires `process`)
- `formatters`: `language`, `export` (WASM guest export, default `nova_format`)
- `externalFormatters` (or VS Code opt-in `"nova": { "externalFormatters": [...] }`): `language`, `command`, `args` with `{file}`/`{language}`/`{workspace}` placeholders. Requires the `process` capability and a trusted workspace; the command receives the document on stdin and returns formatted text on stdout (8 MiB input cap, 16 MiB output cap, 20 s timeout). Package-relative executables/arguments are resolved inside the package.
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
- Context keys include `editorFocus`, `editorTextFocus`/`textInputFocus`, `explorerViewletFocus`/`filesExplorerFocus`/`explorerFocus`, `terminalFocus`, `inDebugMode`/`debugVscode`, `isWindows`, `isMac`/`isMacOS`, `isLinux`, `isWeb`, `workspaceFolderCount`, `hasWorkspace`/`workspaceFolderExists`, `workspaceTrusted`/`isWorkspaceTrusted`, `resourceIsInWorkspace`/`inWorkspace`, `resourceIsUntitled`/`isUntitled`, `resourceScheme`, `resourceExtname`, `resourceLanguage`/`editorLangId`, `resourceFilename`, `resourceDirname`, plus extension-defined custom keys.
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

Signature metadata is stored in `extension.sig` as JSON `{ "algorithm": "ed25519", "key_id", "public_key", "signature" }`. The signature covers the SHA-256 digest of all package files sorted by relative path, excluding root `extension.sig`, `.git`, `target`, and `node_modules`.

Trust statuses:

- `SignedTrusted` - installable by default.
- `SignedUntrusted` - never installed unless the user explicitly trusts that signer during review (or trust key beforehand).
- `Invalid` - tampered or malformed signature; rejected.
- `Unsigned` - installable only when "Allow unsigned packages" is enabled in the extension manager review/developer flow.

Registry data lives under `<Nova data dir>/extensions`:

- `installed/<publisher.name>` - installed packages
- `marketplace/` - local marketplace packages
- `logs/<id>.log` - extension logs
- `state.json` - disabled ids, saved extension configuration, and persisted dev-link paths (missing sections default cleanly when loading legacy state files)
- `trusted_keys.json` - trusted Ed25519 public keys

Updates preserve disabled state and configuration. Uninstall removes the installed directory and cleans state/dev links. If an update fails manifest validation, state persistence, or installation after staging, the previous version is restored from a retained backup and the failure is recorded in the extension log; automated regression coverage injects a broken update. Dev-linked extensions support hot reload polling (~750 ms), and the Developer tab shows logs, marketplace sources, dev links, and CLI usage.

## VS Code compatibility

Nova imports VS Code-style `package.json` packages on a best-effort declarative basis:

- Converted: `name`, `displayName`, `publisher`, `version`, `description` (with `package.nls.json` `%key%` localization), `activationEvents`, `categories`, `extensionDependencies`/`extensionPack`, `contributes.commands`, `keybindings`, `menus`, `configuration` (object or array), `languages` + language configuration (`lineComment`/`blockComment`/`tabSize`), `grammars` (file must exist), `snippets` (JSON files), `themes` (converted to Nova palette overrides), `iconThemes` (converted to file-icon badge mappings), and declarative status bar items.
- Nova-specific opt-ins live under `"nova"`: `capabilities`, `networkAllowlist`, `main` (`.wasm`/`.wat`), `externalFormatters` (process-backed stdin/stdout formatters), `debugAdapters`, `taskProviders`, and `categories`.
- Native-command VS Code `contributes.debuggers` entries are imported as debug adapters when their `program`/`runtime` is not a JavaScript/TypeScript entry point; JS/TS debuggers are imported with a warning and skipped. `contributes.taskDefinitions` can be mapped with `nova.taskProviders`.
- If `nova.capabilities` is absent, the importer infers `process` for contributed language servers, debug adapters, or task providers and records a warning in the import review. An explicit `nova.capabilities` list disables inference.
- A VS Code `main` JavaScript/Node entry point is **not executed**; the package is imported with a warning for its declarative contributions only. Declarative-only VS Code themes/extensions do not require `process` and work without code execution.
- Unsupported platform `when` clauses that cannot be evaluated safely are imported with a warning; contributions outside Nova's API (for example arbitrary `workbench.*` commands) are skipped with warnings.
- Contributed `editor/context` and `explorer/context` menu items appear in Nova's context menus and execute their contributed commands; their `when` clauses are evaluated against live context (unsupported contexts remain falsy).
- Extension theme and icon-theme ids are qualified as `<extension_id>:<theme_id>` (legacy bare ids are still accepted when unambiguous).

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
- `validate` loads and migrates the manifest, validates all contributions/`when` clauses/paths, reports import warnings, and checks signature status against optional trusted keys; exit code is non-zero on validation or invalid/untrusted signature errors.
- `test` validates the package and invokes its declared hooks (`nova_run`, formatter exports, linter exports) in the sandbox with performance limits, printing timing, fuel usage/percentage, output size, and capped guest logs. `--fuel` overrides the fuel budget (clamped 1,000–1,000,000,000); runaway loops fail via fuel exhaustion. Declarative-only packages pass validation without executing WASM.
- Link the folder from the Extensions > Developer tab to enable hot reload while editing; view logs and clear them from the Logs tab. The bundled first-party examples live in:

- `examples/extensions/nova-samples` - runnable WAT extension with commands, keybinding, menu, status bar, configuration schema, `sample` language with grammar/formatter/linter hooks, theme, icon theme, snippet, and workspace template.
- `examples/extensions/vscode-declarative` - VS Code-style declarative package.json with JS entry-point warning, theme, icon theme, language config, TextMate grammar, explorer context menu, and snippets.
- `examples/extensions/prettier-vscode` - official Prettier VS Code extension (`esbenp.prettier-vscode` v12.4.0, downloaded from <https://github.com/prettier/prettier-vscode/releases/download/v12.4.0/prettier-vscode-12.4.0.vsix>, marketplace page <https://marketplace.visualstudio.com/items?itemName=esbenp.prettier-vscode>) with a `nova` external-formatter bridge to its bundled `prettier.cjs` CLI. Requires Node.js on `PATH` and a trusted workspace; it formats JavaScript, TypeScript, TSX/JSX, JSON/JSONC, CSS/SCSS/Less, HTML, Vue, Markdown, YAML, GraphQL, and Handlebars through Nova's normal Format Document / format-on-save pipeline; its Format Document (Forced) and Create Configuration File commands are handled natively by Nova.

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

## Remote VS Marketplace catalog

The Marketplace tab also searches the public Visual Studio Marketplace on demand:

- The Marketplace toolbar supports local/remote search, an **All categories** filter derived from package `categories`, **Install from folder (offline)...** (reviews a local package folder without network access), and install/update state labels. Local packages with a newer version show **Update available**; remote entries with a newer version show **Download update & Review**. Installed extensions can update through the same review/signature flow, and failed updates roll back to the previous version.
- Review windows show categories, capability descriptions, dependency satisfaction rows (with warnings when dependencies are missing/disabled/too old), and signature/trust status; unsigned packages require opting in, untrusted signers require explicit trust, and invalid signatures are blocked.
- Search queries use the Marketplace `extensionquery` API (`https://marketplace.visualstudio.com/_apis/public/gallery/extensionquery`) through `curl` with HTTPS-only transport, a 20 s timeout, and an 8 MiB response cap. Leaving the search box empty lists popular extensions; results show display name, publisher, verified status, installs, rating, version, categories, and installed/update state, with "Load more results" pagination.
- Selecting "Download & Review" downloads the selected stable VSIX (prerelease versions are used only when no stable VSIX exists) into `<Nova data dir>/extensions/downloads` on a background thread. Downloads are restricted to `marketplace.visualstudio.com`, `*.gallerycdn.vsassets.io`, and `*.gallery.vsassets.io`, capped at 128 MiB, and verified against the Marketplace `VsixSha256` property when present.
- VSIX archives are extracted by Nova's bounded ZIP reader (stored and deflated entries only). It verifies CRC32, rejects encrypted entries, ZIP64, symlinks, duplicate files, traversal/absolute/Windows-reserved paths, and enforces 4096 files, 64 MiB per file, and 128 MiB total extracted limits. `extension/` prefixes are stripped and `node_modules`/`.git`/`target` are skipped.
- Downloaded packages pass through the same review window, capability/signature policy, and registry installer as local packages. Only declarative contributions and explicit Nova/WASM opt-ins are activated; VS Code JavaScript entry points are never executed and are reported as import warnings. Staging directories are removed when the review is closed, installed, cancelled, or fails.
- Remote downloads require outbound HTTPS access and `curl` on `PATH`. The catalog does not preinstall or vendor Marketplace extensions, so Nova's startup time and runtime cost stay tied to the extensions the user chooses to download.

## First-party tests and compatibility gates

The test suite covers API contract validation (v1/v2 acceptance, legacy 0 migration, newer-version rejection, manifest schema, camelCase fields, categories/dependencies, `when` parsing/evaluation and malformed-clause rejection, debug adapter/task provider validation), sandbox permission enforcement (filesystem capability, traversal/escape rejection, write confinement, network allowlist/capability, memory/fuel limits, trapped/crashing extensions), signature tampering/trust policy, registry install/update/disable/uninstall/dev reload and broken-update rollback, VS Code declarative import (including v2 categories/dependencies/debug adapters/task providers and process capability inference), extension CLI validate/test harness (including fuel-limited runaway rejection), theme/icon validation and import/export, remote Marketplace request/response parsing and URL allowlist, VSIX extraction security/limits and end-to-end review/install, and settings validation for customizations and language overrides.
