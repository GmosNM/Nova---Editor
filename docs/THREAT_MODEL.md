# Threat model

This document records the assets, trust boundaries, threats, mitigations, and
secure-default review for Nova 1.0. It describes the intended model enforced
by the code and should be re-reviewed when a boundary changes.

## Scope and assumptions

Nova is a native Windows desktop editor that runs with the privileges of the
signed-in user. It is not a sandbox for untrusted code that the user
deliberately launches. The model assumes:

- The Windows user account, OS, and installed update/extension public keys are
  trusted.
- A workspace opened from disk, a clone, or an archive is untrusted until the
  user approves it.
- Extension authors and package signers are untrusted until explicitly
  trusted, even when a package is validly signed.
- Local AI CLIs are user-installed programs and are trusted at the same level
  as the user's shell.

## Assets

- User source files and unsaved editor buffers.
- Workspace trust decisions and per-user settings.
- AI prompts, terminal contents, environment variables, and log output.
- Extension packages, their signing keys, and extension capabilities.
- Update manifests, update packages, and the installed executable.
- Crash dumps and diagnostics bundles, which can contain workspace paths and
  fragments of source or logs.
- The reliability of the executable and its release artifacts.

## Trust boundaries

| Boundary | Entering side | Enforced by |
| --- | --- | --- |
| Workspace -> privileged features | Workspace contents and project files | Workspace trust prompt and capability checks |
| Project task -> shell | Task definitions and run configurations | Trust gate plus optional `tasks.allowed_commands` allowlist |
| Extension -> host | WASM bytes, manifests, and extension API calls | Fresh `wasmi` instance, capability checks, fuel, memory, I/O, timeout, path confinement |
| Extension -> network | Manifest network hosts | Host allowlist and trusted-workspace requirement |
| Remote update -> disk | Release metadata, checksums, and executable over HTTPS | GitHub Releases API plus `SHA256SUMS.txt`/asset digest cross-check (default), or Ed25519 signature and trusted key (custom manifest); HTTPS, size and SHA-256 checks, staging and rollback |
| Claude/AI CLI output -> editor | CLI stdout/stderr and generated content | Explicit user commands, trust gate for edits/commands, no stored provider credentials |
| Marketplace -> installer | Downloaded `.nova` package | HTTPS host allowlist, Ed25519 signature policy, workspace trust review |
| File path -> file system | Workspace paths and user input | Canonicalization, workspace confinement for extensions, long-path support, atomic saves |
| Process -> external services | Crash report upload, update fetch, and uninstall feedback | Opt-in crash upload, HTTPS-only endpoints, explicit push confirmation; uninstall feedback is user-initiated and shown in the uninstaller; relay holds the GitHub token server-side |

## Threats and mitigations

### Malicious or unknown workspace

A cloned repository can contain task definitions, debug configurations,
extension recommendations, or AI instructions that try to execute code on
open.

- Opening a workspace starts in restricted mode.
- Restricted mode blocks project tasks, run configurations, AI commands that
  edit or run commands, debug adapter installation and launches, and
  extensions that request workspace, process, or network capabilities.
- Approval is remembered per canonical workspace root and can be revoked.
- An empty task allowlist is intentionally permissive after trust; users
  opening unfamiliar projects should configure `tasks.allowed_commands`.

### Command execution abuse

Tasks and debug launches can execute arbitrary programs once trusted.

- Task commands are matched against the configured allowlist using program
  path/name/stem or full command-line wildcard patterns.
- Debug attach and privileged launch configurations require confirmation.
- Git push requires confirmation before contacting a remote.
- Terminal auto-run is **N/A** for 1.0: Nova has no project-file or startup
  hook that runs terminal commands on open, and every terminal session is
  user-initiated. The internal `startup_command` parameter is never supplied
  with a command. Project tasks and run configurations are separate explicit
  user actions gated by workspace trust and the command allowlist.

### Extension sandbox escape or resource exhaustion

A malicious extension could try to read unrelated files, open sockets, spawn
processes, or consume the UI thread.

- Extensions run in a fresh `wasmi` WebAssembly sandbox per invocation.
- Host checks capabilities (`ui`, `workspaceRead`, `workspaceWrite`,
  `network`, `process`) before each host call.
- Paths are confined to the workspace; fuel, memory, I/O budgets, and timeouts
  bound execution.
- Network access requires a non-empty host allowlist. The sandbox permits
  plain HTTP to allowlisted hosts; prefer HTTPS hosts in manifests.
- Workspace trust strips privileged capabilities in restricted workspaces.

### Supply-chain or tampered extension

A downloaded package could be modified in transit or published by an
untrusted signer.

- Packages carry Ed25519 signatures.
- Trusted signatures install by default; untrusted signers are rejected until
  the user reviews and trusts that key.
