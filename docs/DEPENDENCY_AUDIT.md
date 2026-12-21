# Dependency audit and SBOM process

Nova ships a committed `Cargo.lock` so release and test builds resolve the
same dependency graph. Dependency review happens continuously in CI and on a
fixed cadence before releases.

## Automated gates

- **CI audit job:** `.github/workflows/ci.yml` runs `cargo audit` against the
  RustSec advisory database on every push, pull request, and manual run. A
  known vulnerability fails the job.
- **Locked builds:** CI and release workflows run cargo with `--locked`, so a
  dependency graph cannot change silently without a matching `Cargo.lock`
  update.
- **SBOM validation:** the CI performance job runs
  `scripts/export-sbom.ps1` to confirm `cargo metadata --locked` can produce a
  CycloneDX 1.5 document and dependency inventory.
- **Release artifacts:** the release workflow exports and publishes:
  - `Nova-<version>-sbom.cdx.json` (CycloneDX 1.5 components and dependency
    graph),
  - `Nova-<version>-dependencies.json` (package list, license, repository,
    source, checksum, and `Cargo.lock` SHA-256),
  - provenance attestation for `dist/*`.

## Running locally

```powershell
cargo install cargo-audit --locked
cargo audit

./scripts/export-sbom.ps1 `
  -OutputPath dist/Nova-sbom.cdx.json `
  -InventoryPath dist/Nova-dependencies.json
```

`scripts/export-sbom.ps1` runs `cargo metadata --locked --format-version 1`
from the repository root. Components are source-bearing packages with purls,
licenses, VCS references, and checksums; the root crate metadata is included
without inventing a license that is not declared in `Cargo.toml`. The embedded
native ConPTY runtime (`Microsoft.Windows.Console.ConPTY` 1.25.261218001, MIT)
is also included as a NuGet component with the package and extracted-file
SHA-256 hashes; provenance and the license copy live in
`packaging/conpty/`.

## Lockfile and dependency policy

- Add or update dependencies only with an intentional lockfile change and
  review the lockfile diff as part of the change.
- Prefer already-used crates and minimal feature sets. Remove unused
  dependencies instead of keeping inactive features.
- Do not add crates from untrusted git sources; crates.io packages with
  checksums are preferred.
- Keep build scripts, proc macros, and native dependencies under extra
  scrutiny because they execute or link into the build.
- Pin native binaries to an exact upstream package version with recorded
  SHA-256 hashes, verify them at runtime before loading, and include their
  license in `packaging/`. The pinned ConPTY runtime is verified by the
  handle-leak regression test and terminal soak handle-growth budget.
- `cargo audit` findings must be triaged before a release is published.

## Advisory triage

For each advisory reported by `cargo audit` or a published RustSec advisory:

1. Identify the affected crate, installed version, dependency path, and
   whether the vulnerable code path is reachable in Nova (runtime, build only,
   feature-gated, or platform-specific).
2. Classify severity using the RustSec CVSS score and the actual exposure in
   Nova.
3. Remediate by updating to a fixed version, removing the dependency,
   disabling the vulnerable feature, or applying an upstream patch.
4. If no fix exists, document compensating controls and an expiry date for
   the accepted risk in the release notes; do not silently ignore it.
5. For a vulnerability that could cause data loss, code execution, privilege
   escalation, or secret disclosure, follow `SECURITY.md` and block the
   release until fixed or mitigated.

## Cadence

- Every pull request and push: `cargo audit` and locked build checks.
- Weekly during active development: review advisory feeds and dependency
  update candidates.
- Every release candidate: confirm CI audit passed on the exact commit, review
  the generated SBOM/inventory diff when dependencies changed, and record any
  accepted advisory exceptions in release notes.
- After a RustSec advisory affecting a shipped version: assess impact, prepare
  a patch release on the supported 1.0 line, and disclose as appropriate under
  `SECURITY.md`.
