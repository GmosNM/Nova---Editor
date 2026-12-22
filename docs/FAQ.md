# Frequently asked questions

## What is Nova?

Nova is a local-first Windows code editor written in Rust using
`eframe`/`egui`. It combines editing, multi-root workspaces, language-server
intelligence, Git, an integrated terminal, tasks, debugging, testing, AI
assistance via local CLIs, and a sandboxed extension platform in one native
application.

## Which platforms are supported?

Nova 1.0 targets Windows 10 and 11 (x64). Builds use the Windows SDK for the
application icon and Windows APIs for terminal (ConPTY), shell integration,
updates, crash reports, and single-instance forwarding. macOS and Linux ports
are post-1.0 direction in [ROADMAP.md](../ROADMAP.md).

## Is Nova free? Does it have an account or telemetry?

Nova has no hosted account system and no telemetry pipeline. It does not store
AI provider credentials; AI requests are delegated to user-installed CLI tools
(or an explicitly configured endpoint). Network features are explicit: manual
update checks, opt-in crash upload, extension allowlisted HTTP, and remote
Marketplace searches/downloads. Check the repository for current license and
distribution terms.

## Does Nova send my code anywhere?

By default, no. Code stays on disk unless you explicitly invoke a feature that
uses the network: an AI provider CLI/endpoint, extension network allowlist,
remote Marketplace search/download, update check, or opt-in crash upload.
Workspace context for AI is workspace-scoped with optional secret redaction
and excluded paths; review provider privacy terms separately.

## Can I open a file at a specific line from another tool?

Yes:

```powershell
Nova.exe path\to\file.rs:42:7
Nova.exe --goto path\to\file.rs:42:7
```

By default this forwards to the running Nova instance. Use `--new-instance` for
a separate process or `--new-window`/`-n` for a new window.

## Where are my settings and logs?

Default data directory: `%APPDATA%\Nova`. Portable mode stores data in
`NovaData` next to `Nova.exe` when `Nova.portable` or `--portable` is used.
`--data-dir <path>` and `NOVA_DATA_DIR` override the location. Settings live
in `config.json`; logs in `logs/nova.log`; crash reports in `crashes/`;
extensions in `extensions/`; workspace files (`settings.json`, breakpoints) in
`.nova/` inside workspace roots.

## How do I make Nova fully portable?

Extract the portable ZIP and keep `Nova.portable` next to `Nova.exe`. Nova
creates `NovaData` beside the executable. If the folder is read-only, Nova
falls back to the normal per-user data directory. You can also pass
`--portable` explicitly. Portable mode does not register file associations
automatically; run `Nova.exe --register-shell` if desired.

## Why is a workspace in restricted mode?

New workspaces start untrusted to prevent a cloned repository from running
tasks, debug adapters, AI commands, or privileged extensions automatically.
Approve the trust prompt to enable those features. Trust is stored per
canonical root and can be revoked later. Editing and navigation work even in
restricted mode.

## Why are tasks allowed to run anything after trust?

The default `tasks.allowed_commands` allowlist is empty (permissive after
trust) for compatibility. For unfamiliar projects, set an allowlist such as
`["cargo", "python*"]` in settings. Tasks only run after workspace trust. See
[SECURITY.md](../SECURITY.md).

## Does Nova auto-run terminal commands when opening a project?

No. Terminal auto-runs are N/A in 1.0: Nova has no project-file or startup
hook that executes terminal commands on open, and terminal sessions are always
user-initiated. Project tasks/run configurations are separate explicit actions
gated by workspace trust and the optional allowlist.

## How do I use AI without storing an API key in Nova?

Install GitHub Copilot CLI or Qoder CLI, sign in with that CLI, and select it as
the provider in Settings > AI. For OpenAI-compatible or local model servers,
configure the endpoint/model in Settings; credentials come from provider
environment variables as described there. Nova does not store provider keys.

## Are AI edits applied automatically?

No. Proposed changes are shown as reviewable diffs. Applying checks for stale
file contents and conflicts; you approve what to apply. Workspace trust gates
AI commands and edits.

## Can I install extensions from other editors?

No. Nova uses its own extension format and API: every package declares
`extension.json` (API v2) and publishes as a `.novaext` archive. Third-party
marketplace packages and their manifests are not imported or executed. Nova
extensions can be declarative, sandboxed WebAssembly guests, or JavaScript
modules running in Nova's Node.js host through the `@nova/api` package, which
provides commands, window/webview/tree UI, workspace file and document APIs,
language providers, terminals, output channels, status bars, tasks, and debug
configuration providers. See [EXTENSION_API.md](EXTENSION_API.md) for the
package format, API reference, capabilities, and developer CLI.

