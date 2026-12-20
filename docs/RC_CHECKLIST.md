# 1.0.0-rc and 1.0.0 release checklist

This is the tracked record for the 1.0.0-rc/stable exit criteria. Only mark an
item complete with a link/note to the evidence (CI run, artifact digest,
machine/VM details, issue/soak log, or sign-off owner). Items marked
**external** cannot be completed by local code changes alone.

## Current status

| Area | Status | Evidence / remaining action |
| --- | --- | --- |
| Feature freeze except release blockers | In effect | Restrict 1.0.0-rc changes to release blockers, migrations, docs, security, accessibility, or release fixes. |
| Settings migration | Locally complete | `CURRENT_SETTINGS_VERSION = 5`; historical-version loop and keybinding consolidation tests in `src/settings/tests.rs` / `src/app/editor_core_tests.rs`; see [MIGRATIONS.md](MIGRATIONS.md). |
| Keybinding migration | Locally complete | `Keybindings::migrate`: legacy custom overrides move to named fields, trimming/empty-id cleanup, idempotence tests; docs updated. |
| Workspace migration | Locally complete | `.nova-workspace` v1: unversioned v0 load normalization, future-version rejection, save/load tests in `src/app/workspace_tests.rs`; docs updated. |
| Extension API migration | Locally complete | API v1 contract, legacy explicit apiVersion 0 migration, snake_case/camelCase alias normalization, legacy VS Code package import, legacy registry state defaults; tests in `src/extensions/manifest.rs` and `registry.rs`; docs updated. |
| Documentation refresh | Locally complete | `docs/USER_GUIDE.md`, `TUTORIALS.md`, `TROUBLESHOOTING.md`, `FAQ.md`, `ARCHITECTURE.md`, `MIGRATIONS.md`, `RELEASE_NOTES.md`, `CONTRIBUTING.md`, refreshed `SECURITY.md` and cross-links. |
| Tagged build with signing secrets | **External** | Requires `WINDOWS_CERT_PFX_BASE64`, `WINDOWS_CERT_PASSWORD`, `NOVA_UPDATE_SIGNING_KEY`, and `NOVA_UPDATE_MANIFEST_URL`; run release workflow for `1.0.0-rc`/`1.0.0` and record run URL/artifacts/checksums. `NOVA_UNINSTALL_FEEDBACK_URL` is also needed for live uninstall-feedback issue creation (deploy `services/uninstall-feedback/`). |
| Clean-machine install/upgrade/uninstall | **External** | Run matrix below on clean Windows VMs and record results. |
| Updater rollback test | **External** | Stage a deliberately failing build in a controlled VM and record staged health check/rollback evidence. |
| Community beta/rc soak and triage | **External** | Publish beta/rc, collect telemetry-free crash/issue reports via templates, triage to zero open severity-1 data-loss/security/crash issues. |
| Final performance sign-off | **External/manual** | Review CI startup/typing benchmark artifacts on reference hardware; record warm/cold, typing, memory soak results. |
| Final accessibility sign-off | **External/manual** | Complete Narrator/NVDA and keyboard checklist in [ACCESSIBILITY.md](ACCESSIBILITY.md) on release build; record issues/limitations. |
| Final security sign-off | **External/manual** | Confirm `cargo audit` green, SBOM/checksums/signatures verified, THREAT_MODEL/SECURITY current, secure defaults reviewed, no open severity-1 security issue. |

## Local automated verification (run before tagging)

Record commit SHA, date, and output summary:

- [x] `cargo check --locked --all-targets` — zero warnings.
- [x] `cargo test --locked -- --test-threads=1` — all tests pass.
- [x] Short soak smoke: `NOVA_SOAK_SECONDS=8 NOVA_SOAK_ITERATIONS=1 cargo test --locked soak_ -- --ignored --nocapture --test-threads=1`.
- [x] Migration tests:
  `cargo test --locked migration`,
  `cargo test --locked legacy_`,
  `cargo test --locked settings_migration`.
