const nova = require('@nova/api');

const MACRO_HELP = {
  'println!': '**`println!`** — Print formatted text to standard output followed by a newline. Supports positional and named format arguments.',
  'eprintln!': '**`eprintln!`** — Print formatted text to standard error followed by a newline.',
  'print!': '**`print!`** — Print formatted text to standard output without a trailing newline.',
  'format!': '**`format!`** — Build a formatted `String` using Rust format placeholders.',
  'write!': '**`write!`** — Write formatted text into a `Write`/`fmt::Write` sink without allocating a new string.',
  'writeln!': '**`writeln!`** — Write formatted text and a newline into a `Write` sink.',
  'vec!': '**`vec!`** — Create a `Vec` from a list of elements or a length and value pair.',
  'dbg!': '**`dbg!`** — Print a value with its source file and line to stderr and return it.',
  'todo!': '**`todo!`** — Panic with a "not yet implemented" message when the code path is reached.',
  'unimplemented!': '**`unimplemented!`** — Panic indicating the operation is not implemented.',
  'unreachable!': '**`unreachable!`** — Panic indicating that a code path must never be reached.',
  'panic!': '**`panic!`** — Unwind the current thread with a panic message. Prefer returning `Result` for recoverable errors.',
  'assert!': '**`assert!`** — Panic when a boolean condition is false.',
  'assert_eq!': '**`assert_eq!`** — Panic when two values are not equal.',
  'assert_ne!': '**`assert_ne!`** — Panic when two values are equal.',
  'matches!': '**`matches!`** — Test a value against a pattern and return a boolean.',
  'include_str!': '**`include_str!`** — Include a UTF-8 file as a `&\'static str` at compile time.',
  'env!': '**`env!`** — Read an environment variable at compile time and return it as a `&\'static str`.',
  'cfg!': '**`cfg!`** — Evaluate a compile-time configuration predicate to a boolean.',
};

const ACTIONS = [
  {
    label: 'Cargo Check',
    description: 'Type-check the workspace without producing binaries',
    command: 'nova.rust.check',
  },
  {
    label: 'Cargo Build',
    description: 'Compile the workspace',
    command: 'nova.rust.build',
  },
  {
    label: 'Cargo Run',
    description: 'Run the active binary with configured arguments',
    command: 'nova.rust.run',
  },
  {
    label: 'Cargo Test',
    description: 'Run the workspace test suite',
    command: 'nova.rust.test',
  },
  {
    label: 'Cargo Clippy',
    description: 'Run Clippy lints across all targets',
    command: 'nova.rust.clippy',
  },
  {
    label: 'Cargo Format',
    description: 'Format the workspace with cargo fmt',
    command: 'nova.rust.fmt',
  },
  {
    label: 'Explain Compiler Error',
    description: 'Open Rust documentation for an error code such as E0382',
    command: 'nova.rust.explainError',
  },
];

let output;
let terminal;
let terminalRoot;

function log(message) {
  if (!output) {
    output = nova.output.create('Rust Tools');
  }
  output.appendLine(`[${new Date().toISOString()}] ${message}`);
}

function configuration() {
  return nova.workspace.getConfiguration('nova.rust');
}

function workspaceRoot() {
  const folders = nova.workspace.folders || [];
  return folders.length > 0 ? folders[0].uri.fsPath : undefined;
}

function quoteShell(value) {
  const text = String(value == null ? '' : value);
  if (/[\r\n\0]/.test(text)) {
    throw new Error('Rust Tools: command arguments cannot contain newlines or NUL characters.');
  }
  if (!/\s/.test(text)) return text;
  return `"${text.replace(/"/g, '')}"`;
}

function extraArgs(key) {
  return String(configuration().get(key, '') || '').trim();
}

function ensureTerminal(root) {
  if (terminal && terminalRoot !== root) {
    terminal.dispose();
    terminal = undefined;
  }
  if (!terminal) {
    terminalRoot = root;
    terminal = nova.terminals.create({ name: 'Rust', cwd: root });
  }
  return terminal;
}

