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
| Extension API migration | Locally complete | Native `extension.json` API v2 contract (`EXTENSION_API_VERSION = 2`; accepts `apiVersion` 1 and 2, migrates legacy explicit `apiVersion: 0` to 2, rejects newer versions) with snake_case/camelCase aliases, categories, dependencies, `debugAdapters`/`taskProviders`, and `when` clause validation/evaluation. JavaScript extensions use the Node.js host and `@nova/api`; legacy third-party manifest/package import is removed. Tests in `src/extensions/manifest.rs`, `context.rs`, `registry.rs`, `js_host.rs`, and `js_bridge.rs`; docs updated in [EXTENSION_API.md](EXTENSION_API.md). |
| Documentation refresh | Locally complete | `docs/USER_GUIDE.md`, `TUTORIALS.md`, `TROUBLESHOOTING.md`, `FAQ.md`, `ARCHITECTURE.md`, `MIGRATIONS.md`, `RELEASE_NOTES.md`, `CONTRIBUTING.md`, refreshed `SECURITY.md` and cross-links; docs consistency pass updated README, ROADMAP, RELEASE_NOTES, QUALITY_GATES, BENCHMARKS, USER_GUIDE, ACCESSIBILITY, RC_CHECKLIST, and MANUAL_VERIFICATION (settings versions 0–4/current 5, LSP document features/AI/localization scope, enforced benchmark budgets, unsigned rc vs signed release wording). |
| Multi-server LSP | Locally complete | `LspClient` now manages a primary server plus concurrent `PeerServer` instances per language/document: aggregate capability union, preferred-server ordering (first becomes primary), diagnostics merged across servers, document open/change/save and diagnostics pull broadcast to all servers, feature requests routed/arbitrated by capability, peer recovery/shutdown, and effective state/status/program labels. Fixture `tests/fixtures/lsp_fixture.ps1` gained `core` and `secondary` modes; tests `concurrent_multi_server_lsp_unions_capabilities_merges_diagnostics_and_routes_requests` and `multi_server_lsp_honors_preferred_server_and_arbitrates_missing_capabilities` pass locally alongside all 71 existing LSP tests. CI run `50685262554` exposed a temp-path canonicalization mismatch in `diagnostics_for_path`/root containment; fixed in `src/lsp/client.rs` by canonicalizing and extended-prefix-normalizing path/root matching, with aliased-path regression assertions in `src/lsp/tests.rs`; CI run `50752303894` on `1e046ca` confirms the fix. |
| Git performance benchmark/target | Locally complete | `git_operations_latency_benchmark` (`src/app/benchmarks.rs`) creates a disposable 200-line repository and asserts published medians: status ≤ 400 ms, unstaged/staged diff ≤ 400 ms, stage ≤ 250 ms, commit ≤ 300 ms, 100-entry history ≤ 400 ms, full cycle ≤ 1500 ms. Local suite-build run passed (status 232.8 ms, diff 262.6 ms, stage 33.2 ms, commit 62.4 ms, history 33.1 ms, cycle 887.2 ms). CI performance job runs it in release mode and uploads `dist/git-benchmark.txt`; `BENCHMARKS.md`, `docs/QUALITY_GATES.md`, and `ROADMAP.md` updated. Pushed in `d5179cb` and included in `v1.0.0-rc.3`; the CI performance job passed on `467b39c` (run `50685262554`) and on rc.3 candidate `1e046ca` (run `50752303894`). |
| CI on current candidate | rc.9 CI in progress; rc.8/rc.7/rc.6/rc.5/rc.4 superseded; rc.3 PASS | Push CI run [`51111730305`](https://github.com/GmosNM/Nova---Editor/actions/runs/51111730305) on `289b46f` (rc.9 candidate) was in progress at release publication. The rc.8 candidate run [`51102099125`](https://github.com/GmosNM/Nova---Editor/actions/runs/51102099125) on `065d94c` was in progress at rc.8 publication and was superseded by later pushes; extensions catalog workflow run [`51100337152`](https://github.com/GmosNM/Nova---Editor/actions/runs/51100337152) succeeded on `39fb0b7`. The rc.7 candidate run [`50929993497`](https://github.com/GmosNM/Nova---Editor/actions/runs/50929993497) on `ad6804e` was in progress at rc.7 publication and was superseded by later pushes. The rc.6 candidate run [`50800306209`](https://github.com/GmosNM/Nova---Editor/actions/runs/50800306209) on `8ed5045` was cancelled after the rc.7 push. The rc.5 candidate run [`50786892934`](https://github.com/GmosNM/Nova---Editor/actions/runs/50786892934) on `a51d760` was cancelled, and the rc.4 candidate run [`50780675955`](https://github.com/GmosNM/Nova---Editor/actions/runs/50780675955) on `625a900` was cancelled (its Dependency audit job had succeeded). Earlier rc.3 run [`50752303894`](https://github.com/GmosNM/Nova---Editor/actions/runs/50752303894) on `1e046ca` passed all three jobs; earlier rc.2 run [`50678101613`](https://github.com/GmosNM/Nova---Editor/actions/runs/50678101613) on `2a922a9` also passed. Earlier rc.3 run [`50685262554`](https://github.com/GmosNM/Nova---Editor/actions/runs/50685262554) on `467b39c` failed Tests/soak on the multi-server diagnostic temp-path alias (fixed by path canonicalization), and [`50688373086`](https://github.com/GmosNM/Nova---Editor/actions/runs/50688373086) on `5a25707` passed audit and startup/typing/SBOM but failed the language-status viewport test and idle benchmark due to the benchmark clock resetting after warmup (fixed by enlarging the panel and keeping egui time monotonic/isolating update checks). Runs on `d5179cb` and `416443c` were cancelled after superseding pushes. |
| LSP document features UI | Locally complete | Semantic tokens, code lenses, folding ranges, and document links are implemented end-to-end: `LspConfig` flags (`semantic_tokens`, `code_lens`, `folding_ranges`, `document_links`; serde default true), `src/app/lsp_ui.rs` helpers and link/code-lens execution, merged fold state in `layout.rs`/`view.rs`, settings/document-feature UI strings in `dialogs.rs`, commands `open_document_link` and `run_code_lens` in `commands.rs`, language status counts in `lsp_tools.rs`, and fixture-driven tests `document_features_render_fold_and_execute_commands` and `semantic_token_colors_and_link_fragments_cover_modifiers`. |
| Localization coverage | Partial (documented) | Built-in `en`/`es`/`fr`/`de`/`pt-BR`/`ar` catalogs cover the Settings shell/sections, LSP document-feature controls, accessibility/release controls, and selected command labels; remaining chrome/dialogs (including new extension/marketplace, index-status, language-status, and installer/uninstaller surfaces) still fall back to English or user locale overlays. RTL mirroring remains partial (shell chrome and Settings navigation), and epaint/egui 0.38 has no bidirectional text shaping; scope is documented in [ACCESSIBILITY.md](ACCESSIBILITY.md). |
| Benchmark enforcement | Locally complete (post-rc.6 tightening; re-measurement below) | `src/app/benchmarks.rs` enforces median ≤ 8.0 ms (`TYPING_MEDIAN_BUDGET_MS`) in `ten_thousand_line_typing_budget`, `split_file_typing_benchmark`, `large_file_typing_and_project_search`, and `hundred_mb_large_file_typing_budget`; the large-file test also enforces project listing ≤ 250 ms and search ≤ 500 ms; `ui_memory_profile_benchmark` asserts workspace RSS/private growth ≤ 128 MB; `idle_cpu_and_memory_leak_benchmark` asserts idle CPU ≤ 3%, frame work ≤ 5%, handle growth ≤ 16, and final-batch private growth ≤ 16 MB/handles ≤ 16. Startup script defaults are warm 750 ms/cold target 2000 ms. Earlier release-profile run under the prior 16.7 ms/512 MB/64 MB budgets passed: 10k 0.88 ms, split 4.0 ms, large-file 0.6 ms, 100 MiB 0.39 ms; UI/workspace RSS growth ~12.9 MB; idle CPU 0.52% / frame work 3.80%, handles stable at 182, leak private batches <1 MB growth. CI performance job runs all four typing/large-file tests and both memory/idle tests, uploading `dist/typing-benchmark.txt` and `dist/memory-benchmark.txt` alongside Git/startup/SBOM artifacts. |
| Tagged build with signing secrets | **External** | Unsigned prerelease `v1.0.0-rc.9` published from `289b46f` ([release](https://github.com/GmosNM/Nova---Editor/releases/tag/v1.0.0-rc.9), release id `493179354`) with `NovaSetup.exe`, standalone exe, portable ZIP, SBOM/inventory, `SHA256SUMS.txt`, and notes; 7 assets and SHA-256 digests verified (standalone/setup `adc63bc4d4eca5e86b86dd3db396e29090c292f86cae392526ae3759cd3aef0a`, portable ZIP `4adc362aae4bb2271b9302936aa3d72e72293f429f642aa85850a963a6eafb66`, SBOM `8089f4e4132bed2cbd07b96be17b5f6802f0adfbbc482bf8a03f09eece94950d`, dependencies `24cac48f238eeb78947962e2752d9af0938d19ea7306c2c32183084669a559c8`, `SHA256SUMS.txt` `388b82dd38845bd0df733919d8000472e471d1d27b56f585c00a2b03698199b3`, `RELEASE_NOTES.md` `40cd14011ac02583cebfc04dc49b1d8053854796f169ec27762f596dc1415941`). Previous `v1.0.0-rc.8` published from `065d94c`; `v1.0.0-rc.7` published from `ad6804e`; `v1.0.0-rc.6` published from `8ed5045`; `v1.0.0-rc.5` from `a51d760`; `v1.0.0-rc.4` from `625a900`; `v1.0.0-rc.3` from `1bd5deb`. Signed `Release` run [`51111738429`](https://github.com/GmosNM/Nova---Editor/actions/runs/51111738429) on `289b46f` failed at `Prepare signing material` because `WINDOWS_CERT_PFX_BASE64` and `WINDOWS_CERT_PASSWORD` remain unset (`NOVA_UPDATE_SIGNING_KEY` and `NOVA_EXTENSION_SIGNING_KEY` are configured as encrypted repository secrets; values not logged/committed). Prior signed runs `51102093769` on `065d94c`, `50929993345` on `ad6804e`, `50800314856`, `50786893660`, `50780675897`, `50684873541`, and `50678340823` failed identically because no trusted Authenticode certificate/PFX is available. Run the signed workflow for `1.0.0` and record run URL/artifacts/checksums after the Authenticode certificate secrets are configured. `NOVA_UNINSTALL_FEEDBACK_URL` is also needed for live uninstall-feedback issue creation (deploy `services/uninstall-feedback/`). |
| Clean-machine install/upgrade/uninstall | **External** | Pending clean Windows 10/11 VM matrix below; no clean-VM results are claimed in this pass. Automated tests cover portable marker, CLI, shell registration, and setup/uninstall logic. |
| Updater rollback test | **External** | Automated health-cycle/rollback tests pass; controlled VM reproducer/log evidence for a deliberately failing candidate is still pending. |
| Community beta/rc soak and triage | **External** | Unsigned `v1.0.0-rc.9` (and prior `rc.8`/`rc.7`/`rc.6`/`rc.5`/`rc.4`/`rc.3`/`rc.2`) prerelease published; signed prerelease, announcement, community soak window, and triage evidence remain pending. GitHub issues/PRs open: 0 at check time (2026-12-22). |
| Final performance sign-off | CI/local evidence recorded; long soak/sign-off pending | CI performance job passed on `2a922a9`: startup cold median 344.0 ms / warm 136.2 ms (budgets 3000/1000 ms), 10k typing 0.41 ms, split 1.5 ms; local rerun cold 264.9 ms / warm 291.9 ms, typing/large-file/memory benchmarks passed. CI performance job also passed on rc.3 evidence commit `467b39c` (run `50685262554`) and on rc.3 candidate `1e046ca` (run `50752303894`), and local release-profile reruns of all four typing/large-file benchmarks plus memory/idle benchmarks passed with enforced budgets (details below). The 7200 s (~10 h) soak and maintainer sign-off remain pending. |
| Final accessibility sign-off | **External/manual** | Pending Narrator/NVDA and keyboard checklist in [ACCESSIBILITY.md](ACCESSIBILITY.md) on the release build; not executed in this pass. |
| Final security sign-off | Audit/SBOM/checksums pass; signed artifacts + final review pending | CI `cargo audit` job succeeded on `2a922a9` (run `50678101613`, job `156377275730`), on `467b39c` (run `50685262554`), on rc.3 candidate `1e046ca` (run `50752303894`), on rc.4 candidate `625a900` (run `50780675955`, Dependency audit job), and on rc.6 evidence head `bb5f3ae` (run `50801502173`, job `156776615350`). SBOM/dependency export validated locally for rc.9 and published rc.9 asset SHA-256 digests verified; rc.9 push CI (run `51111730305`) was in progress at publication (rc.8 CI run `51102099125` was in progress at rc.8 publication; rc.7 CI run `50929993497` was in progress at rc.7 publication). `NOVA_UPDATE_SIGNING_KEY` and `NOVA_EXTENSION_SIGNING_KEY` are configured as encrypted repository secrets; signed artifacts/signatures and final THREAT_MODEL/SECURITY review remain pending because the Authenticode certificate secrets are not yet configured. |
| Development update channel | Locally complete | `UpdateChannel::Development` plus Settings > Diagnostics & updates **Check commits** / **Add commits & build** controls; validates the Nova source checkout, fetches/fast-forwards a clean tracked tree, builds release `Nova.exe` with Cargo (isolating the target dir when it would overwrite the running binary), stages via the existing restart/health/rollback flow, and keeps development state applicable regardless of version ordering. Post-rc.4 polish on `main` adds branch/specific-commit targeting (including commit selection from the list), streaming Cargo progress/logs, **Cancel build**, optional `cargo check`/`cargo test` before staging, and **Restore previous build** via the existing backup/restart/health-check path. Tests cover parsing, commit logs, branch/commit selection, dirty-tree refusal/fast-forward, cancellation events, staging/version ordering, previous-build rollback staging, and UI controls (`platform::updater::tests`, `settings_development_mode_shows_commit_controls`); the base channel was included in `v1.0.0-rc.4` (`e0eb55a`/`625a900`), and the polish is included in `v1.0.0-rc.5` (`a85342c`/`a51d760`). |
| 1.1.0–1.3.0 milestone implementation (included in rc.6) | Locally complete except partial localization/RTL | In `3bebbc1`, included in unsigned prerelease `v1.0.0-rc.6` (`8ed5045`): 1.1.0 on-disk workspace index cache/worker refresh/cancellation/invalidation, references/diagnostics/metadata, index health UI, call/type hierarchy, per-root settings/trust/multi-root index behavior, and 100k-file tests; 1.2.0 managed LSP install/update/approval/offline fallback/lifecycle UI, inlay hints/selection ranges/hierarchy/tracing/progress/timeouts/cancel, advanced code actions/refactors with preview, diagnostics triage, and first-class language profiles; 1.3.0 Extension API v2, `when` contexts, dependencies/categories, debug adapters/task providers, native manifest/catalog validation, marketplace categories/updates/offline install/dependency-capability review/signature UX/update rollback/logs, extension CLI `validate`/`test` harness, live icon editor import/export/preview, and modern installer/uninstaller UI with staged progress bar. Full locked suite passed locally (`641 passed, 0 failed, 13 ignored`); signed/external release gates below remain pending. |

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
- [x] Startup benchmark: `scripts/benchmark-startup.ps1 -ExePath target/release/Nova.exe -ColdRuns 2 -WarmRuns 5`
  within warm <1000 ms and cold target <3000 ms budgets; CI artifact reviewed
  for `2a922a9` (cold median 344.0 ms, warm 136.2 ms). Local rerun also passed.
- [x] Enforced benchmarks: all four typing/large-file benchmarks plus
  `ui_memory_profile_benchmark` and `idle_cpu_and_memory_leak_benchmark` per
  [QUALITY_GATES.md](QUALITY_GATES.md) and [BENCHMARKS.md](../BENCHMARKS.md).
- [x] Git operation latency benchmark: `git_operations_latency_benchmark`
  (ignored; local suite-build run passed within published targets; see
  post-rc.2 verification record below). CI performance job runs it in release
  mode and uploads `dist/git-benchmark.txt`; pushed in `d5179cb`/`v1.0.0-rc.3`;
  CI performance job passed on rc.3 evidence commit `467b39c` (run
  `50685262554`) and on rc.3 candidate `1e046ca` (run `50752303894`).
- [ ] Longer local soak (run before stable sign-off; currently pending):
  `scripts/run-soak.ps1 -Seconds 7200 -Iterations 1` (~10 hours across five
  soak surfaces) with no memory/frame/handle failures. Short soak smoke passed
  locally and in CI on `2a922a9`; the 7200 s run has not been executed.

### Verification record

- **Commit SHA:** `2a922a9c65a778e99e5faa977781f5b34ed424a4` (`2a922a9`) — matches tag `v1.0.0-rc.2`.
- **Date:** 2026-12-21 (UTC+03:00)
- **Environment:** Windows 10 x64 local build/test using `D:/R/cargo_home` and
  `D:/R/cargo_target`; GitHub Actions Windows runner for CI evidence.

| Check | Result | Output summary |
| --- | --- | --- |
| `cargo check --locked --all-targets` | PASS | `Finished dev profile`; zero warnings. |
| `cargo test --locked -- --test-threads=1` | PASS | 624 tests: 612 passed, 0 failed, 12 ignored; 99.36 s. |
| Short soak smoke (`8 s`, 1 iteration, release profile) | PASS | 5 passed, 0 failed; 46.53 s. Editing 1068 iterations / peak frame 15.4 ms / growth 0.0 MB; terminal 64 sessions / growth 0.8 MB; Git 13 iterations / 14 commits / growth 0.0 MB; LSP 55 iterations / 19 restarts / growth 0.2 MB; AI 100 iterations / 200 messages / growth 0.3 MB. |
| Migration tests | PASS | `migration`: 3 passed; `legacy_`: 5 passed; `settings_migration`: 2 passed; 0 failed. |
| `cargo audit` | PASS (CI) | Local `cargo-audit` is not installed; CI `Dependency audit` job succeeded on this commit in run `50678101613` (job `156377275730`). |
| CI push checks | PASS | Run `50678101613` on `2a922a9`: Tests and soak smoke, Dependency audit, and Startup/typing/SBOM validation jobs all succeeded. |
| `cargo build --locked --release` | PASS | `Finished release profile`; executable reports `Nova 1.0.0-rc.2`. Release artifacts built and published as unsigned prerelease `v1.0.0-rc.2`; local/published SHA-256 checksums verified, and standalone/portable/setup executables share SHA-256 `41ddfb07a1c2d5470ee65531951673ef7c02aa830b091c773cbac1e95f703d23`. |
| Startup benchmark | PASS (CI + local) | CI artifact (`performance-benchmarks`, run `50678101613`): cold (2 runs) median process-to-first-frame 344.0 ms (window 199.6 ms, app first frame 133.1 ms; 3000 ms target); warm (5 runs) median 136.2 ms (window 43.5 ms, app first frame 94.2 ms; 1000 ms budget). Local rerun: cold median 264.9 ms (window 52.6, app 208.6), warm median 291.9 ms (window 40.5, app 255.6), all PASS. Note: the first local attempt timed out on warm-run log detection and passed immediately on retry. |
| Typing/large-file/memory benchmarks | PASS | CI: 10k lines median 0.41 ms / max 0.67 ms; split median 1.5 ms / max 3.6 ms. Local: 10k lines median 0.64 ms / max 1.25 ms; split median 2.6 ms / max 4.6 ms; large-file/search listing 12.3 ms, search 41.6 ms, scan 29.3 ms, typing median 0.3 ms / max 0.4 ms; 100 MiB first edit 265.25 ms, median 0.35 ms / max 0.38 ms; memory profile UI 13,964 KB RSS / 5,004 KB private, workspace 20,704 KB RSS / 6,948 KB private; idle handles stable at 177 and private memory 5,540–5,964 KB across four 100-cycle batches. |
| Longer local soak (`7200 s`) | PENDING | Not run in this pass; requires roughly 10 hours across five soak surfaces. Short soak smoke passed locally and in CI. |

### Post-rc.2 local gap closure and rc.3 release verification

- **Commit SHA:** `d5179cb` (multi-server LSP + Git latency benchmark), `416443c` (GitHub Releases API 403 Atom-feed fallback), and `1bd5deb285bb8bc1e2126ca778d39b7ef1ecb15d` (`1bd5deb`, version bump) — matches tag `v1.0.0-rc.3`.
- **Date:** 2026-12-21 (UTC+03:00)
- **Scope:** concurrent multi-server LSP support, published Git operation latency benchmark/target, updater rate-limit fallback, rc.3 version/release packaging, plus `ROADMAP.md`, performance/release docs, and CI workflow updates.
- **Environment:** Windows 10 x64 local build/test using `D:/R/cargo_home` and `D:/R/cargo_target`; GitHub Actions Windows runner for CI evidence.

| Check | Result | Output summary |
| --- | --- | --- |
| `cargo check --locked --all-targets` | PASS | `Finished dev profile`; zero warnings on the rc.3 tree. |
| `cargo test --locked -- --test-threads=1` | PASS | 628 tests: 615 passed, 0 failed, 13 ignored; 103.94 s on rc.3 version bump. |
| Multi-server LSP tests | PASS | `concurrent_multi_server_lsp_unions_capabilities_merges_diagnostics_and_routes_requests` and `multi_server_lsp_honors_preferred_server_and_arbitrates_missing_capabilities` pass; all 71 pre-existing LSP tests also pass. |
| Updater feed fallback | PASS | New `github_releases_feed_parser_selects_channels_and_synthesizes_download_urls` test passes; updater tests 9 passed. Live probe with GitHub API returning HTTP 403 resolved `1.0.0-rc.2` via the Atom feed, downloaded the 79,119,872-byte executable over HTTPS, verified it against `SHA256SUMS.txt`, and staged it successfully. |
| Git latency benchmark (ignored; local suite build) | PASS | `git_status_median_ms=232.77` (≤ 400), `git_diff_median_ms=262.59` (≤ 400), `git_stage_median_ms=33.22` (≤ 250), `git_commit_median_ms=62.43` (≤ 300), `git_history_median_ms=33.07` (≤ 400), `git_cycle_median_ms=887.22` (≤ 1500); max values all within targets; 12 measured cycles after 2 warmup cycles; 12.77 s. |
| `cargo build --locked --release` | PASS | `Finished release profile`; executable reports `Nova 1.0.0-rc.3`. |
| Published unsigned prerelease | PASS | `v1.0.0-rc.3` published from `1bd5deb`; 7 assets uploaded and SHA-256 digests verified against `SHA256SUMS.txt`: standalone/setup `4b26eaf14f165f90b3c8847939c661e3ab8432d3e1e45514cac953bd964f7319`, portable ZIP `b6e41eff7754f1b4814397cc020df8285cae4a01419d433f4c9216d0cf77d103`, SBOM `0ec820000d0b539cbc1a8a14cffc0ba64f8fac5480313bf7e22c773a922a6bf8`, dependencies `cd7f9b9746f13fdf8e015e478cef50143b6b30abadcb02779767b10cec2e091d`. |
| CI on pushed rc.3 candidate | PASS | Push CI run [`50752303894`](https://github.com/GmosNM/Nova---Editor/actions/runs/50752303894) on `1e046ca`: Tests and soak smoke, Dependency audit, and Startup/typing/memory/Git/SBOM validation all succeeded. Earlier runs `50685262554` on `467b39c` (multi-server diagnostic path alias) and `50688373086` on `5a25707` (language-status viewport clipping and idle benchmark clock reset) are fixed with regression coverage. Earlier runs on `d5179cb` and `416443c` were cancelled after superseding pushes. |
| Signed Release workflow | FAILED (secrets unset) | Run [`50684873541`](https://github.com/GmosNM/Nova---Editor/actions/runs/50684873541) on `1bd5deb` failed at `Prepare signing material` because Authenticode/update signing secrets are unset; signed artifacts, MSIs, signed update manifests, and trusted keys remain pending. |
| Longer local soak (`7200 s`) | PENDING | Unchanged; not run in this pass. |

### Post-rc.3 local follow-up verification

- **Base commit:** `467b39c` plus follow-up commits `5a25707` and `1e046ca` (pushed with this record).
- **Date:** 2026-12-21 (UTC+03:00)
- **Scope:** LSP document-feature UI (semantic tokens, code lenses, folding ranges, document links), localization catalog coverage/parity, enforced typing/large-file/memory/idle benchmark budgets and CI steps, multi-server diagnostic path canonicalization fix, language-status viewport sizing, idle benchmark clock/update-check isolation, and documentation consistency.
- **Environment:** Windows 10 x64 local build/test using `D:/R/cargo_home` and `D:/R/cargo_target`.

| Check | Result | Output summary |
| --- | --- | --- |
| `cargo check --locked --all-targets` | PASS | `Finished dev profile`; zero warnings. |
| `cargo test --locked -- --test-threads=1` | PASS | 631 tests: 618 passed, 0 failed, 13 ignored; 104.39 s after final CI fixes. Includes `document_features_render_fold_and_execute_commands`, `semantic_token_colors_and_link_fragments_cover_modifiers`, `fixture_diagnostics_panel_terminal_restart_clear_and_language_status`, catalog parity/duplicate/empty-value tests, and multi-server LSP aliased-path regression assertions. |
| Release-profile enforced benchmarks | PASS | `ten_thousand_line_typing_budget` median 0.88 ms / max 2.56 ms; `split_file_typing_benchmark` median 4.0 ms / max 8.4 ms; `large_file_typing_and_project_search` typing median 0.6 ms / max 1.2 ms (search 82.6 ms); `hundred_mb_large_file_typing_budget` first edit 259.85 ms, median 0.39 ms / max 0.72 ms; `ui_memory_profile_benchmark` workspace RSS 20,084 KB / private 6,536 KB (base 7,232 / 1,864 KB; within 512 MB growth budget); `idle_cpu_and_memory_leak_benchmark` (after clock fix) idle CPU 0.52% / frame work 3.80% (≤5%) over 9 frames / 3.00 s, repaint delays 94.3 / 379.7 / 500.0 ms min/median/max, handles stable at 182, four 100-cycle batches private 4,568–4,936 KB from 4,196 KB baseline (<64 MB budget), handles stable at 182 (≤16 growth). |
| Multi-server LSP diagnostic path regression | PASS | `concurrent_multi_server_lsp_unions_capabilities_merges_diagnostics_and_routes_requests` passes including `.`-aliased file/root assertions; full suite passes after the fix. |
| CI run on rc.3 candidate | PASS | [`50752303894`](https://github.com/GmosNM/Nova---Editor/actions/runs/50752303894) on `1e046ca`: Tests and soak smoke, Dependency audit, and Startup/typing/memory/Git/SBOM validation all succeeded. |
| Short soak smoke / long soak (`7200 s`) | PASS / PENDING | Short soak smoke passed in CI run `50752303894` on `1e046ca` (and earlier rc.2/rc.3 runs); the 7200 s soak remains pending. |

### Development-mode and rc.4 prerelease verification

- **Commit SHA / tag:** `625a90088c8c8215574ec8c38163ce771af36777` (`625a900`) / `v1.0.0-rc.4` (unsigned prerelease)
- **Date:** 2026-12-21 (UTC+03:00)
- **Scope:** Development update channel (`e0eb55a`), LSP document-feature UI/localization/enforced benchmark work (`5a25707`), CI benchmark/viewport fixes (`1e046ca`), rc.3 evidence/checklist and expanded post-1.0 roadmap docs (`467b39c`, `9fdcd97`, `dc5663d`), plus rc.4 version bump/packaging.
- **Environment:** Windows 10 x64 local build/test using `D:/R/cargo_home` and `D:/R/cargo_target`; GitHub Actions Windows runner for CI/signed-workflow evidence.

| Check | Result | Output summary |
| --- | --- | --- |
| `cargo test --locked -- --test-threads=1` | PASS | 635 tests: 622 passed, 0 failed, 13 ignored; 108.98 s on rc.4 version bump. Includes development-mode parsing/commit-log/dirty-tree/fast-forward/staging tests and `settings_development_mode_shows_commit_controls`. |
| Development-mode polish (post-rc.4; included in rc.5) | PASS | On `main` after `957b745`: `cargo check --locked --all-targets` clean; full suite 638 tests: 625 passed, 0 failed, 13 ignored (112.13 s). Adds branch/commit targeting, streaming Cargo progress/logs with cooperative cancellation, optional `cargo check`/`cargo test`, and previous-build restore staging/rollback tests plus updated settings UI coverage. |
| `cargo build --locked --release` | PASS | `Finished release profile`; executable reports `Nova 1.0.0-rc.4`. |
| Published unsigned prerelease | PASS | `v1.0.0-rc.4` published from `625a900`; 7 assets uploaded and GitHub `digest` values verified against `SHA256SUMS.txt`: standalone/setup `070f1a21e9ddab0ea1ffc0741196323e4e1ad258367fd3271b5b57cd0d061547`, portable ZIP `e523fd69689d53cf3a676dbfe9310f6cf1d31048d5ff4693c858991362fa5bea`, SBOM `35c80d4ddc0b8fb4e99da8d83f6c08f7c0013c1db27921bb5eeb24c52a2d50f3`, dependencies `08d44d1f7011f936258842500059d9a1bf6e43a8389d248b863769c9d5aba92c`. |
| Signed Release workflow | FAILED (secrets unset) | Run [`50780675897`](https://github.com/GmosNM/Nova---Editor/actions/runs/50780675897) on `625a900` failed at `Prepare signing material`; signed MSIs, signed manifests, and trust keys remain pending until `WINDOWS_CERT_PFX_BASE64`, `WINDOWS_CERT_PASSWORD`, and `NOVA_UPDATE_SIGNING_KEY` are configured. |
| Push CI on rc.4 candidate | IN PROGRESS at publication | Run [`50780675955`](https://github.com/GmosNM/Nova---Editor/actions/runs/50780675955) on `625a900`; Dependency audit job succeeded, Tests/soak and Startup/typing/memory/Git/SBOM validation were still running when rc.4 was published. |
| Longer local soak (`7200 s`) | PENDING | Unchanged; not run in this pass. |

### Development-mode polish and rc.5 prerelease verification

- **Commit SHA / tag:** `a51d7606bee944ce98a607782438c2b0d9553f6c` (`a51d760`) / `v1.0.0-rc.5` (unsigned prerelease)
- **Date:** 2026-12-21 (UTC+03:00)
- **Scope:** development-mode polish (`a85342c`) plus rc.5 version bump and packaging.
- **Environment:** Windows 10 x64 local build/test using `D:/R/cargo_home` and `D:/R/cargo_target`; GitHub Actions Windows runner for CI/signed-workflow evidence.

| Check | Result | Output summary |
| --- | --- | --- |
| `cargo check --locked --all-targets` | PASS | `Finished dev profile`; zero warnings on the rc.5 tree. |
| `cargo test --locked -- --test-threads=1` | PASS | 638 tests: 625 passed, 0 failed, 13 ignored; 112.57 s on rc.5 version bump. One initial run hit a transient timing miss in `ai::provider::tests::fixture_cli_provider_times_out_and_cancels_hanging_commands`; isolated rerun (1.48 s) and full rerun passed. |
| `cargo build --locked --release` | PASS | `Finished release profile`; executable reports `Nova 1.0.0-rc.5`. |
| Published unsigned prerelease | PASS | `v1.0.0-rc.5` published from `a51d760` ([release](https://github.com/GmosNM/Nova---Editor/releases/tag/v1.0.0-rc.5)); 7 assets uploaded and GitHub `digest` values verified against local SHA-256: standalone/setup `56011d999bc3237f0d76df86c595a5b83f74a09733e9f6d4dbc8016e08a63c79`, portable ZIP `a3f92818ba4c7891e4354b82eb100e6bd0e2fa5729aac8ac1d06064be4145b34`, SBOM `ff793224f872bf23e52129c5b0865d3f76092bb1447b7e9b1152ef03f759d93d`, dependencies `a1a7556c973c52732be081c4e079e69030dbe0efdc8b0961232786c27b6a1489`, `SHA256SUMS.txt` `066004665f0299e4eb19076bf325370dd035c65e8b26b02db325b7985b6b24b8`, `RELEASE_NOTES.md` `6c0dba9caf2d093f13633300447de47a423abec03287b45769087fe450deba2b`. |
| Signed Release workflow | FAILED (secrets unset) | Run [`50786893660`](https://github.com/GmosNM/Nova---Editor/actions/runs/50786893660) on `a51d760` failed at `Prepare signing material`; signed MSIs, signed manifests, and trust keys remain pending until `WINDOWS_CERT_PFX_BASE64`, `WINDOWS_CERT_PASSWORD`, and `NOVA_UPDATE_SIGNING_KEY` are configured. |
| Push CI on rc.5 candidate | IN PROGRESS at publication | Run [`50786892934`](https://github.com/GmosNM/Nova---Editor/actions/runs/50786892934) on `a51d760`. |
| Longer local soak (`7200 s`) | PENDING | Unchanged; not run in this pass. |

### Post-rc.5 milestones and rc.6 prerelease verification

- **Commit SHA / tag:** `8ed504539416ae1d391ef9e7030e4c9601db1a53` (`8ed5045`) / `v1.0.0-rc.6` (unsigned prerelease), including `3bebbc1` (post-rc.5 1.1.0–1.3.0 implementation and installer UI) on top of `a51d760` (`v1.0.0-rc.5`).
- **Date:** 2026-12-21 (UTC+03:00)
- **Scope:** 1.1.0 navigation/workspace intelligence, 1.2.0 language-intelligence completion, 1.3.0 extension ecosystem/customization (except full localization/RTL breadth), modern installer/uninstaller UI with staged install progress, and rc.6 version bump/packaging.
- **Environment:** Windows 10 x64 local build/test using `D:/R/cargo_home` and `D:/R/cargo_target`; GitHub Actions Windows runner for CI/signed-workflow evidence.

| Check | Result | Output summary |
| --- | --- | --- |
| `cargo check --locked --all-targets --message-format=short` | PASS | `Finished dev profile`; zero warnings on the rc.6 tree. |
| `cargo test --locked --message-format=short -- --test-threads=1` | PASS | 654 tests: 641 passed, 0 failed, 13 ignored; 113.99 s on the rc.6 version bump. Coverage includes workspace cache persistence/invalidation and 100k-file latency, per-root settings/trust, index status UI, hierarchy panels/code-action previews/diagnostics triage/language profiles, managed LSP install approval/offline fallback, extension API v2/when contexts/dependencies/debug-task contributions, marketplace offline install and broken-update rollback, CLI validate/test harness with fuel-limited runaway rejection, icon/theme import-export, and installer progress ordering. |
| `cargo audit` (CI) | PASS | Dependency audit job [`156776615350`](https://github.com/GmosNM/Nova---Editor/actions/runs/50801502173) succeeded on rc.6 evidence head `bb5f3ae` (equivalent code to `8ed5045` plus release documentation). |
| `cargo build --locked --release` | PASS | `Finished release profile`; executable reports `Nova 1.0.0-rc.6`. |
| Published unsigned prerelease | PASS | `v1.0.0-rc.6` published from `8ed5045` ([release](https://github.com/GmosNM/Nova---Editor/releases/tag/v1.0.0-rc.6)); 7 assets uploaded and GitHub `digest` values verified against local SHA-256: standalone/setup `cfbc17528d3dbc043ac7fdc40a74d8eff2c1b3e85c7e5a6921921262b3b71ad2`, portable ZIP `42ec20464e1b288d4fa37958513f18129ee39572d85044edd9b4515182ad2486`, SBOM `6c4adf7020d665414bbebfac107c03674c44fd08ad5eafdddaeb3b77ed265e41`, dependencies `5fd0427026cdd9a6ecf056f071d7ca44c5922b92524d2b76a8ad61dad085f62b`, `SHA256SUMS.txt` `49191a27a812bba5bed72ddd57adc113726527e788d8f15a0cb1dc91aaac02dd`, `RELEASE_NOTES.md` `91add8a3dc6327708db0e425ce35739c8cf01d9c4ef7ea4f4f39afc311b7eb2e`. |
| Localization/RTL scope | PARTIAL | Built-in catalogs and partial RTL shell/Settings mirroring remain scoped in [ACCESSIBILITY.md](ACCESSIBILITY.md); remaining chrome/dialogs and new extension/index-status/language-status/installer surfaces are English/LTR fallback, and epaint/egui 0.38 does not shape bidirectional text. |
| Signed Release workflow | FAILED (certificate secrets unset) | Run [`50800314856`](https://github.com/GmosNM/Nova---Editor/actions/runs/50800314856) on `8ed5045` failed at `Prepare signing material`; `NOVA_UPDATE_SIGNING_KEY` is now configured as an encrypted repository secret, but `WINDOWS_CERT_PFX_BASE64` and `WINDOWS_CERT_PASSWORD` remain unset because no trusted Authenticode certificate/PFX is available. Signed MSIs, signed manifests, and trust keys remain pending. |
| Push CI on rc.6 candidate | IN PROGRESS at publication | Run [`50800306209`](https://github.com/GmosNM/Nova---Editor/actions/runs/50800306209) on `8ed5045`; the prior rc.5 candidate run `50786892934` was cancelled. |
| Signed release, clean-VM matrix, 7200 s soak, community soak, and final sign-offs | PENDING (external) | Unchanged from rc expectations; no external gate is claimed complete in this pass. |

### Post-rc.6 Windows development-mode end-to-end verification

- **Date:** 2026-12-21 (UTC+03:00), Windows 10 x64 local machine.
- **Application:** isolated copy of the unsigned `v1.0.0-rc.5` release executable at `dist/dev-e2e/app/Nova.exe` (SHA-256 `56011d999bc3237f0d76df86c595a5b83f74a09733e9f6d4dbc8016e08a63c79`, `--version` -> `Nova 1.0.0-rc.5`), isolated data directory `dist/dev-e2e/data` with UTF-8 (no BOM) `config.json`.
- **Fixture source/remote:** local source checkout `dist/dev-e2e/source` and bare remote `dist/dev-e2e/remote.git`, configured branch `dev-e2e` with commits A `c87b1a03738dd15b4dea49c28dfa69ffec79a004` (adds `DEV_E2E_BRANCH.txt`), B `fb26f5f43a79ec839df783decbc375d92305f8e8` (adds `src/main.rs` marker), and C `74f54544eaf094c1b6c3cb10d893b225e6125d57` (updates marker), remote branch tip at C.
- **Evidence archive:** gitignored `dist/dev-e2e/evidence/` contains UIA dumps (`gated-build-uia.txt`, `commit-build-uia.txt`, `dev-app-settings-uia.txt`, `restore-staged-uia.txt`), updater log slices (`log-through-gated-build.jsonl`, `log-through-restore.jsonl`), update state snapshots (`state-gated-build.json`, `state-commit-build.json`, `state-restore-staged.json`, `state-restore-healthy.json`), and restored executable hashes (`hashes-restore.txt`).

| Step | Result | Observed evidence |
| --- | --- | --- |
| Open development channel controls | PASS | Settings > Diagnostics & updates showed channel `development`, source repository `C:\Users\Saleh\Desktop\bu\tt\dist\dev-e2e\source`, branch `dev-e2e`, current version `1.0.0-rc.5`. **Check commits** listed `New commits (2)`: `74f5454 Add dev e2e commit C marker` and `fb26f5f Add dev e2e commit B marker`; log at `13:32:21.847Z`: `Development mode: 2 new commits from dev-e2e (origin/dev-e2e); click Add commits & build or select a commit`. |
| Branch build (A -> C) | PASS | **Add commits & build** fast-forwarded source to `74f5454` (`## dev-e2e...origin/dev-e2e`), ran Cargo build steps 3/4, and staged `1.0.0-rc.6-dev.1797859662.74f5454` (staged SHA-256 `b5ee0257678b04e091ad9e608218671719a62533ed63043d0bd9e8d168ba5ff5`) at log `13:35:36.822Z`; UI reported `Development build ... from commit 74f5454 is staged (2 commits added); use Restart to install update`. |
| Cancel in-progress build (specific commit B) | PASS | Entered full B hash in **Specific commit**, started build (source detached at `fb26f5f`; steps 3/4 Cargo build with `rustc` active), and clicked **Cancel build** at `13:36:37.540Z`; UI/log reported `Development build cancelled`, no `cargo`/`rustc` processes remained, source stayed detached at `fb26f5f`, and the previously staged C build/state and installed rc.5 executable were unchanged (`b5ee025...` staged, `56011d...` installed). |
| Optional check/test gates (branch C) | PASS | Enabled **Run cargo check before building** and **Run cargo test before staging** (both UIA toggles `On`), cleared **Specific commit**, and ran **Add commits & build**; source fast-forwarded to `74f5454`, UI showed step 3/6 `Running cargo check --locked`, then step 4/6 `Running cargo test --locked` with `test result: ok. 641 passed; 0 failed; 13 ignored; 0 measured; 0 filtered out; finished in 63.30s`, then `$ cargo build --locked --release` and `Finished release profile [optimized] target(s) in 13.68s`. Final staged `1.0.0-rc.6-dev.1797859662.74f5454` hash `4bff96fd7feef3ff2738b26b34df313b61b34419bbda93124dc7091c3628793e` at log `13:41:21.313Z` with UI staged status (the check command's own finish line had scrolled out of the 500-line captured log; the build advanced to and completed the test/build/staging steps). |
| Specific-commit build (A) | PASS | Disabled both gates (toggles `Off`), entered full A hash, and ran **Add commits & build**; source detached at `c87b1a0`, steps 3/4 Cargo build ran without gate steps, and staged `1.0.0-rc.6-dev.1797859660.c87b1a0` hash `93c0b85f8997d3256f331b5df29d56367722e4087edf9fd48e5b60874b7308bc` at log `13:42:36.164Z`; UI reported staged. |
| Restart/apply and startup health check | PASS | **Restart to install update** logged `spawned update helper in apply mode` at `13:42:58.414Z`; old PID `91320` exited, new PID `108184` became healthy with no rollback. Installed `dist/dev-e2e/app/Nova.exe` SHA-256 `93c0b85f...` (dev A), backup SHA-256 `56011d...` (rc.5), state phase `healthy`, version `1.0.0-rc.6-dev.1797859660.c87b1a0`, `previous_version: 1.0.0-rc.5`, `installed_at: 2026-12-21T13:43:00.004Z`; new app log reported version `1.0.0-rc.6`, first frame `314.6 ms`, and `update to 1.0.0-rc.6-dev.1797859660.c87b1a0 passed startup health check` at `13:43:00.008Z`. |
| Restore previous build (rc.5) | PASS | Reopened Settings > Diagnostics & updates (current version `1.0.0-rc.6`) and clicked **Restore previous build**; log `staged previous Nova executable for rollback` at `13:43:49.402Z`, state phase `staged`, version `1.0.0-rc.6-rollback.1797860626`, `previous_version: 1.0.0-rc.5`, staged/backup SHA-256 `56011d...`; **Restart to install update** logged helper apply at `13:44:07.759Z`, old PID `108184` exited, new PID `108384` healthy. Installed `Nova.exe` SHA-256 `56011d...` (`--version` -> `Nova 1.0.0-rc.5`), backup SHA-256 `93c0b85f...` (dev A), state phase `healthy`, version `1.0.0-rc.6-rollback.1797860626`, `previous_version: 1.0.0-rc.6`, `installed_at: 2026-12-21T13:44:09.675Z`; new app log reported version `1.0.0-rc.5`, first frame `328.6 ms`, and startup health check passed at `13:44:09.688Z`. |

The isolated executable was stopped after verification and no `cargo`/`rustc` processes remained. Note that development builds report the Cargo base version (`1.0.0-rc.6`) at runtime while the updater records the deterministic `<base>-dev.<commit-unix>.<short-hash>` label; restore/rollback labels use the running dev app's base version.

### Packaged icon themes and rc.7 prerelease verification

- **Commit SHA / tag:** `ad6804e40bc9376ce30cd6c0739f96d2582c10e5` (`ad6804e`) / `v1.0.0-rc.7` (unsigned prerelease), including `8fc6ee8` (packaged icon theme asset/font rendering) on top of `8ed5045` (`v1.0.0-rc.6`).
- **Date:** 2026-12-22 (UTC+03:00)
- **Scope:** extension `contributes.iconThemes` rendering with packaged SVG/PNG assets, ttf/otf icon fonts, qualified theme selection under Settings > UI & icons > File icons, package-root path validation, and bounded theme/asset/font/cache limits; rc.7 version bump/packaging.
- **Environment:** Windows 10 x64 local build/test using a clean detached worktree at `ad6804e` with `D:/R/cargo_home` and `D:/R/cargo_target`; GitHub Actions Windows runner for CI/signed-workflow evidence.

| Check | Result | Output summary |
| --- | --- | --- |
| `cargo check --locked --all-targets --message-format=short` | PASS | `Finished dev profile`; zero warnings on the rc.7 tree. |
| `cargo test --locked --message-format=short -- --test-threads=1` | PASS | 662 tests: 649 passed, 0 failed, 13 ignored; 126.03 s on the rc.7 version bump. Coverage includes icon theme definition/mapping resolution, SVG rasterization, PNG decoding/invalid-input rejection, and bounded icon loading. |
| `cargo build --locked --release` | PASS | `Finished release profile`; executable reports `Nova 1.0.0-rc.7` and contains the `nova-file-icon` asset path. |
| Published unsigned prerelease | PASS | `v1.0.0-rc.7` published from `ad6804e` ([release](https://github.com/GmosNM/Nova---Editor/releases/tag/v1.0.0-rc.7)); 7 assets uploaded and GitHub `digest` values verified against local SHA-256: standalone/setup `4afd08330af194793657d2f45013a9daed526efde2efa1b5e9c4de4ca73bce60`, portable ZIP `398b12fd5cd28ec14f9c83c130e58d3fd8f4aba92fa54d223e6011329c6ee65e`, SBOM `1ffb61798aad11addf569857a750135d6fc7b4b53aa1d4db2ad059077ae6016a`, dependencies `b8223f6b6ecc87b298b23c51a1f8bf1ea358e56cc7da8ef3427fdd174b611cf1`, `SHA256SUMS.txt` `328dc832fd7c1c54bac4dd0d027568bf865a88fc747ede4b7255db9acc10bdff`, `RELEASE_NOTES.md` `5046e064ff70d1f7954802335c1a387dee93e0f79c27d5e1d3d910c85ca9419b`. |
| Signed Release workflow | FAILED (certificate secrets unset) | Run [`50929993345`](https://github.com/GmosNM/Nova---Editor/actions/runs/50929993345) on `ad6804e` failed at `Prepare signing material`; `NOVA_UPDATE_SIGNING_KEY` is configured as an encrypted repository secret, but `WINDOWS_CERT_PFX_BASE64` and `WINDOWS_CERT_PASSWORD` remain unset because no trusted Authenticode certificate/PFX is available. Signed MSIs, signed manifests, and trust keys remain pending. |
| Push CI on rc.7 candidate | IN PROGRESS at publication | Run [`50929993497`](https://github.com/GmosNM/Nova---Editor/actions/runs/50929993497) on `ad6804e`; the prior rc.6 candidate run `50800306209` was cancelled. |
| Longer local soak (`7200 s`) | IN PROGRESS at publication | The full 7200 s LSP soak rerun was still running when rc.7 was published; no completed-soak result is claimed for this pass. |

### Nova-native extension API and rc.8 prerelease verification

- **Commit SHA / tag:** `065d94c40c37db7d7afa61f53d279bd9080b61c6` (`065d94c`) / `v1.0.0-rc.8` (unsigned prerelease), including the Nova-native extension API/catalog and community publishing changes through `39fb0b7` on top of `ad6804e` (`v1.0.0-rc.7`).
- **Date:** 2026-12-22 (UTC+03:00)
- **Scope:** Nova-native Extension API v2 end to end, extension-only language/LSP support (Rust, Python, Web, Systems, Scripting packages), interactive webview/Markdown Preview refinements, official Ed25519 extension signing with missing-language suggestions, community extension PR publishing/catalog updates, and rc.8 version bump/packaging.
- **Environment:** Windows 10 x64 local build/test with `D:/R/cargo_home` and `D:/R/cargo_target`; GitHub Actions workflows for catalog and signed-release evidence.

| Check | Result | Output summary |
| --- | --- | --- |
| `cargo check --locked --all-targets --message-format=short` | PASS | Completed on the rc.8 tree (existing dead-code warnings only). |
| `cargo test --locked --message-format=short -- --test-threads=1` | PASS | 674 passed, 0 failed, 13 ignored; 203.12 s on the rc.8 version bump. |
| `cargo build --locked --release` | PASS | `Finished release profile`; executable reports `Nova 1.0.0-rc.8`. |
| Published unsigned prerelease | PASS | `v1.0.0-rc.8` published from `065d94c` ([release](https://github.com/GmosNM/Nova---Editor/releases/tag/v1.0.0-rc.8)); 7 assets uploaded and GitHub `digest` values verified against local SHA-256: standalone/setup `c596453eedc2db51cd4fb6fd2a004843fe95ada55de7f1faec8439aa0c3bc628`, portable ZIP `fc413ef5186ae8f1278dac75a3273ab3c3cabaaf481695411bf1fe6ea6fe3e62`, SBOM `02901e75046028f7926efba4b295e527b21d25c6adc87f3223863dc0a1ea885b`, dependencies `538030c25ff3bf9fe0a3c110694f636173385009da92273a4df15c085730f531`, `SHA256SUMS.txt` `8b52a812d0ba59bb38be6f4f05eec38409d2c78912c7020480b7b4dc84bc8dbd`, `RELEASE_NOTES.md` `14353dd81571cf85be88397f32c83c40dbf241d2b8edbd8c1feb41291ae9d907`. Public release asset URLs returned HTTP 206 on `release-assets.githubusercontent.com`. |
| Signed Release workflow | FAILED (certificate secrets unset) | Run [`51102093769`](https://github.com/GmosNM/Nova---Editor/actions/runs/51102093769) on `v1.0.0-rc.8` failed at `Prepare signing material`; `NOVA_UPDATE_SIGNING_KEY` and `NOVA_EXTENSION_SIGNING_KEY` are configured as encrypted repository secrets, but `WINDOWS_CERT_PFX_BASE64` and `WINDOWS_CERT_PASSWORD` remain unset because no trusted Authenticode certificate/PFX is available. Signed MSIs, signed manifests, and trust keys remain pending. |
| Push CI on rc.8 candidate | IN PROGRESS at publication | Run [`51102099125`](https://github.com/GmosNM/Nova---Editor/actions/runs/51102099125) on `065d94c`; rc.7 candidate run `50929993497` was in progress at rc.7 publication and was superseded by later pushes. |
| Extensions catalog workflow | PASS | Run [`51100337152`](https://github.com/GmosNM/Nova---Editor/actions/runs/51100337152) on `39fb0b7` succeeded; build, release asset publication, and GitHub Pages deployment jobs passed. Live catalog (7 official entries, `community` flags) and publish guide verified. |
| Longer local soak (`7200 s`) | EVIDENCE INCOMPLETE | No full budget-pass claim for this pass; see remaining release gates and sign-off record. |

### Zero-setup Node.js runtime and rc.9 prerelease verification

- **Commit SHA / tag:** `289b46f5e193866f7fc5740621ad6c731578e1a4` (`289b46f`) / `v1.0.0-rc.9` (unsigned prerelease), including `95a9614` (zero-setup Node.js runtime packaging) on top of `178fe95` (`v1.0.0-rc.8` docs).
- **Date:** 2026-12-22 (UTC+03:00)
- **Scope:** automatic Node.js resolution and packaging, portable `node\node.exe`, compressed SHA-256-verified embedded Node.js payloads for standalone/`NovaSetup.exe`, versioned runtime extraction under the data directory, fresh-profile bundled-extension seeding coverage, and rc.9 version bump/packaging.
- **Environment:** Windows 10 x64 local build/test with `D:/R/cargo_home` and `D:/R/cargo_target`; GitHub Actions workflows for CI and signed-release evidence.

| Check | Result | Output summary |
| --- | --- | --- |
| `cargo check --locked --all-targets --message-format=short` | PASS | `Finished dev profile` on the rc.9 tree (existing dead-code warnings only). |
| `cargo test --locked --message-format=short -- --test-threads=1` | PASS | 678 passed, 0 failed, 13 ignored; 203.14 s on the rc.9 tree. Coverage includes embedded Node.js payload extraction/rejection, bundled extension fresh-profile seeding, and all existing suites. |
| `cargo build --locked --release` | PASS | `Finished release profile`; executable reports `Nova 1.0.0-rc.9`. |
| Zero-setup runtime end-to-end | PASS | Embedded Node.js payloads in the standalone package and `NovaSetup.exe` inflate to the exact 99,943,752-byte runtime (SHA-256 `0f5adbd4ce3862a1e2105a32f0eeef8343ce57292547ca2e41b2f82ffb86dc73`); portable ZIP entries include `node\node.exe`, `Nova.exe`, `Nova.portable`, and `README.txt`. Running the standalone executable with Node.js removed from `PATH` and `NOVA_NODE` unset extracted `runtime\node\0f5adbd4ce3862a1\node.exe` and passed all 4 Markdown Preview extension CLI commands. |
| Published unsigned prerelease | PASS | `v1.0.0-rc.9` published from `289b46f` ([release](https://github.com/GmosNM/Nova---Editor/releases/tag/v1.0.0-rc.9), release id `493179354`); 7 assets uploaded and GitHub `digest` values verified against local SHA-256: standalone/setup `adc63bc4d4eca5e86b86dd3db396e29090c292f86cae392526ae3759cd3aef0a`, portable ZIP `4adc362aae4bb2271b9302936aa3d72e72293f429f642aa85850a963a6eafb66`, SBOM `8089f4e4132bed2cbd07b96be17b5f6802f0adfbbc482bf8a03f09eece94950d`, dependencies `24cac48f238eeb78947962e2752d9af0938d19ea7306c2c32183084669a559c8`, `SHA256SUMS.txt` `388b82dd38845bd0df733919d8000472e471d1d27b56f585c00a2b03698199b3`, `RELEASE_NOTES.md` `40cd14011ac02583cebfc04dc49b1d8053854796f169ec27762f596dc1415941`. |
| Signed Release workflow | FAILED (certificate secrets unset) | Run [`51111738429`](https://github.com/GmosNM/Nova---Editor/actions/runs/51111738429) on `v1.0.0-rc.9` failed at `Prepare signing material`; `NOVA_UPDATE_SIGNING_KEY` and `NOVA_EXTENSION_SIGNING_KEY` are configured as encrypted repository secrets, but `WINDOWS_CERT_PFX_BASE64` and `WINDOWS_CERT_PASSWORD` remain unset because no trusted Authenticode certificate/PFX is available. Signed MSIs, signed manifests, and trust keys remain pending. |
| Push CI on rc.9 candidate | IN PROGRESS at publication | Run [`51111730305`](https://github.com/GmosNM/Nova---Editor/actions/runs/51111730305) on `289b46f`; rc.8 candidate run `51102099125` was in progress at rc.8 publication and superseded by later pushes. |
| Longer local soak (`7200 s`) | EVIDENCE INCOMPLETE | No full budget-pass claim for this pass; see remaining release gates and sign-off record. |

## Tagged signed build

- [x] `Cargo.toml` version matches tag (`1.0.0-rc.9`/`1.0.0` without `v`);
  verified `v1.0.0-rc.9` -> `289b46f5e193866f7fc5740621ad6c731578e1a4`
  (earlier `v1.0.0-rc.8` -> `065d94c40c37db7d7afa61f53d279bd9080b61c6`,
  `v1.0.0-rc.7` -> `ad6804e40bc9376ce30cd6c0739f96d2582c10e5`,
  `v1.0.0-rc.6` -> `8ed504539416ae1d391ef9e7030e4c9601db1a53`,
  `v1.0.0-rc.5` -> `a51d7606bee944ce98a607782438c2b0d9553f6c`,
  `v1.0.0-rc.4` -> `625a90088c8c8215574ec8c38163ce771af36777`, and
  `v1.0.0-rc.3` -> `1bd5deb285bb8bc1e2126ca778d39b7ef1ecb15d`).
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

**Status (2026-12-21):** Not executed in this pass. The scenarios above require
clean Windows 10/11 VMs; automated coverage and local isolated checks passed,
but no clean-machine results are claimed.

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

**Status (2026-12-21):** Automated manifest/health-cycle/rollback tests pass,
but the manual signed-manifest/VM checks and rollback reproducer above remain
pending.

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

**Status (2026-12-21):** Unsigned prerelease `v1.0.0-rc.6` (and prior `rc.5`/`rc.4`/`rc.3`/`rc.2`)
is published with notes and checksums, and the repository has 0 open issues/PRs
at check time; signed artifact publication, community announcement/soak, and
triage remain pending.

## Sign-off record

- **Baseline commit / tag:** `289b46f5e193866f7fc5740621ad6c731578e1a4` / `v1.0.0-rc.9` (unsigned prerelease; prior `v1.0.0-rc.8` at `065d94c40c37db7d7afa61f53d279bd9080b61c6`, `v1.0.0-rc.7` at `ad6804e40bc9376ce30cd6c0739f96d2582c10e5`, `v1.0.0-rc.6` at `8ed504539416ae1d391ef9e7030e4c9601db1a53`, `v1.0.0-rc.5` at `a51d7606bee944ce98a607782438c2b0d9553f6c`, `v1.0.0-rc.4` at `625a90088c8c8215574ec8c38163ce771af36777`, `v1.0.0-rc.3` at `1bd5deb285bb8bc1e2126ca778d39b7ef1ecb15d`)
- **Release workflow run / artifacts / checksums verified by:** Unsigned rc.9 release assets and `SHA256SUMS.txt` verified locally and against GitHub asset digests (7 assets, release id `493179354`; standalone/setup SHA-256 `adc63bc4d4eca5e86b86dd3db396e29090c292f86cae392526ae3759cd3aef0a`, portable ZIP `4adc362aae4bb2271b9302936aa3d72e72293f429f642aa85850a963a6eafb66`, SBOM `8089f4e4132bed2cbd07b96be17b5f6802f0adfbbc482bf8a03f09eece94950d`, dependencies `24cac48f238eeb78947962e2752d9af0938d19ea7306c2c32183084669a559c8`, `SHA256SUMS.txt` `388b82dd38845bd0df733919d8000472e471d1d27b56f585c00a2b03698199b3`, `RELEASE_NOTES.md` `40cd14011ac02583cebfc04dc49b1d8053854796f169ec27762f596dc1415941`). Push CI run `51111730305` on `289b46f` was in progress at publication; rc.8 candidate run `51102099125` was in progress at rc.8 publication and was superseded by later pushes; extensions catalog run `51100337152` on `39fb0b7` succeeded; rc.7 candidate run `50929993497` was in progress at rc.7 publication and was superseded by later pushes; rc.6 candidate run `50800306209` was cancelled after the rc.7 push; rc.5/rc.4 candidates were cancelled; rc.3 push CI run `50752303894` on `1e046ca` passed all three jobs; rc.2 run `50678101613` passed. Signed `Release` run `51111738429` on `v1.0.0-rc.9` failed at `Prepare signing material` because Authenticode certificate secrets remain unset (rc.8 run `51102093769`, rc.7 run `50929993345`, rc.6 run `50800314856`, rc.5 run `50786893660`, rc.4 run `50780675897`, and rc.3 run `50684873541` failed identically); `NOVA_UPDATE_SIGNING_KEY` and `NOVA_EXTENSION_SIGNING_KEY` are configured as encrypted repository secrets, while Authenticode certificate secrets remain unset — signed workflow verification PENDING.
- **Clean-machine matrix completed by (date):** PENDING — not executed (requires clean Windows 10/11 VMs).
- **Prior-release upgrade matrix completed by (date):** PENDING — not executed on clean VMs.
- **Updater rollback test completed by (date):** PENDING — automated health-cycle/rollback tests pass; controlled VM reproducer not run.
- **Beta/rc soak window and triage summary:** PENDING — unsigned `v1.0.0-rc.9` prerelease published 2026-12-22; community announcement/soak/triage not started; 0 open issues/PRs at check time.
- **Performance sign-off (startup/typing/memory/Git/soak results):** Benchmarks PASS locally and in CI for rc.2, on rc.3 evidence commit `467b39c` (run `50685262554`), and on rc.3 candidate `1e046ca` (run `50752303894`, all three jobs); rc.4/rc.5 candidates were cancelled, and rc.6 candidate CI run `50800306209` was cancelled after the rc.7 push; rc.7 candidate CI run `50929993497` was in progress at rc.7 publication and was superseded by later pushes, rc.8 candidate CI run `51102099125` was in progress at rc.8 publication and was superseded by later pushes, and rc.9 candidate CI run `51111730305` was in progress at rc.9 publication; enforced local release-profile typing/large-file/memory/idle runs PASS (see follow-up verification record), and the 7200 s soak (rerun completed under `D:\NovaSoak\lspfix` with wrapper `exit_code: null` after 7353.3 s, so full budget pass is not claimed) and maintainer sign-off remain PENDING.
- **Accessibility sign-off (Narrator/NVDA/keyboard/high-contrast/scale/RTL notes):** PENDING — Narrator/NVDA and manual accessibility checklist not executed.
- **Security sign-off (`cargo audit`, SBOM, signatures, THREAT_MODEL/SECURITY review):** PENDING — CI `cargo audit` passed on rc.2, on `467b39c` (run `50685262554`), on rc.3 candidate `1e046ca` (run `50752303894`), on rc.4 candidate `625a900` (run `50780675955` Dependency audit job), and on rc.6 evidence head `bb5f3ae` (run `50801502173`, job `156776615350`); rc.7 SBOM/checksums verified locally and asset digests verified; rc.8 SBOM/checksums and asset digests verified, while rc.8 candidate CI audit was pending at publication; rc.9 SBOM/checksums and asset digests verified, while rc.9 candidate CI run `51111730305` was in progress at publication. `NOVA_UPDATE_SIGNING_KEY` and `NOVA_EXTENSION_SIGNING_KEY` are configured as encrypted repository secrets; signed artifacts/signatures and final THREAT_MODEL/SECURITY sign-off remain incomplete pending the Authenticode certificate secrets and review.
- **Final go/no-go decision and notes:** Not yet ready for signed 1.0.0 sign-off — complete the external signed-build, clean-VM, rollback, community-soak/triage, accessibility, security, and multi-hour soak gates above. Unsigned `v1.0.0-rc.9` prerelease is published for testing.