- [x] `cargo audit` (or confirm CI audit job on the release commit).
- [x] Release build: `cargo build --locked --release` on the candidate commit.
- [ ] Startup benchmark: `scripts/benchmark-startup.ps1 -ExePath target/release/Nova.exe -ColdRuns 2 -WarmRuns 5`
  within warm <1000 ms and cold target <3000 ms budgets; review CI artifact.
  (Local run passed; CI performance job failed at its startup step and its
  artifact review is still pending.)
- [x] Typing benchmarks: `ten_thousand_line_typing_budget`, `split_file_typing_benchmark`, memory/large-file benchmarks per
  [QUALITY_GATES.md](QUALITY_GATES.md) and [BENCHMARKS.md](../BENCHMARKS.md).
- [ ] Longer local soak (at least the intended rc soak duration, e.g.
  `scripts/run-soak.ps1 -Seconds 7200 -Iterations 1` for sign-off) with no
  memory/frame/handle failures.

### Verification record

- **Commit SHA:** `9b128d34b68036a53db5a0f6a8085590e254d5c7` (`9b128d3`)
- **Date:** 2026-12-20 (UTC+03:00)
- **Environment:** Windows 10 x64 local build/test using `D:/R/cargo_home` and
  `D:/R/cargo_target`.

| Check | Result | Output summary |
| --- | --- | --- |
| `cargo check --locked --all-targets` | PASS | `Finished dev profile`; zero warnings. |
| `cargo test --locked -- --test-threads=1` | PASS | 614 tests: 602 passed, 0 failed, 12 ignored; 101.52 s. |
| Short soak smoke (`8 s`, 1 iteration) | PASS | 5 passed, 0 failed; 47.16 s. Editing 643 iterations / peak frame 36.0 ms / growth 0.0 MB; terminal 59 sessions / growth 0.0 MB; Git 14 commits / growth 0.0 MB; LSP 52 iterations / 18 restarts / growth 0.2 MB; AI 103 iterations / 206 messages / growth 0.8 MB. |
| Migration tests | PASS | `migration`: 3 passed; `legacy_`: 5 passed; `settings_migration`: 2 passed; 0 failed. |
| `cargo audit` | PASS (CI) | Local `cargo-audit` is not installed; CI `Dependency audit` job succeeded on this commit in run `50671940490` (job `156357741048`). |
| `cargo build --locked --release` | PASS | `Finished release profile`; release executable up to date. |
| Startup benchmark | LOCAL PASS; CI REVIEW PENDING | Cold (2 runs): median process-to-first-frame 1551.7 ms (3000 ms target), app first frame 206.4 ms. Warm (5 runs): median 238.8 ms (1000 ms budget), app first frame 203.6 ms. CI performance job `156357740879` failed at the `Startup benchmark` step, skipping typing benchmarks; artifact download requires authentication. |
| Typing/large-file/memory benchmarks | PASS | 10k lines: median 0.58 ms, max 0.98 ms; split: median 2.2 ms, max 3.4 ms; large-file/search: listing 12.4 ms, search 45.8 ms, scan 33.5 ms, typing median 0.3 ms/max 0.4 ms; 100 MiB: first edit 247.86 ms, median 0.34 ms, max 0.37 ms; memory profile UI 13.8 MB RSS / workspace 20.4 MB RSS; idle handles stable at 177, private memory 4.3–5.2 MB across leak batches. |
| Longer local soak (`7200 s`) | PENDING | Not run in this pass; the script runs five soak surfaces sequentially at `NOVA_SOAK_SECONDS=7200`, requiring roughly 10 hours. |

## Tagged signed build

