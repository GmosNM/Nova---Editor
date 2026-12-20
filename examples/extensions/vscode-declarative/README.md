# VS Code Declarative Demo

This is a VS Code-style `package.json` extension package. Nova imports its declarative contributions:

- Commands, keybindings, and menus
- Configuration schema
- Language configuration
- Snippets
- Theme (converted to a Nova theme contribution)
- File icon theme (converted to Nova icon badges)

The JavaScript `main` entry point (`./out/extension.js`) is **not executed** because Nova runs extension code only inside its sandboxed WebAssembly host. Install/review in the Extensions view shows this warning. To run code from a VS Code package in Nova, move the logic into a `.wat`/`.wasm` guest and point `"nova": { "main": "guest.wat" }` at it, or rebuild it as a Nova extension with `Nova extension scaffold`.