## Do I need to sign my extension?

Signed packages from trusted keys install by default. Untrusted signers are
blocked unless you explicitly trust that key; unsigned packages require
enabling the unsigned-install policy; tampered signatures are always rejected.
For local development, use `Nova extension keygen` and `Nova extension sign`
and trust the key, or install from the Developer flow with the unsigned policy
explicitly enabled. See [EXTENSION_API.md](EXTENSION_API.md).

## Do I need to install Node.js?

Not for release builds. Portable ZIPs and MSI installers include
`node\node.exe`; standalone packages and `NovaSetup.exe` embed a compressed
Node.js runtime and extract it on first use under the Nova data folder. Source
builds need Node.js on `PATH`, set via `NOVA_NODE`, or a locally built package
with `-NodePath <node.exe>`.

## Why do theme or icon-theme ids have a prefix?

Extension themes and icon themes are qualified as
`<extension_id>:<theme_id>` to avoid collisions. Legacy bare ids remain
resolvable when unambiguous. Existing settings using bare ids are migrated at
lookup time.

## How do updates work, and can they roll back?

Update manifests are Ed25519-signed and HTTPS-only. Nova verifies channel,
version, size, and SHA-256 before staging; it keeps the previous executable and
rolls back if the new build fails its startup health check. Automatic checks
are off by default. Configure trusted keys and manifest URL in Settings >
Release (or use the compiled defaults) and check manually. See
[RELEASE.md](RELEASE.md).

## Is automatic crash reporting enabled?

No. Crash reports are written locally (redacted panic text, short log tail,
optional minidump) by default. Upload is opt-in and requires an HTTPS endpoint.
You can export a redacted diagnostics bundle with
`Nova.exe --export-diagnostics`.

## How do I reset Nova while keeping a backup?

Close Nova, copy the data directory (`%APPDATA%\Nova` or `NovaData`) somewhere
safe, then remove or rename it. Nova recreates defaults on next launch. For
isolated testing, use `Nova.exe --new-instance --data-dir <fresh path>` without
touching your main profile.

## Why did my keybindings/settings change after upgrading?

Nova migrates older configurations on load (`settings_version` is now `5`;
legacy keybinding fields and `custom` overrides are consolidated, legacy
language keys and out-of-range legacy UI/diagnostic values are normalized).
Workspace files migrate from unversioned v0 to v1; extension manifests with
legacy API version 0 or snake_case aliases are normalized to API v2/camelCase
(API v1 packages remain accepted); older extension state files default missing
sections. See
[MIGRATIONS.md](MIGRATIONS.md). If a file cannot deserialize, Nova reports the
error and keeps your file intact for manual repair.

## Which languages does Nova support?

Language support is extension-driven. Enabled extensions declare language
profiles, editing metadata (comments, indentation, bracket pairs, word
characters, preferred formatter), TextMate grammars for syntax highlighting
and folding, and LSP server launch/install declarations; Nova core has no
built-in language parsers or built-in LSP server map. Bundled first-party
extensions cover 29 language profiles across Rust, Python, web/data/markup,
systems, and scripting languages, and marketplace extensions can add more.
Rich intelligence (completion, diagnostics, navigation, formatting) comes from
the external LSP servers declared by those extensions once you install the
server executable on `PATH`, plus extension-contributed formatters. Nova also
detects tasks/tests/debug configurations for Cargo, npm/pnpm/yarn/bun, Python,
Go, Maven, Gradle, .NET, CMake, and Make.

## How accessible is Nova?

Nova includes keyboard-focused workflows, visible focus rings, AccessKit
roles/labels, live announcements, a high-contrast theme, color-blind diagnostic
palettes, UI scaling, reduced-motion options, and six built-in locales. RTL
mirroring is partial in 1.0: the main shell and Settings navigation mirror, but
the editor, terminal output, extension webviews/preview, Explorer rows, and most dialogs
remain LTR and there is no bidi text shaping. See
[ACCESSIBILITY.md](ACCESSIBILITY.md) for the audit and manual checklist.

## Where can I report bugs or security issues?

Use the repository issue templates for bugs, crashes, and feature requests. For
security vulnerabilities, report privately through GitHub private
vulnerability reporting as described in [SECURITY.md](../SECURITY.md).

## Why is there no terminal auto-run or unrestricted local extension code?

Nova's 1.0 security model minimizes implicit execution: no startup terminal
hooks, declarative or WASM-sandboxed extensions, workspace trust for
privileged features, explicit confirmations for push/attach/privileged debug,
and signed updates. Richer remote development, plugin APIs, and cross-platform
ports are post-1.0 directions.