- [ ] `Cargo.toml` version matches tag (`1.0.0-rc.1`/`1.0.0` without `v`).
- [ ] GitHub release secrets/variables configured and never committed/logged.
- [ ] Release workflow completes `Resolve release metadata`, `Prepare signing
  material`, tests, locked build, Authenticode signing/verification, portable
  build, custom `NovaSetup.exe` build, MSI builds (per-user and per-machine),
  SBOM/inventory export, update manifest signing/verification,
  `SHA256SUMS.txt`, provenance attestation, and temporary signing material
  cleanup.
- [ ] Download workflow artifacts/GitHub release assets and verify checksums
  against `SHA256SUMS.txt`.
- [ ] Verify Authenticode signatures on `Nova.exe`, `NovaSetup.exe`, standalone
  package, and both MSIs on a machine with the expected trust chain.
- [ ] Confirm channel (`stable` vs `beta`), prerelease flag (beta), latest flag
  (stable), release notes, SBOM, dependencies inventory, and trusted keys file
  are present/correct.
- [ ] Record artifact names, SHA-256 digests, workflow run URL, and signing
  certificate subject/thumbprint (no private material).

## Clean Windows machine matrix

Use fresh Windows 10 and Windows 11 x64 VMs/snapshots with no prior Nova data.
For each row record OS build, VM snapshot, artifact SHA-256, installer exit
code, and pass/fail notes.

| Scenario | Steps | Expected | Result |
| --- | --- | --- | --- |
| Fresh custom `NovaSetup.exe` install | Run `NovaSetup.exe` as standard user with custom install/data/workspace folders, extra env vars, PATH, all context menus/associations, shortcuts, auto-update | Installs `Nova.exe`, writes `NOVA_HOME`/`NOVA_DATA_DIR`/`NOVA_WORKSPACE`/extra vars/PATH, creates "Open with Nova" for files/folders/background, associations, shortcuts, Apps & features entry, and opens the initial workspace on first launch; auto-update checks GitHub Releases | |
| Custom uninstall + feedback | Run uninstaller from Apps & features or `Nova.exe --uninstall`; select reason, enter details, test both data-retention choices | Feedback creates a GitHub issue when `NOVA_UNINSTALL_FEEDBACK_URL` is deployed; shortcuts/context menus/associations/env/PATH/managed files removed; data kept or deleted per checkbox; unrelated install-folder files preserved; Retry works when Nova is open | |
| Fresh per-user MSI install | Run `Nova-<version>-x64-perUser.msi` as standard user | Installs under `%LOCALAPPDATA%\Nova`; Start menu shortcut; first launch creates `%APPDATA%\Nova`; file associations + "Open with Nova" work for supported extensions; AUMID `Gmos.Nova.Editor` present | |
| Per-user upgrade | Install previous published version, create settings/workspace/extension state, run new MSI | Existing data preserved/migrated (`config.json` `settings_version` current); workspaces/session restore; extensions state preserved; uninstall/reinstall behavior as designed | |
| Per-user uninstall | Uninstall per-user MSI | Nova removed, shortcuts/associations/shell registration cleaned; user data handling as documented (note whether `%APPDATA%\Nova` remains) | |
| Fresh per-machine MSI install | Run per-machine MSI from elevated shell as admin | Installs under `%ProgramFiles%\Nova`; machine-wide shortcuts/associations; launches for standard user | |
| Per-machine upgrade | Install previous per-machine version, then candidate MSI | Upgrade succeeds; data/settings preserved; no duplicate entries | |
| Per-machine uninstall | Uninstall from elevated shell | Program files, shortcuts, HKLM associations/shell integration removed | |
| Portable ZIP | Extract to clean folder, run `Nova.exe` | `Nova.portable` enables portable mode; `NovaData` created beside executable; settings/logs/extensions stay in portable folder; running as read-only falls back to per-user data dir | |
| Portable copy/relocation | Copy portable folder with `NovaData` to another drive/path | Settings and data follow the folder; no machine-wide shell changes unless `--register-shell` run | |
| Upgrade from every prior published release | For each published tag/version (record list from GitHub releases/tags), install old version on clean snapshot, create workspace/settings/session, upgrade to candidate | All supported settings/keybindings/workspaces/session/extension state load or migrate; no crash/data loss; note any intentionally unsupported path | |
| Single-instance/CLI | From terminal open file/workspace, `--goto`, `--new-window`, `--new-instance`, `--data-dir`, `--portable` | Existing instance forwards targets; separate instance/window modes work; help/version/diagnostics actions behave correctly | |
| Shell integration toggles | Run `Nova.exe --register-shell` and `--unregister-shell` | Per-user associations/Open with Nova added and removed cleanly; no leftover broken verbs | |
| Diagnostics/crash | Trigger **Copy diagnostics** / `--export-diagnostics`; simulate crash with local crash report enabled | Redacted ZIP/config/logs exported; local crash report written; optional upload stays off unless opted in with HTTPS endpoint | |