- Tampered or malformed signatures are always rejected.
- Unsigned packages require explicitly enabling the unsigned-install policy.
- Marketplace downloads are restricted to an HTTPS host allowlist.

### Malicious or tampered update

An attacker could serve a forged manifest or downgraded/replayed executable.

- The default GitHub Releases path requires HTTPS to `api.github.com`/`github.com`,
  selects a release from `GmosNM/Nova---Editor`, checks the version against the
  configured channel, downloads `SHA256SUMS.txt` and the matching
  `Nova-<version>-x64.exe`, and verifies the package size and SHA-256
  (cross-checking the GitHub asset digest when using the API) before staging.
  If the GitHub API is unavailable or rate-limited, it falls back to the
  public `releases.atom` feed and direct HTTPS release asset URLs, still
  verifying the package against `SHA256SUMS.txt`, size limits, and the staged
  package SHA-256. It trusts GitHub repository control and TLS for the release
  metadata; compromise of the GitHub repository/account could publish a
  malicious update, as with any GitHub-hosted release channel.
- Custom update manifests require HTTPS and Ed25519 signatures from configured
  trusted keys.
- Channel, version, package size, and SHA-256 are verified before staging.
- The previous executable is kept; the staged executable is started with a
  startup health check and rolled back if it fails.
- Automatic checks run at startup and every 6 hours by default and can be
  disabled in Settings; manual checks remain available.
- Update signing and Authenticode secrets are supplied only by CI secrets and
  temporary runner files are removed in an `always()` cleanup step.

### Uninstall feedback abuse or privacy leak

The custom uninstaller sends free-form feedback to a public GitHub issue.

- The in-app UI states that the reason and details are submitted to the GitHub
  issue tracker; submission is user-initiated and best-effort.
- The feedback relay validates size, JSON shape, and HTTPS upstream calls and
  holds the GitHub token server-side; no token is embedded in Nova.
- Operators should rate-limit the relay to limit spam and users should avoid
  including sensitive data in the optional details field.
- Builds without `NOVA_UNINSTALL_FEEDBACK_URL` do not transmit feedback.

### Secret disclosure through logs, diagnostics, or crash reports

Terminal commands, AI requests, environment variables, and URLs can contain
credentials.

- JSON-line logs apply redaction for tokens, authorization headers, URL
  credentials, query secrets, private keys, and sensitive field names.
- Logs rotate by size and retained-file count.
- Crash reports contain redacted panic text, a short log tail, and an optional
  minidump; only the newest 20 reports are retained.
- Crash upload is opt-in, requires an HTTPS endpoint, and runs only for
  report files marked not yet uploaded.
- Diagnostics bundles write redacted configuration and logs into a local ZIP
  and cap their size.

### File-system edge cases

Workspace files may live on network shares, removable drives, deeply nested
paths, or be locked by another process.

- Long Windows paths are handled with extended-length prefixes.
- Writes use atomic save behavior where possible and report permission,
  locking, and missing-drive errors instead of silently discarding buffers.
- Cases where a file disappears or a drive is removed during an operation are
  surfaced as recoverable errors; unsaved buffers remain open.
- Case-insensitive path collisions are detected during workspace operations
  rather than silently overwriting another file.

### Subsystem failure

A crashing terminal, LSP client, Git operation, AI CLI, or extension should
not take down the editor.

- Subsystem failures are contained behind result/error boundaries and shown in
  the status/diagnostics surface.
- Panics are captured by the crash reporter and written locally.

## Secure-default review

Reviewed before 1.0:

- Workspace trust defaults to restricted for every new workspace.
- Task allowlist defaults to empty (permissive after trust) by design; this is
  documented in Settings and SECURITY.md, and users can opt into a strict
  allowlist.
- Extension signing defaults to rejecting untrusted signers and unsigned
  packages.
- Network access from extensions requires an explicit allowlist.
- Automatic GitHub Releases update checks are enabled by default and can be
  disabled; crash upload defaults to off.
- Uninstall feedback is sent only when the user clicks Uninstall and only when
  a feedback relay URL was configured at build time.
- Shell integration is per-user and opt-out via `--unregister-shell` or
  Settings.
- No provider API keys are stored by Nova; AI calls use user-installed CLIs.

## Out of scope and known limitations

- Nova does not attempt to contain code executed with user approval, such as a
  task command, a debuggee, or an AI CLI action.
- Extension HTTP allowlists do not prevent an allowlisted host from being
  compromised; treat extension network hosts as part of the extension's trust
  boundary.
- Unsigned extension installation is an explicit user policy and is not a
  security boundary.
- Authenticode timestamp and trust depend on the configured certificate and
  the Windows trust store.
