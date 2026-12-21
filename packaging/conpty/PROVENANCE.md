# Pinned ConPTY runtime

Nova embeds Microsoft's Windows Console ConPTY host runtime instead of calling
the inbox `CreatePseudoConsole` API. Windows 10 inbox ConPTY leaks one Event
handle per pseudo console in the host process; embedding the pinned runtime
keeps long-running terminal sessions at a flat handle count.

- NuGet package: `Microsoft.Windows.Console.ConPTY` `1.25.261218001`
- Package archive SHA-256:
  `86e2d70f26646b6d717471d31d3c66651de9c2d96fd3e893a798e1682c9054ed`
- `conpty.dll` (`runtimes/win-x64/native/conpty.dll`, 117,048 bytes) SHA-256:
  `0942fb3251d93a0da10fdb14a67addd841ed884fa2e3198edebcf11a226d6a12`
- `OpenConsole.exe` (`build/native/runtimes/x64/OpenConsole.exe`, 1,084,256
  bytes) SHA-256:
  `df8593637a0609b291633c5652bdf887b3d7375c2e68194f56a6593525744980`
- Source: <https://github.com/microsoft/terminal> (package version
  `1.25.261218001`, file version `1.25.2612.18001`)
- License: MIT, copy in `LICENSE.txt` (from
  `https://raw.githubusercontent.com/microsoft/terminal/v1.25.2733.0/LICENSE`)

At the first terminal spawn, Nova extracts both files into
`<data-directory>/runtime/conpty-1.25.261218001/`, verifies existing files
against the embedded bytes, atomically repairs mismatches, and loads
`conpty.dll` by absolute path with `LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR |
LOAD_LIBRARY_SEARCH_SYSTEM32`. Nova does not fall back to the inbox ConPTY
implementation.
