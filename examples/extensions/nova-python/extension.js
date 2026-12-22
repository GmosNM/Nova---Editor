const nova = require('@nova/api');

const BUILTIN_HELP = {
  print: '**`print(*objects, sep=\' \', end=\'\\n\')`** — Write objects as text to `sys.stdout`.',
  len: '**`len(object)`** — Return the number of items in a container.',
  range: '**`range(stop)` / `range(start, stop, step)`** — Return an immutable sequence of numbers.',
  enumerate: '**`enumerate(iterable, start=0)`** — Yield `(index, item)` pairs for an iterable.',
  zip: '**`zip(*iterables, strict=False)`** — Iterate over several iterables in parallel.',
  open: '**`open(file, mode=\'r\', encoding=None)`** — Open a file and return a file object. Prefer a `with` block.',
  sorted: '**`sorted(iterable, key=None, reverse=False)`** — Return a new sorted list from an iterable.',
  sum: '**`sum(iterable, start=0)`** — Sum the items of an iterable from left to right.',
  min: '**`min(iterable)`** — Return the smallest item in an iterable or the smallest of several arguments.',
  max: '**`max(iterable)`** — Return the largest item in an iterable or the largest of several arguments.',
  any: '**`any(iterable)`** — Return `True` if any element of the iterable is true.',
  all: '**`all(iterable)`** — Return `True` if all elements of the iterable are true.',
  map: '**`map(function, iterable, ...)`** — Apply a function to every item of an iterable.',
  filter: '**`filter(function, iterable)`** — Build an iterator from elements for which `function` returns true.',
  isinstance: '**`isinstance(object, classinfo)`** — Return `True` if `object` is an instance of `classinfo`.',
  super: '**`super([type[, object]])`** — Return a proxy object that delegates method calls to a parent or sibling class.',
  str: '**`str(object=\'\')`** — Return a string version of an object.',
  int: '**`int(x=0)`** — Return an integer object constructed from a number or string.',
  float: '**`float(x=0.0)`** — Return a floating point number constructed from a number or string.',
  bool: '**`bool(x=False)`** — Return a boolean value converted from `x` using the standard truth testing procedure.',
  list: '**`list(iterable=())`** — Return a new list initialized from an iterable.',
  dict: '**`dict(**kwargs)`** — Return a new dictionary initialized from keyword arguments or mapping pairs.',
  set: '**`set(iterable=())`** — Return a new set object.',
  tuple: '**`tuple(iterable=())`** — Return a new tuple initialized from an iterable.',
};

const ACTIONS = [
  {
    label: 'Run Python File',
    description: 'Save and run the active file in the Python terminal',
    command: 'nova.python.runFile',
  },
  {
    label: 'Run Selection in Python',
    description: 'Execute the current editor selection with the configured interpreter',
    command: 'nova.python.runSelection',
  },
  {
    label: 'Run Pytest',
    description: 'Run python -m pytest in the workspace root',
    command: 'nova.python.runTests',
  },
  {
    label: 'Create Virtual Environment',
    description: 'Create a .venv virtual environment in the workspace root',
    command: 'nova.python.createVenv',
  },
  {
    label: 'Install requirements.txt',
    description: 'Install dependencies with pip install -r requirements.txt',
    command: 'nova.python.installRequirements',
  },
  {
    label: 'Open Python REPL',
    description: 'Start an interactive interpreter in the Python terminal',
    command: 'nova.python.openRepl',
  },
  {
    label: 'Format Python File',
    description: 'Format the active file with Ruff or Black',
    command: 'nova.python.format',
  },
];

let output;
let terminal;
let terminalRoot;

function log(message) {
  if (!output) {
    output = nova.output.create('Python Tools');
  }
  output.appendLine(`[${new Date().toISOString()}] ${message}`);
}

function configuration() {
  return nova.workspace.getConfiguration('nova.python');
}

function workspaceFolder() {
  const folders = nova.workspace.folders || [];
  return folders.length > 0 ? folders[0] : undefined;
}

function quoteShell(value) {
  const text = String(value == null ? '' : value);
  if (/[\r\n\0]/.test(text)) {
    throw new Error('Python Tools: command arguments cannot contain newlines or NUL characters.');
  }
  if (!/\s/.test(text)) return text;
  return `"${text.replace(/"/g, '')}"`;
}