function runCargo(label, args) {
  const root = workspaceRoot();
  if (!root) {
    void nova.window.warning(
      'Rust Tools: open a workspace folder before running cargo commands.',
    );
    return;
  }
  const configured = String(configuration().get('cargoPath', 'cargo') || 'cargo').trim();
  const executable = configured || 'cargo';
  const command = `${quoteShell(executable)} ${String(args || '').trim()}`.trim();
  const term = ensureTerminal(root);
  term.show();
  term.sendText(command);
  log(`[${label}] ${command} (cwd: ${root})`);
}

function runCheck() {
  const base = configuration().get('useClippy', false) ? 'clippy --all-targets' : 'check';
  const extra = extraArgs('checkArgs');
  runCargo(configuration().get('useClippy', false) ? 'cargo clippy' : 'cargo check', extra ? `${base} ${extra}` : base);
}

function runBuild() {
  runCargo('cargo build', 'build');
}

function runProject() {
  const args = extraArgs('runArgs');
  runCargo('cargo run', args ? `run -- ${args}` : 'run');
}

function runTests() {
  const args = extraArgs('testArgs');
  runCargo('cargo test', args ? `test ${args}` : 'test');
}

function runClippy() {
  const extra = extraArgs('checkArgs');
  runCargo('cargo clippy', extra ? `clippy --all-targets ${extra}` : 'clippy --all-targets');
}

function formatProject() {
  runCargo('cargo fmt', 'fmt --all');
}

async function explainError() {
  const input = await nova.window.showInput({
    prompt: 'Rust compiler error code (for example E0382)',
    placeholder: 'E0382',
    value: 'E0382',
  });
  if (input === undefined) return;
  const code = String(input).trim().toUpperCase();
  if (!/^E\d{4}$/.test(code)) {
    void nova.window.warning(
      'Rust Tools: enter a compiler error code such as E0382.',
    );
    return;
  }
  const url = `https://doc.rust-lang.org/error_codes/${code}.html`;
  log(`[explain error] ${url}`);
  await nova.env.openExternal(nova.Uri.parse(url));
}

async function showActions() {
  const picked = await nova.window.showQuickPick(
    ACTIONS.map((action) => ({ label: action.label, description: action.description })),
    { title: 'Rust Tools', placeholder: 'Choose a Rust action' },
  );
  if (!picked) return;
  const action = ACTIONS.find((item) => item.label === picked.label);
  if (action) await nova.commands.execute(action.command);
}

function registerHoverProvider(context) {
  context.subscriptions.push(
    nova.languages.registerHoverProvider(
      { language: 'rust' },
      {
        hover(document, position) {
          const range = document.getWordRangeAtPosition(position, /[A-Za-z_][A-Za-z0-9_]*!?/);
          if (!range) return undefined;
          const word = document.getText(range).trim();
          const help = MACRO_HELP[word];
          if (!help) return undefined;
          return new nova.Hover(new nova.MarkdownString(help), range);
        },
      },
    ),
  );
}

function activate(context) {
  output = nova.output.create('Rust Tools');
  context.subscriptions.push(output);
  context.subscriptions.push(
    nova.terminals.onDidClose((closed) => {
      if (closed === terminal) {
        terminal = undefined;
        terminalRoot = undefined;
      }
    }),
  );

  const status = nova.statusBar.create({
    id: 'nova-rust.status',
    alignment: 'right',
    priority: 30,
    text: 'Rust',
    tooltip: 'Rust Tools: choose a cargo action',
    command: 'nova.rust.showActions',
  });
  context.subscriptions.push(status);

  context.subscriptions.push(
    nova.commands.register('nova.rust.showActions', showActions),
    nova.commands.register('nova.rust.check', runCheck),
    nova.commands.register('nova.rust.build', runBuild),
    nova.commands.register('nova.rust.run', runProject),
    nova.commands.register('nova.rust.test', runTests),
    nova.commands.register('nova.rust.clippy', runClippy),
    nova.commands.register('nova.rust.fmt', formatProject),
    nova.commands.register('nova.rust.explainError', explainError),
    nova.workspace.onDidSaveDocument((document) => {
      if (document && document.languageId === 'rust' && configuration().get('checkOnSave', false)) {
        runCheck();
      }
    }),
  );

  registerHoverProvider(context);
  log('Rust Tools activated');
}

function deactivate() {
  if (terminal) {
    terminal.dispose();
    terminal = undefined;
    terminalRoot = undefined;
  }
  if (output) {
    output.dispose();
    output = undefined;
  }
}

module.exports = { activate, deactivate };
