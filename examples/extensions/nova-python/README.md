# Python Tools

First-party Python workflow extension for Nova, built on Nova's Node.js extension runtime and the `@nova/api` package.

## Features

- `Python: Show Actions` quick pick plus context-menu and command-palette actions.
- `Python: Run Python File` saves dirty files and runs the active Python file in a reusable `Python` integrated terminal with the workspace root as the working directory.
- `Python: Run Selection in Python` executes the current selection through the configured interpreter (base64 transport avoids shell quoting issues).
- `Python: Run Pytest`, `Create Virtual Environment`, `Install requirements.txt`, and `Open Python REPL` run common project workflows in the terminal.
- `Python: Format Python File` saves and formats with `ruff format` or `black` depending on `nova.python.formatter`.
- Hover documentation for Python builtins (`print`, `len`, `range`, `enumerate`, `zip`, `open`, `sorted`, `sum`, and more) and Python snippets for functions, classes, dataclasses, tests, and context managers.
- Settings: `nova.python.interpreterPath`, `nova.python.runArgs`, `nova.python.testArgs`, `nova.python.formatter`, and `nova.python.formatOnSave`.

## Requirements

- A Python interpreter on `PATH` or configured through `nova.python.interpreterPath`.
- Optional formatters installed in the active interpreter (`ruff` or `black`) and `pytest` for the test action.
- Node.js for the JavaScript extension host and a trusted workspace.
- This package also contributes the Python language profile, TextMate grammar, and LSP declarations (`pyright-langserver`, `basedpyright-langserver`, `pylsp`); disabling or uninstalling it removes Python language support from Nova.
