# Rust Tools

First-party Rust workflow extension for Nova, built on Nova's Node.js extension runtime and the `@nova/api` package.

## Features

- `Rust: Show Actions` quick pick plus context-menu and command-palette actions.
- `Rust: Cargo Check`, `Cargo Build`, `Cargo Run`, `Cargo Test`, `Cargo Clippy`, and `Cargo Format` execute in a reusable `Rust` integrated terminal at the workspace root.
- `Rust: Explain Compiler Error` opens the official Rust error-code documentation for codes such as `E0382`.
- Hover documentation for common Rust standard macros (`println!`, `format!`, `vec!`, `dbg!`, `todo!`, `matches!`, and more).
- Rust snippets for printing, tests, structs, enums, impl blocks, match expressions, and `Result` functions.
- Settings: `nova.rust.cargoPath`, `nova.rust.checkArgs`, `nova.rust.runArgs`, `nova.rust.testArgs`, `nova.rust.checkOnSave`, and `nova.rust.useClippy`.

## Requirements

- Rust toolchain (`cargo`) on `PATH` or configured through `nova.rust.cargoPath`.
- Node.js for the JavaScript extension host and a trusted workspace.
- This package also contributes the Rust language profile, TextMate grammar, and `rust-analyzer` LSP declaration; disabling or uninstalling it removes Rust language support from Nova.
