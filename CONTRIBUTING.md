# Contributing to Nova

Thanks for helping improve Nova. Nova is a local-first Windows code editor
written in Rust with `eframe`/`egui` 0.38. Contributions are expected to keep
editing safe, startup fast, and behavior documented.

## Before you start

- Search existing issues and pull requests before starting larger work.
- Security vulnerabilities must be reported privately as described in
  [SECURITY.md](SECURITY.md), not in a public issue.
- For 1.0 release candidates, the project is in feature freeze: changes should
  fix release blockers, migration gaps, documentation, accessibility, or
  security issues unless a maintainer agrees otherwise.
- Do not include secrets, signing keys, certificates, or personal tokens in
  issues, commits, logs, or test fixtures.

## Development setup

Requirements:

- Windows 10 or 11 (x64)
- Rust toolchain for Windows with the MSVC target
- Microsoft C++ Build Tools and Windows SDK (the build script invokes `rc.exe`
  for the application icon)
- Git and a working OpenGL driver for running the UI

Build and test from the repository root:

```powershell
cargo check --locked --all-targets
cargo test --locked -- --test-threads=1
cargo build --locked --release
```

The release checks are described in [docs/QUALITY_GATES.md](docs/QUALITY_GATES.md).
Useful local commands:

```powershell
./scripts/run-soak.ps1 -Seconds 8 -Iterations 1
./scripts/benchmark-startup.ps1 -ExePath target/release/Nova.exe -ColdRuns 2 -WarmRuns 5
./scripts/export-sbom.ps1 -OutputPath dist/Nova-sbom.cdx.json -InventoryPath dist/Nova-dependencies.json
```

Running Nova from a release build locks `target/release/Nova.exe` while the
process is running. Close Nova before rebuilding the release binary, or run
tests/checks in a separate terminal.

## Quality expectations

Every change should meet these bars:

- **Zero compiler warnings** for `cargo check --locked --all-targets`.
- **Tests updated and passing.** Add focused tests for bug fixes, migrations,
  parsing, security boundaries, and UI state changes. UI behavior that cannot
  be unit-tested needs a manual verification note or an entry in
  [MANUAL_VERIFICATION.md](MANUAL_VERIFICATION.md).
- **No compiler-visible warnings in tests either.** Keep test-only helpers
  behind `#[cfg(test)]`.
- **No hidden behavior.** Network access, process execution, auto-updates,
  crash upload, and AI actions remain explicit and documented.
- **Resource and safety discipline.** Bound file sizes, archive extraction,
  background queues, shell commands, and external process I/O. Preserve
  unsaved buffers and original files on failure.
- **Accessibility and localization.** New interactive controls need visible
  focus, keyboard access, an accessible label/role, and translatable strings
  where the UI already localizes text. Record RTL limitations rather than
  claiming unsupported mirroring.
- **Documentation.** Update the user guide, extension API, quality gates,
  release docs, and migration notes when public behavior or schemas change.

## Settings and data migrations

Nova stores user configuration, workspaces, extension state, and manifests in
versioned or serde-defaulted formats. When changing persisted data:

1. Keep new fields backward-compatible with serde defaults or aliases.
2. Increment `CURRENT_SETTINGS_VERSION` in `src/settings/editor.rs` only for a
   behavior-changing migration, and extend the historical-version test.
3. For `.nova-workspace`, update `WORKSPACE_FILE_VERSION` in
   `src/workspace/files.rs` and reject files newer than the supported version.
4. For extension API changes, keep `SUPPORTED_EXTENSION_API_VERSIONS` explicit;
   unknown `apiVersion` values must be rejected, not silently guessed.
5. Add a migration test that loads the old shape, runs migration (or loading),
   asserts the migrated values, and verifies idempotence.

The current contracts are summarized in [docs/MIGRATIONS.md](docs/MIGRATIONS.md).

## Code style and structure

- Use the existing module layout under `src/`:
  - `src/app/` GUI state, input, files, dialogs, and feature surfaces
  - `src/settings/` persisted configuration and migration
  - `src/platform/` Windows integration, CLI, paths, logging, crash reports,
    diagnostics, updater, shell integration
  - `src/workspace/`, `src/tasks/`, `src/lsp/`, `src/git/`, `src/debug/`,
    `src/testing/`, `src/extensions/`, `src/ai/`, `src/terminal/`
- Keep domain logic out of large UI update functions where practical, and put
  testable logic in focused modules.
- Prefer small, explicit error paths over panics. Worker threads should return
  errors or use `catch_unwind` at boundaries.
- Do not add dependencies casually: update `Cargo.lock`, explain the purpose,
  and keep feature sets minimal. See [docs/DEPENDENCY_AUDIT.md](docs/DEPENDENCY_AUDIT.md).
- Do not run a repository-wide formatter sweep that rewrites unrelated files;
  keep diffs focused and preserve existing line endings.

## Submitting changes

1. Create a focused branch and make logically grouped commits.
2. Verify `cargo check --locked --all-targets` and `cargo test --locked`.
3. Run the short soak smoke when touching terminal, editing, Git, LSP, AI, or
   persistence code.
4. Update documentation and `docs/MIGRATIONS.md` when schemas or behavior
   change.
5. Open a pull request describing the problem, approach, tests, manual checks,
   and any known limitations. Do not force-push or rewrite shared history.

## Issue and crash triage

Use the issue templates in `.github/ISSUE_TEMPLATE/`:

- **Bug report** for reproducible incorrect behavior.
- **Crash report** for crashes with a redacted crash report or diagnostics
  bundle path.
- **Feature request** for post-1.0 ideas.

For release candidate triage, attach:

- Nova version and artifact type (MSI, portable ZIP, update package, or source
  build)
- Windows version and architecture
- Steps to reproduce and expected/actual behavior
- Redacted logs (`<data dir>/logs/nova.log`) or a diagnostics bundle exported
  with `Nova --export-diagnostics`
- Whether the workspace was trusted, and relevant extension/Git/LSP/AI CLI
  versions

Do not upload unredacted source, tokens, or private keys. Maintainers label
severity-1 data-loss, security, and crash issues as release blockers.

## Documentation map

- [docs/USER_GUIDE.md](docs/USER_GUIDE.md) — end-user feature and UI guide
- [docs/TUTORIALS.md](docs/TUTORIALS.md) — guided workflows
- [docs/TROUBLESHOOTING.md](docs/TROUBLESHOOTING.md) — diagnostics and fixes
- [docs/FAQ.md](docs/FAQ.md) — common questions
- [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) — source and subsystem design
- [docs/MIGRATIONS.md](docs/MIGRATIONS.md) — compatibility and migration policy
- [docs/RELEASE.md](docs/RELEASE.md) — signing, packaging, and release steps
- [docs/RELEASE_NOTES.md](docs/RELEASE_NOTES.md) — release note draft
- [docs/RC_CHECKLIST.md](docs/RC_CHECKLIST.md) — clean-machine, soak, and
  sign-off record
- [docs/QUALITY_GATES.md](docs/QUALITY_GATES.md) — CI gates and budgets
- [docs/ACCESSIBILITY.md](docs/ACCESSIBILITY.md) — accessibility audit
- [docs/EXTENSION_API.md](docs/EXTENSION_API.md) — extension contract
- [SECURITY.md](SECURITY.md) and [docs/THREAT_MODEL.md](docs/THREAT_MODEL.md)
