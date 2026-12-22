Nova portable build
===================

This folder is a self-contained, portable copy of Nova.

Portable mode
-------------
The file `Nova.portable` next to `Nova.exe` enables portable mode. Settings,
logs, crash reports, extensions, and update staging are stored in a `NovaData`
folder created next to the executable instead of under %APPDATA%.

You can also force portable mode from the command line with:

    Nova.exe --portable

If you copy this folder to a read-only location, Nova falls back to its normal
per-user data directory. Remove `Nova.portable` to store data in the standard
per-user location.

Node.js extension runtime
-------------------------
JavaScript extensions and first-party tools need Node.js. Nova checks, in
order: `NOVA_NODE`, bundled Node.js next to `Nova.exe` (`node\node.exe`,
`resources\node\node.exe`, or `runtime\node\node.exe`), an embedded Node.js
runtime in release executables (extracted on first use under
`<data folder>\runtime\node\<digest>\`), `node` on `PATH`, and standard
Windows Node.js install locations. Portable ZIP builds include
`node\node.exe`; the standalone package and `NovaSetup.exe` carry a compressed
Node.js payload, and the installed `Nova.exe` keeps that payload so updates use
the matching runtime without a stale adjacent copy. Native modules load from
the extension's `node_modules` folder when built against the bundled Node.js
ABI. Release packaging scripts resolve Node.js automatically and accept
`-NodePath <node.exe>` to select a specific runtime.

Command line
------------
    Nova.exe [path[:line[:column]] ...]
    Nova.exe --new-window <path>
    Nova.exe --goto <path:line[:column]>
    Nova.exe --new-instance
    Nova.exe --export-diagnostics [bundle.zip]
    Nova.exe --register-shell
    Nova.exe --unregister-shell
    Nova.exe --help

Shell integration
-----------------
Portable mode does not register file associations automatically. Run
`Nova.exe --register-shell` to register per-user "Open with Nova" integration
for the current executable path, and `Nova.exe --unregister-shell` to remove
it. The installer builds register the same integration as part of setup.

Updates
-------
Nova verifies update manifests with Ed25519 signatures and checks the SHA-256
digest of the downloaded package before staging it. Updates can be checked on
demand from Settings > Release. When an update is installed, Nova keeps a
backup of the previous executable and rolls back if the new version fails its
startup health check.

Verification
------------
Release downloads include `SHA256SUMS.txt`. Verify a download in PowerShell:

    Get-FileHash .\Nova-1.0.0-x64-portable.zip -Algorithm SHA256

Compare the digest with the matching line in `SHA256SUMS.txt`.
