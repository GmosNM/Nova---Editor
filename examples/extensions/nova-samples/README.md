# Nova Samples

First-party example extension bundled with Nova.

It demonstrates:

- Sandboxed WAT guest module (`guest.wat`) with `nova_alloc`, `nova_run`, `nova_format`, and `nova_lint`.
- Commands, keybindings, menus, a status bar item, and configuration schema.
- A `sample` language contribution with extension formatter/linter hooks.
- A dark theme (`Nova Samples Dark`) and icon theme (`Nova Samples Icons`).
- A snippet and a workspace template.
- Only the `ui` capability, so it stays active even in untrusted workspaces.

## Try it

1. Open **Extensions** (Ctrl+Shift+X), select **Nova Samples**, then Review and Install. Enabling "Allow unsigned packages" is required because the bundled sample is not signed.
2. Run `Samples: Say Hello` from the command palette or press Ctrl+Alt+H.
3. Open a `.sample` file, or create a workspace from the **Sample Extension Project** template.
4. In **Settings > UI & icons**, select the sample theme or icon theme.
