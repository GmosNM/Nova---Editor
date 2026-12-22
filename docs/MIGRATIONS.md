# Migration guide and compatibility policy

Nova keeps old settings, workspaces, keybindings, extension manifests, and
extension state loadable across releases through serde defaults, aliases, and
explicit versioned migrations. This document is the reference for users
upgrading and contributors changing persisted formats.

## User settings (`<data dir>/config.json`)

Current version: `CURRENT_SETTINGS_VERSION = 5` in `src/settings/editor.rs`.
`EditorConfig::migrate()` runs when settings are loaded (`app/storage.rs`),
when the Settings draft is saved, and during legacy settings import. If a
migration changed the loaded config, Nova writes the migrated file back.

### Migration history

| Version | Migration behavior |
| --- | --- |
| 0 (0.1-era) | Missing/zero `line_height`, `backup_limit`, `chord_timeout_ms`, and blank `font_fallbacks` are replaced with defaults. |
| < 3 | `language_settings` keys are normalized (for example uppercase `PY` to lowercase `py`) without dropping overrides. |
| < 4 | Invalid/out-of-range `ui.ui_scale` (outside `0.75..=2.0`) resets to `1.0`; blank `ui.locale` resets to `en`; zero log rotation settings reset to `log_max_kb = 2048` and `log_keep_files = 5`. |
| < 5 | `Keybindings::migrate()` consolidates legacy built-in overrides: entries in `keys.custom` for legacy command ids move into their named fields (custom precedence is preserved), values/ids are trimmed, empty custom/scope ids are dropped, and duplicate trimmed ids deterministically keep the first map entry. |

### Compatibility behavior

- New fields use `#[serde(default)]` (or explicit default functions) so older
  files parse; unknown fields are ignored.
- `migrate()` is idempotent: a config already at the current version returns
  `false` and is not rewritten.
- If a config file cannot be deserialized (invalid JSON/enum), Nova reports the
  load error and starts with defaults instead of overwriting the unusable file.
- If you maintain an external tool that writes `config.json`, set
  `settings_version` to the current version or run Nova once to migrate/save.

Tests: `src/settings/tests.rs::settings_migration_handles_every_historical_version`
(loops every version `0..CURRENT_SETTINGS_VERSION`, including preservation of
valid current values, idempotence, and keybinding consolidation),
`keybinding_migration_is_idempotent_and_preserves_custom_commands`, and
`src/app/editor_core_tests.rs::settings_migration_keybindings_validation_and_conflicts`.

## Keybindings (`config.json` -> `keys`)

`Keybindings` keeps all legacy named action fields (`save`, `quick_open`,
`command_palette`, `toggle_comment`, etc.) with `#[serde(default)]` defaults,
plus generic maps:

- `custom`: command id -> binding for commands without a legacy named field
  (and historically also used for built-in ids).
- `scopes`: command id -> `Global` / `Editor` / `TextInput` scope.

Compatibility rules:

- Missing named fields receive current defaults.
- `binding_for(id)` checks `custom` first, then the named legacy field.
- `set_binding` updates a named legacy field and removes any `custom`
  override; for generic ids it writes `custom`.
- `reset_binding` removes the custom entry and restores the named default
  (generic commands become unbound).
- `migrate()` moves legacy named ids out of `custom` into their named fields,
  trims whitespace, drops empty ids, and trims custom/scope keys. Chord
  modifier normalization for matching/conflicts (`normalize_binding`) maps
  case-insensitively (`control` -> `ctrl`, `command`/`super` -> `cmd`, sorted
  modifiers) without rewriting stored display strings.
- Invalid shortcuts are rejected by settings validation/UI; old configs with
  unknown ids keep them in `custom` safely.

## Workspace configuration and `.nova-workspace` files

Current workspace file version: `WORKSPACE_FILE_VERSION = 1` in
`src/workspace/files.rs`.

- Unversioned (v0) `.nova-workspace` files deserialize with `version = 0` and
  are migrated on load: folder entries are trimmed, empty entries removed,
  and `version` becomes `1`. Relative folders resolve against the workspace
  file directory; absolute folders remain absolute; duplicates are removed
  after canonicalization by the loader.
- Saved files always include `"version": 1`, `name`, `folders` (relative to the
  workspace file directory when possible, using `/`), and optional `settings`
  when non-empty.