function extraArgs(key) {
  return String(configuration().get(key, '') || '').trim();
}

function interpreter() {
  const configured = String(
    configuration().get('interpreterPath', 'python') || 'python',
  ).trim();
  return configured || 'python';
}

function ensureTerminal(root) {
  if (terminal && terminalRoot !== root) {
    terminal.dispose();
    terminal = undefined;
  }
  if (!terminal) {
    terminalRoot = root;
    terminal = nova.terminals.create({ name: 'Python', cwd: root });
  }
  return terminal;
}

function runInTerminal(label, root, command) {
  const term = ensureTerminal(root);
  term.show();
  term.sendText(command);
  log(`[${label}] ${command} (cwd: ${root})`);
}

function isPythonDocument(document) {
  if (!document) return false;
  if (document.languageId === 'python') return true;
  const path = document.fileName || (document.uri && document.uri.fsPath) || '';
  return /\.pyw?$/i.test(path);
}

function activePythonDocument() {
  const editor = nova.window.activeEditor;
  if (editor && isPythonDocument(editor.document)) {
    return { editor, document: editor.document };
  }
  return undefined;
}

async function saveIfNeeded(document) {
  if (!document) return false;
  if (typeof document.isDirty === 'boolean' && document.isDirty) {
    const saved = await document.save();
    if (!saved) {
      void nova.window.warning(
        'Python Tools: the file could not be saved, so the command was cancelled.',
      );
      return false;
    }
  }
  return true;
}

async function runFile() {
  const root = workspaceFolder();
  if (!root) {
    void nova.window.warning(
      'Python Tools: open a workspace folder before running Python files.',
    );
    return;
  }
  const active = activePythonDocument();
  if (!active) {
    void nova.window.warning(
      'Python Tools: open a Python file in the editor first.',
    );
    return;
  }
  if (!(await saveIfNeeded(active.document))) return;
  const filePath = active.document.uri.fsPath || active.document.fileName;
  const args = extraArgs('runArgs');
  const command = `${quoteShell(interpreter())} ${quoteShell(filePath)}${args ? ` ${args}` : ''}`;
  runInTerminal('run file', root.uri.fsPath, command);
}

async function runSelection() {
  const root = workspaceFolder();
  if (!root) {
    void nova.window.warning(
      'Python Tools: open a workspace folder before running Python selections.',
    );
    return;
  }
  const editor = nova.window.activeEditor;
  if (!editor || !isPythonDocument(editor.document)) {
    void nova.window.warning(
      'Python Tools: open a Python file and select the code to run.',
    );
    return;
  }
  const selection = editor.selection || (editor.selections && editor.selections[0]);
  if (!selection) {
    void nova.window.warning('Python Tools: no selection is available.');
    return;
  }
  const text = editor.document.getText(selection);
  if (!text || !text.trim()) {
    void nova.window.warning(
      'Python Tools: select some Python code before running the selection.',
    );
    return;
  }
  if (text.length > 120000) {
    void nova.window.warning(
      'Python Tools: the selection is too large to run as a single command. Move it into a file instead.',
    );
    return;
  }
  const encoded = Buffer.from(text, 'utf8').toString('base64');
  const command = `${quoteShell(interpreter())} -c "import base64;exec(base64.b64decode('${encoded}'))"`;
  runInTerminal('run selection', root.uri.fsPath, command);
}

function runTests() {
  const root = workspaceFolder();
  if (!root) {
    void nova.window.warning(
      'Python Tools: open a workspace folder before running pytest.',
    );
    return;
  }
  const args = extraArgs('testArgs');
  const command = `${quoteShell(interpreter())} -m pytest${args ? ` ${args}` : ''}`;
  runInTerminal('pytest', root.uri.fsPath, command);
}

function createVenv() {
  const root = workspaceFolder();
  if (!root) {
    void nova.window.warning(
      'Python Tools: open a workspace folder before creating a virtual environment.',
    );
    return;
  }
  const command = `${quoteShell(interpreter())} -m venv .venv`;
  runInTerminal('create venv', root.uri.fsPath, command);
  log('After creation, set nova.python.interpreterPath to .venv/Scripts/python.exe on Windows or .venv/bin/python elsewhere.');
}

