'use strict';

const path = require('node:path');
const core = require('./runtime.js');

const VERSION = '2.0.0';

function toUri(value) {
  if (value instanceof core.Uri) return value;
  if (typeof value === 'string') {
    if (/^[A-Za-z][A-Za-z0-9+.-]*:\/\//.test(value)) return core.Uri.parse(value);
    return core.Uri.file(path.resolve(value));
  }
  if (value && typeof value === 'object' && typeof value.fsPath === 'string') {
    return core.Uri.file(value.fsPath);
  }
  return undefined;
}

function requireUri(value) {
  const uri = toUri(value);
  if (!uri) throw new TypeError('Expected a path or Uri');
  return uri;
}

function formatLogValue(value) {
  if (typeof value === 'string') return value;
  if (value instanceof Error) return value.stack || value.message;
  try {
    return JSON.stringify(value);
  } catch (_) {
    return String(value);
  }
}

function formatLog(message, args) {
  let text = typeof message === 'string' ? message : String(message == null ? '' : message);
  for (const arg of args) text += ` ${formatLogValue(arg)}`;
  return text;
}

function normalizePickOptions(options) {
  const opts = options && typeof options === 'object' ? options : {};
  const normalized = { ...opts };
  if (normalized.placeholder !== undefined && normalized.placeHolder === undefined) {
    normalized.placeHolder = normalized.placeholder;
  }
  return normalized;
}

function normalizeInputOptions(options) {
  const opts = options && typeof options === 'object' ? options : {};
  const normalized = { ...opts };
  if (normalized.placeholder !== undefined && normalized.placeHolder === undefined) {
    normalized.placeHolder = normalized.placeholder;
  }
  if (normalized.defaultValue !== undefined && normalized.value === undefined) {
    normalized.value = normalized.defaultValue;
  }
  return normalized;
}

function normalizeDialogOptions(options) {
  const opts = options && typeof options === 'object' ? options : {};
  const normalized = { ...opts };
  const defaultTarget = opts.defaultPath !== undefined ? opts.defaultPath : opts.defaultUri;
  if (defaultTarget !== undefined) {
    const uri = toUri(defaultTarget);
    if (uri) normalized.defaultUri = uri;
  }
  return normalized;
}

function showMessageWith(severity, message, options) {
  let detail = '';
  let modal = false;
  let actions = [];
  if (Array.isArray(options)) {
    actions = options;
  } else if (options && typeof options === 'object') {
    detail = options.detail === undefined ? '' : String(options.detail);
    modal = !!options.modal;
    actions = Array.isArray(options.actions) ? options.actions : Array.isArray(options.items) ? options.items : [];
  }
  const method =
    severity === 'error'
      ? 'showErrorMessage'
      : severity === 'warning'
        ? 'showWarningMessage'
        : 'showInformationMessage';
  return core.window[method](String(message == null ? '' : message), { modal, detail }, ...actions);
}

const commands = {
  register(id, callback, thisArg) {
    return core.commands.registerCommand(id, callback, thisArg);
  },
  registerEditorCommand(id, callback, thisArg) {
    return core.commands.registerTextEditorCommand(id, callback, thisArg);
  },
  execute(id, ...args) {
    return core.commands.executeCommand(id, ...args);
  },
  list() {
    return core.commands.getCommands();
  },
};

const window = {
  get activeEditor() {
    return core.window.activeTextEditor;
  },
  get activeTextEditor() {
    return core.window.activeTextEditor;
  },
  get visibleEditors() {
    return core.window.visibleTextEditors;
  },
  get visibleTextEditors() {
    return core.window.visibleTextEditors;
  },
  get activeTerminal() {
    return core.window.activeTerminal;
  },
  get terminals() {
    return core.window.terminals;
  },
  get state() {
    return core.window.state;
  },
  onDidChangeActiveEditor: core.window.onDidChangeActiveTextEditor,
  onDidChangeVisibleEditors: core.window.onDidChangeVisibleTextEditors,
  onDidChangeSelection: core.window.onDidChangeTextEditorSelection,
  onDidChangeVisibleRanges: core.window.onDidChangeTextEditorVisibleRanges,
  onDidChangeEditorOptions: core.window.onDidChangeTextEditorOptions,
  onDidChangeWindowState: core.window.onDidChangeWindowState,
  showMessage(options) {
    const opts = typeof options === 'string' ? { message: options } : options && typeof options === 'object' ? options : {};
    return showMessageWith(opts.severity || 'info', opts.message, opts.actions || opts.items || opts);
  },
  info(message, options) {
    return showMessageWith('info', message, options);
  },
  warning(message, options) {
    return showMessageWith('warning', message, options);
  },
  error(message, options) {
    return showMessageWith('error', message, options);
  },
  showQuickPick(items, options, token) {
    return core.window.showQuickPick(items, normalizePickOptions(options), token);
  },
  showInput(options, token) {
    return core.window.showInputBox(normalizeInputOptions(options), token);
  },
  showOpenDialog(options, token) {
    return core.window.showOpenDialog(normalizeDialogOptions(options), token);
  },
  showSaveDialog(options, token) {
    return core.window.showSaveDialog(normalizeDialogOptions(options), token);
  },
  showDocument(documentOrUri, options) {
    return core.window.showTextDocument(documentOrUri, options);
  },
  withProgress(options, task) {
    return core.window.withProgress(options, task);
  },
  setStatusMessage(text) {
    return core.window.showStatusBarMessage(text);
  },
  createDecorationType(options) {
    return core.window.createTextEditorDecorationType(options);
  },
  setDecorations(type, ranges) {
    return core.window.setDecorations(type, ranges);
  },
  createWebviewPanel(viewType, title, options) {
    const opts = options && typeof options === 'object' ? options : {};
    return core.window.createWebviewPanel(
      viewType,
      title,
      { viewColumn: typeof opts.viewColumn === 'number' ? opts.viewColumn : 1, preserveFocus: !!opts.preserveFocus },
      {
        enableScripts: !!opts.enableScripts,
        enableCommandUris: !!opts.enableCommandUris,
        enableForms: !!opts.enableForms,
        retainContextWhenHidden: !!opts.retainContextWhenHidden,
        localResourceRoots: Array.isArray(opts.localResourceRoots) ? opts.localResourceRoots : [],
      },
    );
  },
  registerWebviewViewProvider(viewId, provider, options) {
    if (!provider || typeof provider !== 'object') {
      throw new TypeError('Webview view provider must be an object');
    }
    const adapted =
      typeof provider.resolveWebviewView === 'function'
        ? provider
        : { resolveWebviewView: (view, context, token) => provider.resolve(view, context, token) };
    return core.window.registerWebviewViewProvider(viewId, adapted, options);
  },
  registerTreeProvider(viewId, provider, options) {
    if (!provider || typeof provider !== 'object') {
      throw new TypeError('Tree provider must be an object');
    }
    const children = typeof provider.children === 'function' ? provider.children.bind(provider) : provider.getChildren.bind(provider);
    const item =
      typeof provider.item === 'function'
        ? provider.item.bind(provider)
        : typeof provider.getTreeItem === 'function'
          ? provider.getTreeItem.bind(provider)
          : (element) => element;
    return core.window.registerTreeDataProvider(viewId, { getChildren: children, getTreeItem: item }, options);
  },
};

const workspace = {
  get folders() {
    return core.workspace.workspaceFolders || [];
  },
  get workspaceFolders() {
    return core.workspace.workspaceFolders;
  },
  get name() {
    return core.workspace.name;
  },
  get rootPath() {
    return core.workspace.rootPath;
  },
  get remoteAuthority() {
    return core.workspace.remoteAuthority;
  },
  encode(content) {
    return core.workspace.encode(content);
  },
  decode(content) {
    return core.workspace.decode(content);
  },
  get isTrusted() {
    return core.workspace.isTrusted;
  },
  get trusted() {
    return core.workspace.isTrusted;
  },
  get documents() {
    return core.workspace.textDocuments;
  },
  get textDocuments() {
    return core.workspace.textDocuments;
  },
  onDidOpenDocument: core.workspace.onDidOpenTextDocument,
  onDidChangeDocument: core.workspace.onDidChangeTextDocument,
  onDidSaveDocument: core.workspace.onDidSaveTextDocument,
  onDidCloseDocument: core.workspace.onDidCloseTextDocument,
  onWillSaveDocument: core.workspace.onWillSaveTextDocument,
  onDidChangeConfiguration: core.workspace.onDidChangeConfiguration,
  onDidChangeFolders: core.workspace.onDidChangeWorkspaceFolders,
  onDidGrantTrust: core.workspace.onDidGrantWorkspaceTrust,
  onDidCreateFiles: core.workspace.onDidCreateFiles,
  onDidDeleteFiles: core.workspace.onDidDeleteFiles,
  onDidRenameFiles: core.workspace.onDidRenameFiles,
  openDocument(input) {
    if (typeof input === 'string') return core.workspace.openTextDocument(input);
    if (input instanceof core.Uri) return core.workspace.openTextDocument(input);
    return core.workspace.openTextDocument(input);
  },
  saveAll() {
    return core.workspace.saveAll();
  },
  applyEdit(edit) {
    return core.workspace.applyEdit(edit);
  },
  getConfiguration(section, scope) {
    return core.workspace.getConfiguration(section, scope);
  },
  findFiles(include, exclude, maxResults, token) {
    return core.workspace.findFiles(include, exclude, maxResults, token);
  },
  asRelativePath(target, includeFolder) {
    return core.workspace.asRelativePath(target, includeFolder);
  },
  getFolder(target) {
    const uri = toUri(target);
    return uri ? core.workspace.getWorkspaceFolder(uri) : undefined;
  },
  watch(pattern, options) {
    const opts = options && typeof options === 'object' ? options : {};
    const watcher = core.workspace.createFileSystemWatcher(
      pattern,
      !!opts.ignoreCreate,
      !!opts.ignoreChange,
      !!opts.ignoreDelete,
    );
    return {
      onCreate: watcher.onDidCreate,
      onChange: watcher.onDidChange,
      onDelete: watcher.onDidDelete,
      dispose() {
        watcher.dispose();
      },
    };
  },
  fs: {
    async readFile(target) {
      return core.workspace.fs.readFile(requireUri(target));
    },
    async writeFile(target, content) {
      return core.workspace.fs.writeFile(requireUri(target), content);
    },
    async stat(target) {
      return core.workspace.fs.stat(requireUri(target));
    },
    async exists(target) {
      try {
        await core.workspace.fs.stat(requireUri(target));
        return true;
      } catch (_) {
        return false;
      }
    },
    async readDirectory(target) {
      const entries = await core.workspace.fs.readDirectory(requireUri(target));
      return entries.map((entry) => ({ name: String(entry[0]), type: entry[1] }));
    },
    async createDirectory(target) {
      return core.workspace.fs.createDirectory(requireUri(target));
    },
    async delete(target, options) {
      return core.workspace.fs.delete(requireUri(target), options);
    },
    async rename(source, target, options) {
      return core.workspace.fs.rename(requireUri(source), requireUri(target), options);
    },
    async copy(source, target, options) {
      return core.workspace.fs.copy(requireUri(source), requireUri(target), options);
    },
  },
};

function triggerList(value) {
  if (Array.isArray(value)) return value.map(String);
  if (typeof value === 'string') return [value];
  if (value && typeof value === 'object' && Array.isArray(value.triggerCharacters)) {
    return value.triggerCharacters.map(String);
  }
  return [];
}

const languages = {
  createDiagnosticCollection(name) {
    return core.languages.createDiagnosticCollection(name);
  },
  getDiagnostics(resource) {
    return core.languages.getDiagnostics(resource === undefined ? undefined : requireUri(resource));
  },
  onDidChangeDiagnostics: core.languages.onDidChangeDiagnostics,
  match(selector, document) {
    return core.languages.match(selector, document);
  },
  list() {
    return core.languages.getLanguages();
  },
  registerCompletionProvider(selector, provider, options) {
    return core.languages.registerCompletionItemProvider(selector, provider, ...triggerList(options));
  },
  registerHoverProvider(selector, provider) {
    return core.languages.registerHoverProvider(selector, provider);
  },
  registerSignatureHelpProvider(selector, provider, options) {
    return core.languages.registerSignatureHelpProvider(selector, provider, ...triggerList(options));
  },
  registerDefinitionProvider(selector, provider) {
    return core.languages.registerDefinitionProvider(selector, provider);
  },
  registerDeclarationProvider(selector, provider) {
    return core.languages.registerDeclarationProvider(selector, provider);
  },
  registerImplementationProvider(selector, provider) {
    return core.languages.registerImplementationProvider(selector, provider);
  },
  registerTypeDefinitionProvider(selector, provider) {
    return core.languages.registerTypeDefinitionProvider(selector, provider);
  },
  registerReferencesProvider(selector, provider) {
    return core.languages.registerReferencesProvider(selector, provider);
  },
  registerDocumentHighlightProvider(selector, provider) {
    return core.languages.registerDocumentHighlightProvider(selector, provider);
  },
  registerDocumentSymbolProvider(selector, provider) {
    return core.languages.registerDocumentSymbolProvider(selector, provider);
  },
  registerWorkspaceSymbolProvider(provider) {
    return core.languages.registerWorkspaceSymbolProvider(provider);
  },
  registerCodeActionsProvider(selector, provider, metadata) {
    return core.languages.registerCodeActionsProvider(selector, provider, metadata);
  },
  registerCodeLensProvider(selector, provider) {
    return core.languages.registerCodeLensProvider(selector, provider);
  },
  registerDocumentLinkProvider(selector, provider) {
    return core.languages.registerDocumentLinkProvider(selector, provider);
  },
  registerFormattingProvider(selector, provider) {
    return core.languages.registerDocumentFormattingEditProvider(selector, provider);
  },
  registerRangeFormattingProvider(selector, provider) {
    return core.languages.registerDocumentRangeFormattingEditProvider(selector, provider);
  },
  registerOnTypeFormattingProvider(selector, provider, options) {
    const triggers = triggerList(options);
    const first = triggers[0] || '';
    return core.languages.registerOnTypeFormattingEditProvider(selector, provider, first, ...triggers.slice(1));
  },
  registerRenameProvider(selector, provider) {
    return core.languages.registerRenameProvider(selector, provider);
  },
  registerFoldingRangeProvider(selector, provider) {
    return core.languages.registerFoldingRangeProvider(selector, provider);
  },
  registerSelectionRangeProvider(selector, provider) {
    return core.languages.registerSelectionRangeProvider(selector, provider);
  },
  registerInlayHintsProvider(selector, provider) {
    return core.languages.registerInlayHintsProvider(selector, provider);
  },
  registerSemanticTokensProvider(selector, provider, legend) {
    return core.languages.registerDocumentSemanticTokensProvider(selector, provider, legend);
  },
  registerSemanticTokensRangeProvider(selector, provider, legend) {
    return core.languages.registerDocumentRangeSemanticTokensProvider(selector, provider, legend);
  },
};

const terminals = {
  create(options) {
    const source = typeof options === 'string' ? { name: options } : options && typeof options === 'object' ? { ...options } : {};
    if (source.shell !== undefined && source.shellPath === undefined) {
      source.shellPath = typeof source.shell === 'string' ? source.shell : source.shell && source.shell.path ? source.shell.path : '';
    }
    if (source.shellArgs === undefined && source.args !== undefined) source.shellArgs = source.args;
    if (source.hidden !== undefined && source.hideFromUser === undefined) source.hideFromUser = !!source.hidden;
    if (source.cwd instanceof core.Uri) source.cwd = source.cwd.fsPath;
    else if (source.cwd !== undefined) source.cwd = String(source.cwd);
    return core.window.createTerminal(source);
  },
  get all() {
    return core.window.terminals;
  },
  get active() {
    return core.window.activeTerminal;
  },
  onDidOpen: core.window.onDidOpenTerminal,
  onDidClose: core.window.onDidCloseTerminal,
  onDidChangeActive: core.window.onDidChangeActiveTerminal,
  onDidChangeState: core.window.onDidChangeTerminalState,
  onDidStartShellExecution: core.window.onDidStartTerminalShellExecution,
  onDidEndShellExecution: core.window.onDidEndTerminalShellExecution,
  onDidWriteData: core.window.onDidWriteTerminalData,
};

const output = {
  create(name, options) {
    const raw = core.window.createOutputChannel(name, options);
    const channel = {
      name: raw.name,
      get logLevel() {
        return raw.logLevel;
      },
      set logLevel(value) {
        raw.logLevel = value;
      },
      get onDidChangeLogLevel() {
        return raw.onDidChangeLogLevel;
      },
      append(value) {
        raw.append(value);
      },
      appendLine(value) {
        raw.appendLine(value);
      },
      write(value) {
        raw.append(value);
      },
      line(value) {
        raw.appendLine(value);
      },
      replace(value) {
        raw.replace(value);
      },
      clear() {
        raw.clear();
      },
      show() {
        raw.show();
      },
      hide() {
        raw.hide();
      },
      info(message, ...args) {
        raw.appendLine(formatLog(message, args));
      },
      warn(message, ...args) {
        raw.appendLine(formatLog(message, args));
      },
      error(message, ...args) {
        const text = formatLog(message, args);
        raw.appendLine(text);
        if (hostTransport()) hostTransport().log('error', text);
      },
      debug(message, ...args) {
        raw.appendLine(formatLog(message, args));
      },
      trace(message, ...args) {
        raw.appendLine(formatLog(message, args));
      },
      dispose() {
        raw.dispose();
      },
    };
    return channel;
  },
};

function hostTransport() {
  try {
    return require('./host_context.js').transport;
  } catch (_) {
    return null;
  }
}

const statusBar = {
  create(options) {
    const opts = typeof options === 'string' ? { text: options } : options && typeof options === 'object' ? options : {};
    const alignment =
      opts.alignment === 'right' || opts.alignment === 2
        ? core.StatusBarAlignment.Right
        : opts.alignment === 'left' || opts.alignment === 1
          ? core.StatusBarAlignment.Left
          : core.StatusBarAlignment.Left;
    const priority = typeof opts.priority === 'number' ? opts.priority : undefined;
    const item =
      typeof opts.id === 'string' && opts.id
        ? core.window.createStatusBarItem(opts.id, alignment, priority)
        : core.window.createStatusBarItem(alignment, priority);
    if (opts.text !== undefined) item.text = String(opts.text);
    if (opts.tooltip !== undefined) item.tooltip = opts.tooltip;
    if (opts.command !== undefined) item.command = opts.command;
    if (opts.name !== undefined) item.name = opts.name;
    const rawShow = item.show.bind(item);
    const rawHide = item.hide.bind(item);
    let visible = false;
    const show = () => {
      visible = true;
      rawShow();
    };
    const hide = () => {
      visible = false;
      rawHide();
    };
    item.update = (patch) => {
      if (!patch || typeof patch !== 'object') return item;
      if (patch.text !== undefined) item.text = String(patch.text);
      if (patch.tooltip !== undefined) item.tooltip = patch.tooltip;
      if (patch.command !== undefined) item.command = patch.command;
      if (patch.visible === false) hide();
      else if (patch.visible === true || visible) show();
      return item;
    };
    item.show = show;
    item.hide = hide;
    if (opts.visible !== false) show();
    return item;
  },
};

const tasks = {
  get executions() {
    return core.tasks.taskExecutions;
  },
  registerProvider(id, provider) {
    if (!provider || typeof provider !== 'object') {
      throw new TypeError('Task provider must be an object');
    }
    const provide =
      typeof provider.provideTasks === 'function'
        ? provider.provideTasks.bind(provider)
        : typeof provider.tasks === 'function'
          ? provider.tasks.bind(provider)
          : null;
    if (!provide) throw new TypeError('Task provider must implement tasks()');
    return core.tasks.registerTaskProvider(String(id == null ? '' : id), {
      provideTasks(token) {
        return provide(token);
      },
    });
  },
  list(filter) {
    return core.tasks.fetchTasks(filter);
  },
  execute(task) {
    return core.tasks.executeTask(task);
  },
};

const debug = {
  get activeSession() {
    return core.debug.activeDebugSession;
  },
  onDidStartSession: core.debug.onDidStartDebugSession,
  onDidTerminateSession: core.debug.onDidTerminateDebugSession,
  onDidChangeActiveSession: core.debug.onDidChangeActiveDebugSession,
  onDidReceiveSessionEvent: core.debug.onDidReceiveDebugSessionCustomEvent,
  registerConfigurationProvider(id, provider) {
    if (!provider || typeof provider !== 'object') {
      throw new TypeError('Debug configuration provider must be an object');
    }
    const adapted = { ...provider };
    if (typeof provider.resolveDebugConfiguration !== 'function' && typeof provider.resolve === 'function') {
      adapted.resolveDebugConfiguration = (folder, config, token) => provider.resolve(folder, config, token);
    }
    if (typeof provider.resolveDebugConfigurationWithSubstitutedVariables !== 'function' && typeof provider.resolveWithVariables === 'function') {
      adapted.resolveDebugConfigurationWithSubstitutedVariables = (folder, config, token) =>
        provider.resolveWithVariables(folder, config, token);
    }
    return core.debug.registerDebugConfigurationProvider(String(id == null ? '' : id), adapted);
  },
};

const env = {
  appName: core.env.appName,
  appRoot: core.env.appRoot,
  language: core.env.language,
  uriScheme: core.env.uriScheme,
  get version() {
    return VERSION;
  },
  get remoteName() {
    return core.env.remoteName;
  },
  get shell() {
    return core.env.shell;
  },
  get isPortable() {
    return core.env.isAppPortable;
  },
  get clipboard() {
    return core.env.clipboard;
  },
  openExternal(target) {
    return core.env.openExternal(target);
  },
};

const api = {
  version: VERSION,
  Disposable: core.Disposable,
  EventEmitter: core.EventEmitter,
  CancellationTokenSource: core.CancellationTokenSource,
  CancellationError: core.CancellationError,
  Uri: core.Uri,
  RelativePattern: core.RelativePattern,
  Position: core.Position,
  Range: core.Range,
  Selection: core.Selection,
  Location: core.Location,
  LocationLink: core.LocationLink,
  DocumentHighlight: core.DocumentHighlight,
  DocumentHighlightKind: core.DocumentHighlightKind,
  Diagnostic: core.Diagnostic,
  DiagnosticRelatedInformation: core.DiagnosticRelatedInformation,
  DiagnosticSeverity: core.DiagnosticSeverity,
  DiagnosticTag: core.DiagnosticTag,
  MarkdownString: core.MarkdownString,
  SnippetString: core.SnippetString,
  ThemeColor: core.ThemeColor,
  ThemeIcon: core.ThemeIcon,
  CompletionItem: core.CompletionItem,
  CompletionItemKind: core.CompletionItemKind,
  CompletionList: core.CompletionList,
  CompletionTriggerKind: core.CompletionTriggerKind,
  Hover: core.Hover,
  SignatureHelp: core.SignatureHelp,
  SignatureInformation: core.SignatureInformation,
  ParameterInformation: core.ParameterInformation,
  DocumentSymbol: core.DocumentSymbol,
  SymbolInformation: core.SymbolInformation,
  SymbolKind: core.SymbolKind,
  CodeAction: core.CodeAction,
  CodeActionKind: core.CodeActionKind,
  CodeLens: core.CodeLens,
  TextEdit: core.TextEdit,
  WorkspaceEdit: core.WorkspaceEdit,
  DocumentLink: core.DocumentLink,
  TreeItem: core.TreeItem,
  TreeItemCollapsibleState: core.TreeItemCollapsibleState,
  FileType: core.FileType,
  FileChangeType: core.FileChangeType,
  FileSystemError: core.FileSystemError,
  FoldingRange: core.FoldingRange,
  SelectionRange: core.SelectionRange,
  InlayHint: core.InlayHint,
  InlayHintKind: core.InlayHintKind,
  SemanticTokens: core.SemanticTokens,
  SemanticTokensBuilder: core.SemanticTokensBuilder,
  SemanticTokensLegend: core.SemanticTokensLegend,
  Color: core.Color,
  ColorInformation: core.ColorInformation,
  ColorPresentation: core.ColorPresentation,
  Task: core.Task,
  TaskDefinition: core.TaskDefinition,
  TaskScope: core.TaskScope,
  TerminalExitReason: core.TerminalExitReason,
  ConfigurationTarget: core.ConfigurationTarget,
  StatusBarAlignment: core.StatusBarAlignment,
  ViewColumn: core.ViewColumn,
  ProgressLocation: core.ProgressLocation,
  LogLevel: core.LogLevel,
  EndOfLine: core.EndOfLine,
  ExtensionMode: core.ExtensionMode,
  QuickPickItemKind: core.QuickPickItemKind,
  TextDocumentSaveReason: core.TextDocumentSaveReason,
  TextEditorRevealType: core.TextEditorRevealType,
  commands,
  window,
  workspace,
  languages,
  terminals,
  output,
  statusBar,
  tasks,
  debug,
  env,
};

module.exports = api;