- A file with `version > 1` is rejected with `InvalidData` ("workspace file
  version N is newer than supported version 1") so older editors do not guess.
- Unknown fields are ignored by serde, so newer minor additions remain
  readable where safe.

Workspace overrides in `<root>/.nova/settings.json` and workspace-file
`settings` deserialize with `#[serde(default)]`/`Option` fields: missing fields
inherit from lower layers (user settings, root `.nova/settings.json`,
workspace file settings, explicit overrides). New fields require no workspace
migration; `lsp_server_settings` JSON objects are merged recursively across
layers, and tasks/run/launch/test configurations merge by case-insensitive
name.

Workspace trust state is stored in session data (`trusted_workspaces`) keyed by
canonical root; untrusted/missing entries remain restricted.

Tests: `src/app/workspace_tests.rs::workspace_file_roundtrip_multi_root_and_layered_settings`,
`legacy_workspace_files_migrate_and_future_versions_are_rejected`, and settings
round-trip tests in `src/settings/tests.rs`.

## Extension API and manifests (`extension.json`)

Current API: `EXTENSION_API_VERSION = 2`;
`SUPPORTED_EXTENSION_API_VERSIONS = [1, 2]` in `src/extensions/manifest.rs`.

### Legacy and compatibility migrations

- **Manifest aliases:** native manifests use camelCase, but snake_case aliases
  are accepted for compatibility: `display_name`, `api_version`,
  `network_allowlist`, `activation_events`, `status_bar`,
  `external_formatters`, `icon_themes`, `workspace_templates`,
  `debug_adapters`, `task_providers`, and snake_case language/LSP fields
  (`line_comment`, `block_comment`, `tab_size`, `indent_size`,
  `file_extensions`, `install_hint`). Serialization writes canonical camelCase.
- **Legacy API version:** manifests omitting `apiVersion` default to 2.
  Explicit legacy `apiVersion: 0` is migrated to 2 by
  `ExtensionManifest::migrate()` before validation/load. API v1 manifests remain
  accepted unchanged for compatibility; any other unsupported version (for
  example `3`) is rejected with "unsupported extension apiVersion".
- **API v2 additions:** optional `categories` (up to 6 strings, 1–64 chars),
  `dependencies` (extension id -> minimum version; invalid/self deps rejected;
  unsatisfied dependencies keep the extension inactive), menu/keybinding `when`
  expression validation/evaluation, and `contributes.debugAdapters`/
  `contributes.taskProviders` (both require `process`).
- **Configuration contributions:** `contributes.configuration` accepts either
  an object `{ "title", "properties" }` or an array of such objects (merged;
  first non-empty title wins).
- **Snippet bodies:** string or array of lines.
- **Theme/icon ids:** extension theme and icon-theme ids are qualified as
  `<extension_id>:<id>`; legacy bare ids still resolve when unambiguous.
- **Native package format only:** Nova reads `extension.json`; third-party
  manifest formats are not imported. Extensions previously written for another
  editor must provide a native `extension.json` with `apiVersion: 2`, a
  relative `main` (`.js`/`.cjs`/`.mjs` for the Node.js host or `.wasm`/`.wat`
  for the WASM sandbox), explicit `capabilities`, and native contributions.
  JavaScript entry points import `@nova/api`; provider registrations and hooks
  use the Nova names documented in [EXTENSION_API.md](EXTENSION_API.md).
- **Registry state (`extensions/state.json`):** `disabled`, `configuration`,
  and `dev_links` all default when missing, so early state files containing
  only `{"disabled":[...]}` load and are rewritten with the full shape on the
  next state save. Invalid saved config values are validated against the
  current contributed schema; unknown saved keys are ignored. Failed updates
  restore the retained backup of the previous version and log the failure.

### Upgrade rules for extension authors

- Use `"apiVersion": 2` and camelCase fields in new packages; API v1 packages
  continue to load. Keep package versions numeric `x.y.z` (numeric comparison
  for update detection).
- Declare the minimum capabilities (`ui`, `workspaceRead`, `workspaceWrite`
  requires `workspaceRead`, `network` requires `networkAllowlist`, `process`
  for LSP/external formatters/debug adapters/task providers). Validation errors
  are listed together.
- Guests implement ABI v1 exports (`memory`, `nova_alloc`, `nova_run`, and
  optional `nova_format`/`nova_lint`) and return `(ptr << 32) | len`. The JSON
  `nova_run` envelope reports `apiVersion: 2`.

Tests: `src/extensions/manifest.rs` (camelCase contract round-trip,
`legacy_manifests_migrate_to_api_v1_and_canonical_camel_case`,
`api_v1_fixtures_remain_compatible_and_v2_contract_violations_are_reported`,
unknown API version rejection, traversal/path validation),
`src/extensions/context.rs` (`when` expression evaluation/validation),
`src/extensions/js_host.rs` and `src/extensions/js_runtime/` (native JS host
and `@nova/api` surface),
`src/extensions/dev.rs` (CLI validate/test harness), and
`src/extensions/registry.rs`
(`legacy_state_file_defaults_missing_sections_and_preserves_disabled`,
`broken_update_rolls_back_to_previous_version_and_logs_failure`,
configuration/install lifecycle), and `src/extensions/mod.rs`
(`dependencies_gate_activation_and_v2_contributions_are_exposed`,
`extension_theme_and_icon_ids_are_qualified_but_legacy_ids_resolve`).

## Adding a migration

1. Decide whether a serde default/alias is sufficient or behavior changes.
2. For user settings behavior changes, increment `CURRENT_SETTINGS_VERSION`,
   add a version-gated branch in `EditorConfig::migrate`, and add assertions to
   the historical-version loop test.
3. For workspace files, increment `WORKSPACE_FILE_VERSION` and add
   normalization/validation in `WorkspaceFile::migrate`; update save struct.
4. For extension API contracts, add a new supported version only with a real
   runtime/compatibility path; otherwise keep rejecting unknown versions.
5. Keep migrations idempotent, deterministic, and non-destructive; never remove
   user overrides silently.
6. Update this document, [QUALITY_GATES.md](QUALITY_GATES.md), and release notes.