async function installRequirements() {
  const root = workspaceFolder();
  if (!root) {
    void nova.window.warning(
      'Python Tools: open a workspace folder before installing requirements.',
    );
    return;
  }
  const requirements = nova.Uri.joinPath(root.uri, 'requirements.txt');
  try {
    const stat = await nova.workspace.fs.stat(requirements);
    if (!stat || stat.type === nova.FileType.Directory) {
      throw new Error('not a file');
    }
  } catch (_) {
    void nova.window.warning(
      'Python Tools: requirements.txt was not found at the workspace root.',
    );
    return;
  }
  const command = `${quoteShell(interpreter())} -m pip install -r requirements.txt`;
  runInTerminal('install requirements', root.uri.fsPath, command);
}

function openRepl() {
  const root = workspaceFolder();
  if (!root) {
    void nova.window.warning(
      'Python Tools: open a workspace folder before starting a Python REPL.',
    );
    return;
  }
  runInTerminal('repl', root.uri.fsPath, quoteShell(interpreter()));
}

async function formatDocument(document) {
  const root = workspaceFolder();
  if (!root) {
    void nova.window.warning(
      'Python Tools: open a workspace folder before formatting Python files.',
    );
    return;
  }
  const active = document ? undefined : activePythonDocument();
  const target = document || (active && active.document);
  if (!isPythonDocument(target)) {
    void nova.window.warning(
      'Python Tools: open a Python file before formatting.',
    );
    return;
  }
  if (!(await saveIfNeeded(target))) return;
  const configured = String(configuration().get('formatter', 'ruff') || 'ruff')
    .trim()
    .toLowerCase();
  const formatter = configured === 'black' ? 'black' : 'ruff';
  const filePath = target.uri.fsPath || target.fileName;
  const moduleArgs = formatter === 'ruff' ? 'ruff format' : 'black';
  const command = `${quoteShell(interpreter())} -m ${moduleArgs} ${quoteShell(filePath)}`;
  runInTerminal(`format (${formatter})`, root.uri.fsPath, command);
}

async function showActions() {
  const picked = await nova.window.showQuickPick(
    ACTIONS.map((action) => ({ label: action.label, description: action.description })),
    { title: 'Python Tools', placeholder: 'Choose a Python action' },
  );
  if (!picked) return;
  const action = ACTIONS.find((item) => item.label === picked.label);
  if (action) await nova.commands.execute(action.command);
}

function registerHoverProvider(context) {
  context.subscriptions.push(
    nova.languages.registerHoverProvider(
      { language: 'python' },
      {
        hover(document, position) {
          const range = document.getWordRangeAtPosition(position, /[A-Za-z_][A-Za-z0-9_]*/);
          if (!range) return undefined;
          const word = document.getText(range).trim();
          const help = BUILTIN_HELP[word];
          if (!help) return undefined;
          return new nova.Hover(new nova.MarkdownString(help), range);
        },
      },
    ),
  );
}

function activate(context) {
  output = nova.output.create('Python Tools');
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
    id: 'nova-python.status',
    alignment: 'right',
    priority: 31,
    text: 'Python',
    tooltip: 'Python Tools: choose a Python action',
    command: 'nova.python.showActions',
  });
  context.subscriptions.push(status);

  context.subscriptions.push(
    nova.commands.register('nova.python.showActions', showActions),
    nova.commands.register('nova.python.runFile', runFile),
    nova.commands.register('nova.python.runSelection', runSelection),
    nova.commands.register('nova.python.runTests', runTests),
    nova.commands.register('nova.python.createVenv', createVenv),
    nova.commands.register('nova.python.installRequirements', installRequirements),
    nova.commands.register('nova.python.openRepl', openRepl),
    nova.commands.register('nova.python.format', () => formatDocument(undefined)),
    nova.workspace.onDidSaveDocument((document) => {
      if (
        document &&
        isPythonDocument(document) &&
        configuration().get('formatOnSave', false)
      ) {
        void formatDocument(document);
      }
    }),
  );

  registerHoverProvider(context);
  log('Python Tools activated');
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