## Updater and channel tests

Use local signed manifests (generated with a test key via
`Nova update keygen`/`scripts/new-update-manifest.ps1`) and test-key trust in
Settings; never use production keys on test machines.

- [ ] Stable client accepts newer stable manifest with valid signature/size/
  SHA-256 and stages update (or records successful stage/restart path).
- [ ] Default GitHub Releases auto-update path (empty manifest URL/trusted
  keys) detects a newer release for stable/beta, verifies `SHA256SUMS.txt` and
  digest, stages the x64 exe, and installs on restart; verify automatic checks
  run at startup and are scheduled periodically without user action.
- [ ] Stable client rejects beta manifest, older/equal version, untrusted key,
  tampered signature, tampered package digest/size, non-HTTPS URL, and
  malformed/oversized manifest.
- [ ] Beta client accepts beta manifest and rejects stable manifest for the
  configured channel rules.
- [ ] Successful update launch passes startup health check and keeps previous
  executable backup as expected.
- [ ] **Rollback test:** stage a deliberately failing candidate (e.g., test
  build that fails health check/exits before ready) in a controlled VM; verify
  Nova invokes the helper/rollback path, restores the previous executable, and
  launches/records the rollback state with logs. Record reproducer, logs, and
  result.

## Community beta/rc soak and triage

- [ ] Publish beta/rc prerelease (signed artifacts + notes + checksums).
- [ ] Announce feedback channel and issue templates (bug, crash, feature).
- [ ] Recruit/soak for the agreed beta/rc period on diverse Windows 10/11
  machines, GPU/driver setups, network drives/removable drives, multi-root
  workspaces, large repositories/files, terminal profiles (PowerShell/cmd/Git
  Bash/WSL), Git remotes, LSP servers, debug adapters, extensions/Marketplace,
  AI CLIs, locales (including Arabic/RTL), UI scales, high contrast, and
  Narrator/NVDA.
- [ ] Run long-duration soak suites (editing, terminal, Git, LSP restart, AI)
  and record memory/handle/frame metrics.
- [ ] Triage every crash and incoming issue; attach diagnostics/crash reports
  (redacted) and classify severity.
- [ ] Close/mitigate all severity-1 release blockers (data loss, security
  boundary bypass, startup/editing crash, updater failure). Record severity-2+
  known issues in release notes.
- [ ] Confirm no known data-loss or security bypass issues remain open.

## Sign-off record

- **Baseline commit / tag:** ____________________
- **Release workflow run / artifacts / checksums verified by:** ____________________
- **Clean-machine matrix completed by (date):** ____________________
- **Prior-release upgrade matrix completed by (date):** ____________________
- **Updater rollback test completed by (date):** ____________________
- **Beta/rc soak window and triage summary:** ____________________
- **Performance sign-off (startup/typing/memory/soak results):** ____________________
- **Accessibility sign-off (Narrator/NVDA/keyboard/high-contrast/scale/RTL notes):** ____________________
- **Security sign-off (`cargo audit`, SBOM, signatures, THREAT_MODEL/SECURITY review):** ____________________
- **Final go/no-go decision and notes:** ____________________
