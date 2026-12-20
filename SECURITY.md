# Security policy

## Supported versions

| Version | Supported |
| --- | --- |
| 1.0.x | Yes |
| 1.0.0-rc prereleases | Yes (superseded by 1.0 stable fixes) |
| Pre-1.0 development builds | No |

Security fixes are made on the current 1.0 release line. Users should update to
the latest stable release before reporting an issue that may already be fixed.
Unsigned release candidates may be published with `SHA256SUMS.txt` checksums
but without Authenticode or update-manifest signatures. Signed prerelease and
stable artifacts are produced only by the signed release workflow once signing
secrets are configured. Always verify downloads against `SHA256SUMS.txt` and
Authenticode signatures where published; see
[docs/RELEASE_NOTES.md](docs/RELEASE_NOTES.md) and
[docs/RC_CHECKLIST.md](docs/RC_CHECKLIST.md) for current release verification
status.

## Reporting a vulnerability

Please report suspected vulnerabilities privately through GitHub private
vulnerability reporting:

https://github.com/GmosNM/Nova---Editor/security/advisories/new

Do not open a public issue for an unpatched vulnerability. Include:

- The Nova version, Windows version, and build artifact used (installer,
  portable ZIP, or source build).
- Reproduction steps or a proof of concept.
- The affected subsystem (workspace trust, tasks, terminal, debug adapters,
  extensions, updater, shell integration, AI integration, or file handling).
- Any relevant redacted logs or diagnostics. Do not include real secrets,
  tokens, or private source code.

You can expect an initial acknowledgement, an assessment of impact, and a
coordinated disclosure plan. Please allow time for a fix and release before
publishing details.

## Security model

Nova is a local-first Windows editor. It has no hosted account system, does
not store AI provider credentials, and delegates AI requests to user-installed
CLI tools. Security boundaries are enforced locally:

### Workspace trust

Opening a workspace puts it in restricted mode until the user approves the
**Workspace trust** prompt. In restricted mode Nova still allows editing and
navigation, but disables:

- Project task execution and run configurations.
- AI commands that edit or run workspace commands.
- Debug adapter installation and debug launches.
- Extensions that request workspace, process, or network capabilities.

Trust is recorded per canonical workspace root and can be revoked from the
workspace UI. See [docs/THREAT_MODEL.md](docs/THREAT_MODEL.md) for the trust
boundaries and abuse cases.

### Command execution

Tasks run in the embedded terminal after workspace trust is granted. The
`tasks.allowed_commands` setting can restrict task commands to program names,
wildcard patterns, or full command-line patterns. An empty allowlist allows
any task command after the workspace is trusted; set an allowlist when opening
unfamiliar projects. Debug attach and privileged launch configurations require
confirmation, and Git push shows a confirmation before contacting a remote.
Terminal auto-runs are not applicable in 1.0: Nova has no project-file or
startup hook that executes terminal commands on open; terminal sessions are
user-initiated.

### Extensions

Extensions are declarative packages plus optional WebAssembly modules executed
in a fresh `wasmi` sandbox per invocation. The host enforces capability checks,
workspace-confined paths, network host allowlists, fuel/memory limits, I/O
budgets, and timeouts.

Packages are signed with Ed25519. Trusted signatures install by default;
unsigned packages require explicitly enabling the unsigned-install policy, and
untrusted signers are rejected unless the user reviews and trusts that key.
Tampered or malformed signatures are always rejected. Workspace trust strips
privileged extension capabilities. See
[docs/EXTENSION_API.md](docs/EXTENSION_API.md) for the full contract.

### Updates

By default Nova checks GitHub Releases for `GmosNM/Nova---Editor` and verifies
the matching x64 executable against the release's `SHA256SUMS.txt` asset and
the GitHub asset digest when present before staging; updates are installed on
the next restart with a startup health check and rollback. Custom update
manifests remain available and are signed with Ed25519 over HTTPS; Nova verifies
the channel, version, signature, size, and SHA-256 digest before staging. The
updater keeps the previous executable, runs the staged executable with a
startup health check, and rolls back if the new version fails. Automatic
checking (startup and every 6 hours) is enabled by default and can be disabled
in Settings; manual checking is available in Settings and from
`Nova update check`.

### Uninstall feedback

The custom uninstaller (`Nova.exe --uninstall` / `NovaSetup.exe`) asks for an
uninstall reason and optional details, then submits them to the HTTPS relay
configured at build time via `NOVA_UNINSTALL_FEEDBACK_URL` (see
`services/uninstall-feedback/`). The relay holds the GitHub token server-side
and opens a repository issue; no token is embedded in Nova. Submission is
best-effort and shown on the uninstall summary; builds without a configured
relay keep feedback local and display a warning.

### Logs, crash reports, and diagnostics

Logs are JSON lines with rotation and redaction for tokens, authorization
headers, URL credentials, query secrets, private keys, and sensitive field
names. Crash reports are written locally by default with redacted panic text,
a short log tail, and an optional minidump. Uploading crash reports is opt-in
and requires an HTTPS endpoint. Diagnostics bundles redact configuration and
logs before export.

### Network access

Nova uses the system `curl` executable for HTTPS GitHub Releases/update,
uninstall-feedback, and crash-upload requests. Extension HTTP access is limited
to allowlisted hosts declared in the manifest and is available only in trusted
workspaces. The extension marketplace search uses the Microsoft Visual Studio
Marketplace endpoint and enforces an HTTPS download host allowlist.

## Dependency and release security

- `Cargo.lock` is committed and CI runs `cargo audit` against the RustSec
  advisory database.
- Release workflows build with `--locked`, generate a CycloneDX SBOM and
  dependency inventory, sign executables and MSI installers with Authenticode,
  sign update manifests with Ed25519, verify signatures, generate
  `SHA256SUMS.txt`, and attest build provenance.
- Release publication fails unless code-signing and update-signing secrets are
  configured. See [docs/RELEASE.md](docs/RELEASE.md) and
  [docs/DEPENDENCY_AUDIT.md](docs/DEPENDENCY_AUDIT.md).
- Security boundaries, trust decisions, and known 1.0 limitations are described
  in [docs/THREAT_MODEL.md](docs/THREAT_MODEL.md),
  [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md), and
  [docs/EXTENSION_API.md](docs/EXTENSION_API.md). Final security sign-off
  (`cargo audit`, SBOM/checksums/signatures, threat-model and secure-default
  review) is recorded in [docs/RC_CHECKLIST.md](docs/RC_CHECKLIST.md).
- Contributors should follow [CONTRIBUTING.md](CONTRIBUTING.md), including the
  migration/security review expectations and zero-secret-in-repo rule; never
  include real signing keys, tokens, or private source in issues, crash
  reports, or diagnostics bundles. See [docs/TROUBLESHOOTING.md](docs/TROUBLESHOOTING.md)
  and [docs/FAQ.md](docs/FAQ.md) for what diagnostics collect and how to report
  crashes through the issue templates.

## Secure defaults summary

- Crash upload is disabled; automatic GitHub Releases update checks are enabled
  and can be disabled in Settings.
- Workspace trust is required for tasks, AI commands, debug adapters, and
  privileged extension capabilities.
- Updates require HTTPS and a matching SHA-256 digest from `SHA256SUMS.txt` /
  GitHub asset digest (default) or a trusted Ed25519 manifest key (custom).
- Logs and diagnostics redact sensitive values.
- Extension network hosts are allowlisted and workspace access is confined.
