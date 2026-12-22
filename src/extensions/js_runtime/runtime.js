'use strict';

const path = require('node:path');
const { fileURLToPath } = require('node:url');
const host = require('./host_context.js');
const { createEditorHost } = require('./language_host.js');

function getTransport() {
  return host.transport;
}

function warnOnce(key, message) {
  if (host.warned.has(key)) return;
  host.warned.add(key);
  if (host.transport) host.transport.log('warn', message);
}

let nextOutputChannel = 1;
let nextWebviewPanel = 1;
let nextTreeProvider = 1;
let nextTreeElement = 1;
const webviewPanels = new Map();
const treeProviders = new Map();
const treeElements = new Map();

function formatLog(message, args) {
  let text = typeof message === 'string' ? message : String(message);
  for (const arg of args) {
    if (arg instanceof Error) {
      text += ` ${arg.stack || arg.message}`;
    } else if (typeof arg === 'string') {
      text += ` ${arg}`;
    } else {
      try {
        text += ` ${JSON.stringify(arg)}`;
      } catch (_) {
        text += ` ${String(arg)}`;
      }
    }
  }
  return text;
}

class Disposable {
  constructor(callOnDispose) {
    this._callOnDispose = typeof callOnDispose === 'function' ? callOnDispose : () => {};
    this._disposed = false;
  }

  dispose() {
    if (this._disposed) return;
    this._disposed = true;
    try {
      this._callOnDispose();
    } catch (error) {
      process.stderr.write(`[nova-js-host] disposable failed: ${error && error.stack ? error.stack : error}\n`);
    }
  }

  static from(...disposables) {
    return new Disposable(() => {
      for (const disposable of disposables) {
        if (disposable && typeof disposable.dispose === 'function') disposable.dispose();
      }
    });
  }
}

function noopDisposable() {
  return new Disposable(() => {});
}

class EventEmitter {
  constructor() {
    this._listeners = new Set();
    this.event = (listener, thisArgs, disposables) => {
      const entry = { listener, thisArgs };
      this._listeners.add(entry);
      const disposable = new Disposable(() => this._listeners.delete(entry));
      if (Array.isArray(disposables)) disposables.push(disposable);
      return disposable;
    };
  }

  fire(data) {
    for (const entry of [...this._listeners]) {
      try {
        entry.listener.call(entry.thisArgs, data);
      } catch (error) {
        process.stderr.write(`[nova-js-host] event listener failed: ${error && error.stack ? error.stack : error}\n`);
      }
    }
  }

  dispose() {
    this._listeners.clear();
  }
}

class CancellationError extends Error {
  constructor(message) {
    super(message || 'Canceled');
    this.name = 'CancellationError';
  }
}

class CancellationTokenSource {
  constructor() {
    const emitter = new EventEmitter();
    const self = this;
    this._emitter = emitter;
    this._cancelled = false;
    this.token = {
      get isCancellationRequested() {
        return self._cancelled;
      },
      onCancellationRequested: (listener, thisArgs, disposables) => emitter.event(listener, thisArgs, disposables),
    };
  }

  cancel() {
    if (this._cancelled) return;
    this._cancelled = true;
    this._emitter.fire();
  }

  dispose() {
    this._emitter.dispose();
  }
}

function encodeUriPath(value) {
  return encodeURI(value).replace(/#/g, '%23').replace(/\?/g, '%3F');
}

function configuredRemoteMappings() {
  return Array.isArray(host.state.remoteMappings)
    ? host.state.remoteMappings.filter(
        (entry) =>
          entry &&
          typeof entry === 'object' &&
          typeof entry.authority === 'string' &&
          typeof entry.remoteRoot === 'string' &&
          typeof entry.localRoot === 'string',
      )
    : [];
}

function stripWindowsExtendedPath(value) {
  const text = String(value == null ? '' : value);
  if (process.platform !== 'win32') return text;
  if (text.startsWith('\\\\?\\UNC\\')) return `\\\\${text.slice(8)}`;
  if (text.startsWith('\\\\?\\')) return text.slice(4);
  return text;
}

function comparableLocalPath(value) {
  let resolved = path.resolve(stripWindowsExtendedPath(value));
  resolved = resolved.replace(/[\\/]+$/, '');
  return process.platform === 'win32' ? resolved.toLowerCase() : resolved;
}

function remotePathWithSuffix(root, suffix) {
  const base = String(root || '/').replace(/\/+$/, '') || '';
  if (!suffix) return base || '/';
  return base ? `${base}/${suffix}` : `/${suffix}`;
}

function remoteUriForLocal(fsPath) {
  const mappings = configuredRemoteMappings();
  if (mappings.length === 0) return null;
  const local = comparableLocalPath(fsPath);
  let best = null;
  let bestLength = -1;
  for (const mapping of mappings) {
    const root = comparableLocalPath(mapping.localRoot);
    const matches = local === root || local.startsWith(`${root}${path.sep}`);
    if (matches && root.length > bestLength) {
      best = { mapping, root };
      bestLength = root.length;
    }
  }
  if (!best) return null;
  const resolvedLocal = path.resolve(stripWindowsExtendedPath(fsPath));
  const resolvedRoot = path.resolve(stripWindowsExtendedPath(best.mapping.localRoot || ''));
  const relative = path.relative(resolvedRoot, resolvedLocal);
  const suffix = relative
    .split(path.sep)
    .filter((part) => part && part !== '.')
    .join('/');
  return new Uri(
    'nova-remote',
    best.mapping.authority,
    remotePathWithSuffix(best.mapping.remoteRoot, suffix),
    '',
    '',
  );
}

function localPathForRemote(authority, remotePath) {
  const mappings = configuredRemoteMappings().filter((entry) => entry.authority === authority);
  if (mappings.length === 0) return null;
  const normalized = '/' + String(remotePath || '').replace(/^\/+/, '');
  let best = null;
  let bestLength = -1;
  for (const mapping of mappings) {
    const root = '/' + String(mapping.remoteRoot || '').replace(/^\/+/, '').replace(/\/+$/, '');
    if (normalized === root || normalized.startsWith(`${root}/`)) {
      if (root.length > bestLength) {
        best = { mapping, root };
        bestLength = root.length;
      }
    }
  }
  if (!best) return null;
  const tail = normalized.slice(best.root.length).replace(/^\/+/, '');
  const localRoot = path.resolve(stripWindowsExtendedPath(best.mapping.localRoot || ''));
  if (!tail) return localRoot;
  return path.join(localRoot, ...tail.split('/'));
}

class Uri {
  constructor(scheme, authority, pathValue, query, fragment) {
    this.scheme = String(scheme || '');
    this.authority = String(authority || '');
    this.path = String(pathValue || '');
    this.query = String(query || '');
    this.fragment = String(fragment || '');
  }

  get fsPath() {
    if (this.scheme === 'nova-remote') {
      const mapped = localPathForRemote(this.authority, this.path);
      return mapped !== null ? mapped : this.path;
    }
    if (this.scheme !== 'file') return this.path;
    let value = this.path;
    if (process.platform === 'win32') {
      if (value.startsWith('//')) {
        value = value.replace(/\//g, '\\');
      } else if (/^\/[A-Za-z]:/.test(value)) {
        value = value.slice(1).replace(/\//g, '\\');
      } else if (value.startsWith('/')) {
        value = value.slice(1).replace(/\//g, '\\');
      } else {
        value = value.replace(/\//g, '\\');
      }
      value = stripWindowsExtendedPath(value);
    }
    return value;
  }

  with(change) {
    const next = change || {};
    return new Uri(
      next.scheme !== undefined ? next.scheme : this.scheme,
      next.authority !== undefined ? next.authority : this.authority,
      next.path !== undefined ? next.path : this.path,
      next.query !== undefined ? next.query : this.query,
      next.fragment !== undefined ? next.fragment : this.fragment,
    );
  }

  toString(skipEncoding) {
    const pathPart = skipEncoding ? this.path : encodeUriPath(this.path);
    let result = `${this.scheme}:`;
    if (this.authority || this.scheme === 'file') result += `//${this.authority}`;
    result += pathPart;
    if (this.query) result += `?${this.query}`;
    if (this.fragment) result += `#${this.fragment}`;
    return result;
  }

  toJSON() {
    return {
      scheme: this.scheme,
      authority: this.authority,
      path: this.path,
      query: this.query,
      fragment: this.fragment,
    };
  }

  static file(fsPath) {
    const normalizedPath = stripWindowsExtendedPath(fsPath);
    const remote = remoteUriForLocal(normalizedPath);
    if (remote) return remote;
    let value = normalizedPath.replace(/\\/g, '/');
    if (process.platform === 'win32') {
      if (/^[A-Za-z]:/.test(value)) value = `/${value}`;
      else if (value.startsWith('//')) {
        // UNC path: keep //server/share as the URI path prefix.
      } else if (!value.startsWith('/')) value = `/${value}`;
    } else if (!value.startsWith('/')) {
      value = `/${value}`;
    }
    return new Uri('file', '', value, '', '');
  }

  static parse(value) {
    const text = String(value == null ? '' : value);
    if (text.startsWith('file:')) {
      try {
        return Uri.file(fileURLToPath(new URL(text)));
      } catch (_) {
        // fall through to generic parsing
      }
    }
    const match = /^([A-Za-z][A-Za-z0-9+.-]*):(?:\/\/([^/?#]*))?([^?#]*)(?:\?([^#]*))?(?:#(.*))?$/.exec(text);
    if (!match) return new Uri('file', '', text.replace(/\\/g, '/'), '', '');
    let decoded = match[3] || '';
    try {
      decoded = decodeURIComponent(decoded);
    } catch (_) {
      // keep raw path on malformed escapes
    }
    return new Uri(match[1], match[2] || '', decoded, match[4] || '', match[5] || '');
  }

  static from(components) {
    const value = components || {};
    return new Uri(value.scheme, value.authority, value.path, value.query, value.fragment);
  }

  static joinPath(base, ...pathSegments) {
    if (!(base instanceof Uri)) throw new TypeError('Uri.joinPath expects a Uri');
    let joined = base.path;
    for (const segment of pathSegments) {
      const clean = String(segment).replace(/\\/g, '/').replace(/^\/+/, '');
      joined = joined.endsWith('/') ? `${joined}${clean}` : `${joined}/${clean}`;
    }
    joined = path.posix.normalize(joined);
    if (!joined.startsWith('/')) joined = `/${joined}`;
    return base.with({ path: joined });
  }
}

class RelativePattern {
  constructor(base, pattern) {
    this.base = base;
    this.pattern = String(pattern == null ? '' : pattern);
  }
}

class Position {
  constructor(line, character) {
    this.line = Math.max(0, Number(line) || 0);
    this.character = Math.max(0, Number(character) || 0);
  }

  compareTo(other) {
    if (this.line !== other.line) return this.line < other.line ? -1 : 1;
    if (this.character === other.character) return 0;
    return this.character < other.character ? -1 : 1;
  }

  isBefore(other) {
    return this.compareTo(other) < 0;
  }

  isBeforeOrEqual(other) {
    return this.compareTo(other) <= 0;
  }

  isAfter(other) {
    return this.compareTo(other) > 0;
  }

  isAfterOrEqual(other) {
    return this.compareTo(other) >= 0;
  }

  isEqual(other) {
    return this.line === other.line && this.character === other.character;
  }

  translate(lineDelta, characterDelta) {
    if (lineDelta && typeof lineDelta === 'object') {
      return new Position(this.line + (lineDelta.lineDelta || 0), this.character + (lineDelta.characterDelta || 0));
    }
    return new Position(this.line + (lineDelta || 0), this.character + (characterDelta || 0));
  }

  with(line, character) {
    if (line && typeof line === 'object') {
      return new Position(line.line !== undefined ? line.line : this.line, line.character !== undefined ? line.character : this.character);
    }
    return new Position(line !== undefined ? line : this.line, character !== undefined ? character : this.character);
  }
}

class Range {
  constructor(start, end, endLine, endCharacter) {
    if (typeof start === 'number') {
      this.start = new Position(start, end);
      this.end = new Position(endLine, endCharacter);
    } else {
      this.start = start;
      this.end = end;
    }
  }

  get isEmpty() {
    return this.start.isEqual(this.end);
  }

  get isSingleLine() {
    return this.start.line === this.end.line;
  }

  contains(positionOrRange) {
    if (positionOrRange instanceof Range) {
      return this.contains(positionOrRange.start) && this.contains(positionOrRange.end);
    }
    return positionOrRange.isAfterOrEqual(this.start) && positionOrRange.isBeforeOrEqual(this.end);
  }

  isEqual(other) {
    return this.start.isEqual(other.start) && this.end.isEqual(other.end);
  }

  intersection(other) {
    const start = this.start.isAfter(other.start) ? this.start : other.start;
    const end = this.end.isBefore(other.end) ? this.end : other.end;
    if (start.isAfter(end)) return undefined;
    return new Range(start, end);
  }

  union(other) {
    const start = this.start.isBefore(other.start) ? this.start : other.start;
    const end = this.end.isAfter(other.end) ? this.end : other.end;
    return new Range(start, end);
  }

  with(start, end) {
    if (start && !(start instanceof Position)) {
      return new Range(
        start.start !== undefined ? start.start : this.start,
        start.end !== undefined ? start.end : this.end,
      );
    }
    return new Range(start || this.start, end || this.end);
  }
}

class Selection extends Range {
  constructor(anchor, active, activeLine, activeCharacter) {
    if (typeof anchor === 'number') {
      const start = new Position(anchor, active);
      const end = new Position(activeLine, activeCharacter);
      super(start, end);
      this.anchor = start;
      this.active = end;
    } else {
      super(anchor, active);
      this.anchor = anchor;
      this.active = active;
    }
  }

  get isReversed() {
    return this.active.isBefore(this.anchor);
  }
}

class Location {
  constructor(uri, rangeOrPosition) {
    this.uri = uri;
    this.range = rangeOrPosition instanceof Position ? new Range(rangeOrPosition, rangeOrPosition) : rangeOrPosition;
  }
}

class DocumentHighlight {
  constructor(range, kind = DocumentHighlightKind.Text) {
    this.range = range;
    this.kind = kind;
  }
}

const DocumentHighlightKind = {
  Text: 0,
  Read: 1,
  Write: 2,
};

class Diagnostic {
  constructor(range, message, severity = 0) {
    this.range = range;
    this.message = message;
    this.severity = severity;
    this.source = undefined;
    this.code = undefined;
    this.relatedInformation = undefined;
    this.tags = undefined;
  }
}

class DiagnosticRelatedInformation {
  constructor(location, message) {
    this.location = location;
    this.message = message;
  }
}

class MarkdownString {
  constructor(value = '', supportThemeIcons = false) {
    this.value = String(value);
    this.isTrusted = undefined;
    this.supportThemeIcons = !!supportThemeIcons;
    this.supportHtml = false;
  }

  appendText(value) {
    this.value += String(value).replace(/[\\`*_{}[\]()#+\-.!]/g, '\\$&');
    return this;
  }

  appendMarkdown(value) {
    this.value += String(value);
    return this;
  }

  appendCodeblock(value, language = '') {
    this.value += `\n\`\`\`${language}\n${String(value)}\n\`\`\`\n`;
    return this;
  }
}

class SnippetString {
  constructor(value = '') {
    this.value = String(value);
  }

  append(value) {
    this.value += String(value);
    return this;
  }

  appendText(value) {
    this.value += String(value).replace(/[$}\\]/g, '\\$&');
    return this;
  }

  appendTabstop(number = 0) {
    this.value += `$${number}`;
    return this;
  }

  appendPlaceholder(value, number) {
    this.value += `\${${number}:${String(value)}}`;
    return this;
  }

  appendChoice(values, number) {
    this.value += `\${${number}|${(values || []).join(',')}|}`;
    return this;
  }

  appendVariable(name, defaultValue) {
    this.value += `\${${name}:${defaultValue === undefined ? '' : String(defaultValue)}}`;
    return this;
  }
}

class ThemeColor {
  constructor(id) {
    this.id = String(id);
  }
}

class ThemeIcon {
  constructor(id, color) {
    this.id = String(id);
    this.color = color;
  }
}
ThemeIcon.File = new ThemeIcon('file');
ThemeIcon.Folder = new ThemeIcon('folder');

class CompletionItem {
  constructor(label, kind) {
    this.label = label;
    this.kind = kind;
  }
}

class CompletionList {
  constructor(items = [], isIncomplete = false) {
    this.items = items;
    this.isIncomplete = isIncomplete;
  }
}

class Hover {
  constructor(contents, range) {
    this.contents = Array.isArray(contents) ? contents : [contents];
    this.range = range;
  }
}

class ParameterInformation {
  constructor(label, documentation) {
    this.label = label;
    this.documentation = documentation;
  }
}

class SignatureInformation {
  constructor(label, documentation) {
    this.label = label;
    this.documentation = documentation;
    this.parameters = [];
  }
}

class SignatureHelp {
  constructor() {
    this.signatures = [];
    this.activeSignature = 0;
    this.activeParameter = 0;
  }
}

class DocumentSymbol {
  constructor(name, detail, kind, range, selectionRange) {
    this.name = name;
    this.detail = detail;
    this.kind = kind;
    this.range = range;
    this.selectionRange = selectionRange;
    this.children = [];
    this.tags = undefined;
  }
}

class SymbolInformation {
  constructor(name, kind, rangeOrContainerName, uri, containerName) {
    this.name = name;
    this.kind = kind;
    if (typeof rangeOrContainerName === 'string') {
      this.containerName = rangeOrContainerName;
      this.location = uri;
    } else {
      this.location = new Location(uri, rangeOrContainerName);
      this.containerName = containerName;
    }
    this.tags = undefined;
  }
}

class CodeAction {
  constructor(title, kind) {
    this.title = title;
    this.kind = kind;
  }
}

class CodeActionKind {
  constructor(value) {
    this.value = String(value == null ? '' : value);
  }

  append(parts) {
    if (!parts) return this;
    return new CodeActionKind(`${this.value}.${parts}`);
  }

  intersects(other) {
    const value = other && typeof other === 'object' ? other.value : other;
    if (typeof value !== 'string') return false;
    return this.contains(other) || value === this.value || value.startsWith(`${this.value}.`) || this.value.startsWith(`${value}.`);
  }

  contains(other) {
    const value = other && typeof other === 'object' ? other.value : other;
    return typeof value === 'string' && (value === this.value || value.startsWith(`${this.value}.`));
  }
}

CodeActionKind.Empty = new CodeActionKind('');
CodeActionKind.QuickFix = new CodeActionKind('quickfix');
CodeActionKind.Refactor = new CodeActionKind('refactor');
CodeActionKind.RefactorExtract = new CodeActionKind('refactor.extract');
CodeActionKind.RefactorInline = new CodeActionKind('refactor.inline');
CodeActionKind.RefactorRewrite = new CodeActionKind('refactor.rewrite');
CodeActionKind.Source = new CodeActionKind('source');
CodeActionKind.SourceOrganizeImports = new CodeActionKind('source.organizeImports');
CodeActionKind.SourceFixAll = new CodeActionKind('source.fixAll');

class CodeLens {
  constructor(range, command) {
    this.range = range;
    this.command = command;
    this.isResolved = false;
  }
}

class TextEdit {
  constructor(range, newText) {
    this.range = range;
    this.newText = newText;
  }

  static replace(range, newText) {
    return new TextEdit(range, newText);
  }

  static insert(position, newText) {
    return new TextEdit(new Range(position, position), newText);
  }

  static delete(range) {
    return new TextEdit(range, '');
  }
}

class WorkspaceEdit {
  constructor() {
    this._entries = [];
  }

  replace(uri, range, newText) {
    this._entries.push({ type: 'replace', uri, range, newText });
  }

  insert(uri, position, newText) {
    this._entries.push({ type: 'insert', uri, position, newText });
  }

  delete(uri, range) {
    this._entries.push({ type: 'delete', uri, range });
  }

  set(uri, edits) {
    this._entries.push({ type: 'set', uri, edits });
  }

  createFile(uri, options, metadata) {
    this._entries.push({ type: 'createFile', uri, options, metadata });
  }

  deleteFile(uri, options, metadata) {
    this._entries.push({ type: 'deleteFile', uri, options, metadata });
  }

  renameFile(oldUri, newUri, options, metadata) {
    this._entries.push({ type: 'renameFile', oldUri, newUri, options, metadata });
  }

  entries() {
    return this._entries.map((entry) => [entry.uri || entry.oldUri, entry]);
  }
}

class TreeItem {
  constructor(label, collapsibleState = 0) {
    this.label = label;
    this.collapsibleState = collapsibleState;
  }
}

class FileSystemError extends Error {
  constructor(messageOrUri) {
    const text = messageOrUri instanceof Uri ? messageOrUri.toString() : String(messageOrUri);
    super(text);
    this.name = 'FileSystemError';
  }

  static FileNotFound(messageOrUri) {
    return new FileSystemError(messageOrUri || 'File not found');
  }

  static FileExists(messageOrUri) {
    return new FileSystemError(messageOrUri || 'File exists');
  }

  static FileNotADirectory(messageOrUri) {
    return new FileSystemError(messageOrUri || 'File is not a directory');
  }

  static FileIsADirectory(messageOrUri) {
    return new FileSystemError(messageOrUri || 'File is a directory');
  }

  static NoPermissions(messageOrUri) {
    return new FileSystemError(messageOrUri || 'No permissions');
  }

  static Unavailable(messageOrUri) {
    return new FileSystemError(messageOrUri || 'Unavailable');
  }
}

const DiagnosticSeverity = { Error: 0, Warning: 1, Information: 2, Hint: 3 };
const DiagnosticTag = { Unnecessary: 1, Deprecated: 2 };
const FileType = { Unknown: 0, File: 1, Directory: 2, SymbolicLink: 64 };
const FileChangeType = { Changed: 1, Created: 2, Deleted: 3 };
const ConfigurationTarget = { Global: 1, Workspace: 2, WorkspaceFolder: 3 };
const StatusBarAlignment = { Left: 1, Right: 2 };
const ViewColumn = { Active: -1, Beside: -2, One: 1, Two: 2, Three: 3, Four: 4, Five: 5, Six: 6, Seven: 7, Eight: 8, Nine: 9 };
const ProgressLocation = { SourceControl: 1, Window: 10, Notification: 15 };
const EndOfLine = { LF: 1, CRLF: 2 };
const ExtensionMode = { Production: 1, Development: 2, Test: 3 };
const ExtensionKind = { UI: 1, Workspace: 2 };
const UIKind = { Desktop: 1, Web: 2 };
const ColorThemeKind = { Light: 1, Dark: 2, HighContrast: 3, HighContrastLight: 4 };
const QuickPickItemKind = { Separator: -1, Default: 0 };
const TextDocumentSaveReason = { Manual: 1, AfterDelay: 2, FocusOut: 3 };
const TextEditorRevealType = { Default: 0, InCenter: 1, InCenterIfOutsideViewport: 2, AtTop: 3 };
const TextEditorSelectionChangeKind = { Keyboard: 1, Mouse: 2, Command: 3 };
const OverviewRulerLane = { Left: 1, Center: 2, Right: 4, Full: 7 };
const DecorationRangeBehavior = { OpenOpen: 0, ClosedClosed: 1, OpenClosed: 2, ClosedOpen: 3 };
const TerminalExitReason = { Unknown: 0, Shutdown: 1, Process: 2, User: 3, Extension: 4 };
const TaskScope = { Global: 1, Workspace: 2 };
const LanguageStatusSeverity = { Information: 0, Warning: 1, Error: 2 };
const CompletionItemKind = {
  Text: 0,
  Method: 1,
  Function: 2,
  Constructor: 3,
  Field: 4,
  Variable: 5,
  Class: 6,
  Interface: 7,
  Module: 8,
  Property: 9,
  Unit: 10,
  Value: 11,
  Enum: 12,
  Keyword: 13,
  Snippet: 14,
  Color: 15,
  File: 16,
  Reference: 17,
  Folder: 18,
  EnumMember: 19,
  Constant: 20,
  Struct: 21,
  Event: 22,
  Operator: 23,
  TypeParameter: 24,
};
const SymbolKind = {
  File: 0,
  Module: 1,
  Namespace: 2,
  Package: 3,
  Class: 4,
  Method: 5,
  Property: 6,
  Field: 7,
  Constructor: 8,
  Enum: 9,
  Interface: 10,
  Function: 11,
  Variable: 12,
  Constant: 13,
  String: 14,
  Number: 15,
  Boolean: 16,
  Array: 17,
  Object: 18,
  Key: 19,
  Null: 20,
  EnumMember: 21,
  Struct: 22,
  Event: 23,
  Operator: 24,
  TypeParameter: 25,
};
const TreeItemCollapsibleState = { None: 0, Collapsed: 1, Expanded: 2 };

class Cancellation {
  constructor() {
    const emitter = new EventEmitter();
    const self = this;
    this._emitter = emitter;
    this._cancelled = false;
    this.token = {
      _tokenId: '',
      get isCancellationRequested() {
        return self._cancelled;
      },
      onCancellationRequested: (listener, thisArgs, disposables) => emitter.event(listener, thisArgs, disposables),
    };
  }

  cancel() {
    if (this._cancelled) return;
    this._cancelled = true;
    this._emitter.fire();
  }

  dispose() {
    this._emitter.dispose();
  }
}

const windowState = { focused: true };

const languageIdByExtension = {
  js: 'javascript',
  mjs: 'javascript',
  cjs: 'javascript',
  jsx: 'javascriptreact',
  ts: 'typescript',
  mts: 'typescript',
  cts: 'typescript',
  tsx: 'typescriptreact',
  json: 'json',
  jsonc: 'jsonc',
  py: 'python',
  pyw: 'python',
  rs: 'rust',
  md: 'markdown',
  mdx: 'markdown',
  html: 'html',
  htm: 'html',
  css: 'css',
  scss: 'scss',
  less: 'less',
  xml: 'xml',
  yaml: 'yaml',
  yml: 'yaml',
  toml: 'toml',
  sh: 'shellscript',
  bash: 'shellscript',
  ps1: 'powershell',
  c: 'c',
  h: 'c',
  cpp: 'cpp',
  cc: 'cpp',
  hpp: 'cpp',
  go: 'go',
  java: 'java',
  rb: 'ruby',
  php: 'php',
  sql: 'sql',
  txt: 'plaintext',
};

function languageIdForPath(fsPath) {
  const text = String(fsPath || '');
  const base = path.basename(text).toLowerCase();
  if (base === 'dockerfile') return 'dockerfile';
  if (base === 'makefile') return 'makefile';
  const dot = base.lastIndexOf('.');
  if (dot < 0) return 'plaintext';
  return languageIdByExtension[base.slice(dot + 1)] || 'plaintext';
}

const onDidChangeConfigurationEmitter = new EventEmitter();
const onDidChangeWorkspaceFoldersEmitter = new EventEmitter();
const onDidOpenTextDocumentEmitter = new EventEmitter();
const onDidCloseTextDocumentEmitter = new EventEmitter();
const onDidChangeTextDocumentEmitter = new EventEmitter();
const onDidSaveTextDocumentEmitter = new EventEmitter();
const onWillSaveTextDocumentEmitter = new EventEmitter();
const onDidCreateFilesEmitter = new EventEmitter();
const onDidDeleteFilesEmitter = new EventEmitter();
const onDidRenameFilesEmitter = new EventEmitter();
const onDidGrantWorkspaceTrustEmitter = new EventEmitter();
const onDidChangeActiveTextEditorEmitter = new EventEmitter();
const onDidChangeVisibleTextEditorsEmitter = new EventEmitter();
const onDidChangeTextEditorSelectionEmitter = new EventEmitter();
const onDidChangeTextEditorVisibleRangesEmitter = new EventEmitter();
const onDidChangeTextEditorOptionsEmitter = new EventEmitter();
const onDidChangeTextEditorViewColumnEmitter = new EventEmitter();
const onDidChangeWindowStateEmitter = new EventEmitter();
const onDidChangeDiagnosticsEmitter = new EventEmitter();
const onDidChangeExtensionsEmitter = new EventEmitter();
const onWillCreateFilesEmitter = new EventEmitter();
const onWillDeleteFilesEmitter = new EventEmitter();
const onWillRenameFilesEmitter = new EventEmitter();
const onWillSaveNotebookDocumentEmitter = new EventEmitter();
const onDidChangeActiveNotebookEditorEmitter = new EventEmitter();
const onDidChangeNotebookEditorSelectionEmitter = new EventEmitter();
const onDidChangeNotebookEditorVisibleRangesEmitter = new EventEmitter();
const onDidChangeVisibleNotebookEditorsEmitter = new EventEmitter();
const onDidChangeLogLevelEmitter = new EventEmitter();
const onDidChangeShellEmitter = new EventEmitter();
const onDidChangeTelemetryEnabledEmitter = new EventEmitter();
const onDidChangeActiveStackItemEmitter = new EventEmitter();

const editorHost = createEditorHost({
  Uri,
  Position,
  Range,
  Selection,
  TextEdit,
  WorkspaceEdit,
  Diagnostic,
  DiagnosticSeverity,
  EventEmitter,
  Disposable,
  host,
  warnOnce,
  noopDisposable,
  languageIdForPath,
  windowState,
  CancellationError,
  Cancellation,
  emitters: {
    onDidChangeConfiguration: onDidChangeConfigurationEmitter,
    onDidChangeWorkspaceFolders: onDidChangeWorkspaceFoldersEmitter,
    onDidOpenTextDocument: onDidOpenTextDocumentEmitter,
    onDidCloseTextDocument: onDidCloseTextDocumentEmitter,
    onDidChangeTextDocument: onDidChangeTextDocumentEmitter,
    onDidSaveTextDocument: onDidSaveTextDocumentEmitter,
    onWillSaveTextDocument: onWillSaveTextDocumentEmitter,
    onDidChangeActiveTextEditor: onDidChangeActiveTextEditorEmitter,
    onDidChangeVisibleTextEditors: onDidChangeVisibleTextEditorsEmitter,
    onDidChangeTextEditorSelection: onDidChangeTextEditorSelectionEmitter,
    onDidChangeTextEditorVisibleRanges: onDidChangeTextEditorVisibleRangesEmitter,
    onDidChangeTextEditorOptions: onDidChangeTextEditorOptionsEmitter,
    onDidChangeTextEditorViewColumn: onDidChangeTextEditorViewColumnEmitter,
    onDidGrantWorkspaceTrust: onDidGrantWorkspaceTrustEmitter,
    onDidChangeDiagnostics: onDidChangeDiagnosticsEmitter,
    onDidChangeWindowState: onDidChangeWindowStateEmitter,
  },
});

function createDiagnosticCollection(name) {
  return editorHost.createDiagnosticCollection(name);
}

function isConfigurationObject(value) {
  return value !== null && typeof value === 'object' && !Array.isArray(value);
}

function cloneConfigurationValue(value) {
  if (Array.isArray(value)) return value.map(cloneConfigurationValue);
  if (!isConfigurationObject(value)) return value;
  const result = {};
  for (const [key, entry] of Object.entries(value)) result[key] = cloneConfigurationValue(entry);
  return result;
}

function nestedConfigurationValue(current, keyPath) {
  const start = `${keyPath}.`;
  let result;
  for (const [key, value] of Object.entries(current)) {
    if (!key.startsWith(start)) continue;
    const remainder = key.slice(start.length);
    if (!remainder) continue;
    if (result === undefined) result = {};
    const parts = remainder.split('.');
    let cursor = result;
    for (let index = 0; index < parts.length - 1; index += 1) {
      const part = parts[index];
      if (!isConfigurationObject(cursor[part])) cursor[part] = {};
      cursor = cursor[part];
    }
    const leaf = parts[parts.length - 1];
    const cloned = cloneConfigurationValue(value);
    if (isConfigurationObject(cursor[leaf]) && isConfigurationObject(cloned)) {
      cursor[leaf] = { ...cursor[leaf], ...cloned };
    } else {
      cursor[leaf] = cloned;
    }
  }
  return result;
}

function lookupConfigurationValue(current, fullKey) {
  if (Object.prototype.hasOwnProperty.call(current, fullKey) && current[fullKey] !== undefined) {
    return current[fullKey];
  }
  return nestedConfigurationValue(current, fullKey);
}

function getConfiguration(section, scope) {
  const sectionName = typeof section === 'string' ? section.trim() : '';
  const prefix = sectionName ? `${sectionName}.` : '';
  const fullKey = (key) => `${prefix}${String(key)}`;
  const values = () => (host.state.configuration && typeof host.state.configuration === 'object' ? host.state.configuration : {});
  const configuration = {
    get(key, defaultValue) {
      const value = lookupConfigurationValue(values(), fullKey(key));
      return value !== undefined ? value : defaultValue;
    },
    has(key) {
      return lookupConfigurationValue(values(), fullKey(key)) !== undefined;
    },
    inspect(key) {
      const current = values();
      const full = fullKey(key);
      const value = lookupConfigurationValue(current, full);
      return {
        key: full,
        defaultValue: value,
        globalValue: undefined,
        workspaceValue: undefined,
        workspaceFolderValue: undefined,
      };
    },
    async update(key, value, configurationTarget) {
      const full = fullKey(key);
      const result = await getTransport().request('workspace.updateConfiguration', {
        key: full,
        value: value === undefined ? null : value,
        target: configurationTarget === undefined ? null : configurationTarget,
      });
      if (result && result.configuration && typeof result.configuration === 'object') {
        host.state.configuration = { ...result.configuration };
      }
      const event = {
        affectsConfiguration(candidate) {
          const target = String(candidate || '');
          return full === target || full.startsWith(`${target}.`);
        },
      };
      onDidChangeConfigurationEmitter.fire(event);
    },
  };
  for (const key of Object.keys(values())) {
    if (prefix && !key.startsWith(prefix)) continue;
    const name = prefix ? key.slice(prefix.length) : key;
    if (!name || Object.prototype.hasOwnProperty.call(configuration, name)) continue;
    Object.defineProperty(configuration, name, {
      enumerable: true,
      configurable: true,
      get() {
        return values()[key];
      },
    });
  }
  if (!prefix) {
    for (const key of Object.keys(values())) {
      const dot = key.indexOf('.');
      if (dot <= 0) continue;
      const name = key.slice(0, dot);
      if (Object.prototype.hasOwnProperty.call(configuration, name)) continue;
      Object.defineProperty(configuration, name, {
        enumerable: true,
        configurable: true,
        get() {
          return nestedConfigurationValue(values(), name);
        },
      });
    }
  }
  return configuration;
}

async function openTextDocument(uriOrPath) {
  return editorHost.openTextDocument(uriOrPath);
}

const workspaceFs = {
  async readFile(uri) {
    const result = await getTransport().request('workspace.readFile', { path: uri.fsPath });
    return Buffer.from(result && Array.isArray(result.data) ? result.data : []);
  },
  async writeFile(uri, content) {
    const bytes = content instanceof Uint8Array ? Array.from(content) : Array.from(Buffer.from(String(content)));
    await getTransport().request('workspace.writeFile', { path: uri.fsPath, data: bytes });
  },
  async stat(uri) {
    const result = await getTransport().request('workspace.stat', { path: uri.fsPath });
    return {
      type: result && result.type !== undefined ? result.type : FileType.Unknown,
      ctime: result && result.ctime ? result.ctime : 0,
      mtime: result && result.mtime ? result.mtime : 0,
      size: result && result.size ? result.size : 0,
    };
  },
  async readDirectory(uri) {
    const result = await getTransport().request('workspace.readDirectory', { path: uri.fsPath });
    const entries = result && Array.isArray(result.entries) ? result.entries : [];
    return entries.map((entry) => [entry[0], entry[1]]);
  },
  async createDirectory(uri) {
    await getTransport().request('workspace.createDirectory', { path: uri.fsPath });
  },
  async delete(uri, options) {
    await getTransport().request('workspace.delete', { path: uri.fsPath, recursive: !!(options && options.recursive) });
  },
  async rename(source, target, options) {
    await getTransport().request('workspace.rename', {
      source: source.fsPath,
      target: target.fsPath,
      overwrite: !!(options && options.overwrite),
    });
  },
  async copy(source, target, options) {
    await getTransport().request('workspace.copy', {
      source: source.fsPath,
      target: target.fsPath,
      overwrite: !!(options && options.overwrite),
    });
  },
  isWritableFileSystem(scheme) {
    return scheme === 'file' || scheme === 'nova-remote';
  },
};

function workspaceFolders() {
  const list = Array.isArray(host.state.workspaceFolders) ? host.state.workspaceFolders : [];
  const result = list
    .map((folder, index) => {
      const fsPath = typeof folder === 'string' ? folder : folder && (folder.path || (folder.uri && folder.uri.fsPath));
      if (!fsPath) return null;
      return {
        uri: Uri.file(String(fsPath)),
        name: folder && typeof folder === 'object' && folder.name ? String(folder.name) : path.basename(String(fsPath)) || String(fsPath),
        index,
      };
    })
    .filter(Boolean);
  return result.length > 0 ? result : undefined;
}

function asRelativePath(pathOrUri, includeWorkspaceFolder) {
  const uri = pathOrUri instanceof Uri ? pathOrUri : Uri.file(String(pathOrUri));
  const folders = workspaceFolders();
  if (!folders) return uri.fsPath;
  for (const folder of folders) {
    const relative = path.relative(folder.uri.fsPath, uri.fsPath);
    if (!relative.startsWith('..') && !path.isAbsolute(relative)) {
      const normalized = relative.replace(/\\/g, '/');
      return includeWorkspaceFolder ? `${folder.name}/${normalized}` : normalized;
    }
  }
  return uri.fsPath;
}

function getWorkspaceFolder(uri) {
  const folders = workspaceFolders();
  if (!folders || !(uri instanceof Uri)) return undefined;
  return folders.find((folder) => {
    const relative = path.relative(folder.uri.fsPath, uri.fsPath);
    return relative === '' || (!relative.startsWith('..') && !path.isAbsolute(relative));
  });
}

const onDidOpenNotebookDocumentEmitter = new EventEmitter();
const onDidChangeNotebookDocumentEmitter = new EventEmitter();
const onDidSaveNotebookDocumentEmitter = new EventEmitter();
const onDidCloseNotebookDocumentEmitter = new EventEmitter();

const textDocumentContentProviders = new Map();
let nextContentProviderId = 1;
const fileSystemProviders = new Map();
let nextFileSystemProviderId = 1;
const timelineProviders = new Map();
const workspaceTimelineProviders = new Map();
let nextTimelineProvider = 1;

const workspace = {
  get workspaceFolders() {
    return workspaceFolders();
  },
  get name() {
    const folders = workspaceFolders();
    return folders ? folders[0].name : undefined;
  },
  get remoteAuthority() {
    return typeof host.state.remoteAuthority === 'string' && host.state.remoteAuthority
      ? host.state.remoteAuthority
      : undefined;
  },
  get workspaceFile() {
    return undefined;
  },
  get rootPath() {
    const folders = workspaceFolders();
    return folders ? folders[0].uri.fsPath : undefined;
  },
  get textDocuments() {
    return editorHost.textDocuments();
  },
  get notebookDocuments() {
    return [...notebookDocuments.values()].filter((record) => !record.closed).map((record) => record.document);
  },
  get isTrusted() {
    return host.state.workspaceTrusted !== false;
  },
  get isAgentManaged() {
    return host.state.isAgentManaged === true;
  },
  onDidOpenNotebookDocument: onDidOpenNotebookDocumentEmitter.event,
  onDidChangeNotebookDocument: onDidChangeNotebookDocumentEmitter.event,
  onDidSaveNotebookDocument: onDidSaveNotebookDocumentEmitter.event,
  onDidCloseNotebookDocument: onDidCloseNotebookDocumentEmitter.event,
  onDidChangeConfiguration: onDidChangeConfigurationEmitter.event,
  onDidChangeWorkspaceFolders: onDidChangeWorkspaceFoldersEmitter.event,
  onDidOpenTextDocument: onDidOpenTextDocumentEmitter.event,
  onDidCloseTextDocument: onDidCloseTextDocumentEmitter.event,
  onDidChangeTextDocument: onDidChangeTextDocumentEmitter.event,
  onDidSaveTextDocument: onDidSaveTextDocumentEmitter.event,
  onWillSaveTextDocument: onWillSaveTextDocumentEmitter.event,
  onDidCreateFiles: onDidCreateFilesEmitter.event,
  onDidDeleteFiles: onDidDeleteFilesEmitter.event,
  onDidRenameFiles: onDidRenameFilesEmitter.event,
  onWillCreateFiles: onWillCreateFilesEmitter.event,
  onWillDeleteFiles: onWillDeleteFilesEmitter.event,
  onWillRenameFiles: onWillRenameFilesEmitter.event,
  onWillSaveNotebookDocument: onWillSaveNotebookDocumentEmitter.event,
  onDidGrantWorkspaceTrust: onDidGrantWorkspaceTrustEmitter.event,
  async decode(content) {
    return Buffer.from(content || []).toString('utf8');
  },
  async encode(content) {
    return new Uint8Array(Buffer.from(String(content == null ? '' : content), 'utf8'));
  },
  async openNotebookDocument(uriOrType, content) {
    return openNotebookDocumentWithViewType(uriOrType, undefined, content);
  },
  registerNotebookSerializer(notebookType, serializer, options) {
    return notebooks.registerNotebookSerializer(notebookType, serializer, options);
  },
  registerTaskProvider(type, provider) {
    return tasks.registerTaskProvider(type, provider);
  },
  registerTimelineProvider(id, label, scheme, provider) {
    const key = String(id == null ? '' : id).trim();
    if (!key) throw new TypeError('registerTimelineProvider expects an id');
    if (!provider || typeof provider !== 'object') throw new TypeError('Timeline provider must be an object');
    const entry = { id: `tl${nextTimelineProvider++}`, key, label: String(label == null ? '' : label), scheme, provider };
    timelineProviders.set(key, entry);
    return new Disposable(() => {
      if (timelineProviders.get(key) === entry) timelineProviders.delete(key);
    });
  },
  registerWorkspaceTimelineProvider(id, label, provider) {
    const key = String(id == null ? '' : id).trim();
    if (!key) throw new TypeError('registerWorkspaceTimelineProvider expects an id');
    if (!provider || typeof provider !== 'object') throw new TypeError('Workspace timeline provider must be an object');
    const entry = { id: `tw${nextTimelineProvider++}`, key, label: String(label == null ? '' : label), provider };
    workspaceTimelineProviders.set(key, entry);
    return new Disposable(() => {
      if (workspaceTimelineProviders.get(key) === entry) workspaceTimelineProviders.delete(key);
    });
  },
  async save(uri) {
    if (!(uri instanceof Uri)) return undefined;
    try {
      const document = await workspace.openTextDocument(uri);
      if (!document) return undefined;
      const saved = await document.save();
      return saved ? uri : undefined;
    } catch (_) {
      return undefined;
    }
  },
  async saveAs(uri) {
    return workspace.save(uri);
  },
  updateWorkspaceFolders(start, deleteCount, ...workspaceFoldersToAdd) {
    const current = workspaceFolders() || [];
    const startIndex = Math.max(0, Number(start) || 0);
    if (startIndex > current.length) return false;
    const removeCount = deleteCount === undefined || deleteCount === null ? current.length - startIndex : Math.max(0, Number(deleteCount) || 0);
    const removed = current.slice(startIndex, startIndex + removeCount);
    const added = [];
    for (const folder of workspaceFoldersToAdd) {
      if (!folder || typeof folder !== 'object') continue;
      const folderUri = folder.uri instanceof Uri ? folder.uri : typeof folder.uri === 'string' ? Uri.file(folder.uri) : undefined;
      if (!folderUri) continue;
      added.push({
        uri: folderUri,
        name: folder.name ? String(folder.name) : path.basename(folderUri.fsPath) || folderUri.fsPath,
        index: 0,
      });
    }
    const next = current.slice();
    next.splice(startIndex, removeCount, ...added);
    host.state.workspaceFolders = next.map((folder) => ({ path: folder.uri.fsPath, name: folder.name, uri: folder.uri.toString() }));
    const refreshed = workspaceFolders() || [];
    const addedWithIndex = added.map((folder) => {
      const found = refreshed.find((item) => item.uri.toString() === folder.uri.toString());
      return found || { ...folder, index: refreshed.length };
    });
    onDidChangeWorkspaceFoldersEmitter.fire({ added: addedWithIndex, removed });
    return true;
  },
  getConfiguration,
  openTextDocument,
  async applyEdit(edit, metadata) {
    return editorHost.applyWorkspaceEdit(edit);
  },
  async saveAll() {
    return editorHost.saveAll();
  },
  asRelativePath,
  getWorkspaceFolder,
  createFileSystemWatcher(globPattern, ignoreCreateEvents, ignoreChangeEvents, ignoreDeleteEvents) {
    return editorHost.createFileSystemWatcher(globPattern, ignoreCreateEvents, ignoreChangeEvents, ignoreDeleteEvents);
  },
  registerTextDocumentContentProvider(scheme, provider) {
    const key = String(scheme == null ? '' : scheme).trim();
    if (!key) throw new TypeError('registerTextDocumentContentProvider expects a scheme');
    if (!provider || typeof provider !== 'object' || typeof provider.provideTextDocumentContent !== 'function') {
      throw new TypeError('Text document content provider must implement provideTextDocumentContent');
    }
    const id = `cp${nextContentProviderId++}`;
    textDocumentContentProviders.set(key.toLowerCase(), { id, scheme: key, provider });
    return new Disposable(() => {
      const entry = textDocumentContentProviders.get(key.toLowerCase());
      if (entry && entry.id === id) textDocumentContentProviders.delete(key.toLowerCase());
    });
  },
  registerFileSystemProvider(scheme, provider, options) {
    const key = String(scheme == null ? '' : scheme).trim();
    if (!key) throw new TypeError('registerFileSystemProvider expects a scheme');
    if (!provider || typeof provider !== 'object') {
      throw new TypeError('File system provider must be an object');
    }
    const id = `fp${nextFileSystemProviderId++}`;
    const opts = options && typeof options === 'object' ? options : {};
    fileSystemProviders.set(key.toLowerCase(), {
      id,
      scheme: key,
      provider,
      options: opts,
      capabilities: provider.capabilities !== undefined ? provider.capabilities : 0,
      isReadonly: !!opts.isReadonly,
    });
    return new Disposable(() => {
      const entry = fileSystemProviders.get(key.toLowerCase());
      if (entry && entry.id === id) fileSystemProviders.delete(key.toLowerCase());
    });
  },
  async findFiles(include, exclude, maxResults, token) {
    return editorHost.findFiles(include, exclude, maxResults, token);
  },
  fs: workspaceFs,
};

function showStatusBarMessage(text) {
  getTransport().notify('window.showStatusBarMessage', { text: String(text == null ? '' : text) });
  return noopDisposable();
}

function tooltipText(value) {
  if (value === undefined || value === null) return '';
  if (typeof value === 'string') return value;
  if (typeof value === 'object' && value.value !== undefined) return String(value.value);
  return String(value);
}

const fileDecorationProviders = new Map();
let nextFileDecorationProvider = 1;
const terminalLinkProviders = new Map();
let nextTerminalLinkProvider = 1;

function createStatusBarItem(idOrAlignment, alignmentOrPriority, priorityArg) {
  let id;
  let alignment;
  let priority;
  if (typeof idOrAlignment === 'string') {
    id = idOrAlignment;
    alignment = typeof alignmentOrPriority === 'number' ? alignmentOrPriority : StatusBarAlignment.Left;
    priority = typeof priorityArg === 'number' ? priorityArg : undefined;
  } else {
    id = `js-item-${host.nextStatusItem++}`;
    alignment = typeof idOrAlignment === 'number' ? idOrAlignment : StatusBarAlignment.Left;
    priority = typeof alignmentOrPriority === 'number' ? alignmentOrPriority : undefined;
  }
  const state = {
    id,
    text: '',
    tooltip: '',
    command: undefined,
    color: undefined,
    backgroundColor: undefined,
    name: undefined,
    alignment,
    priority,
  };
  let visible = false;
  const sync = (show) => {
    let command = '';
    if (typeof state.command === 'string') command = state.command;
    else if (state.command && typeof state.command === 'object') command = String(state.command.command || state.command.id || '');
    getTransport().notify('statusBar/update', {
      id: state.id,
      text: String(state.text == null ? '' : state.text),
      tooltip: tooltipText(state.tooltip),
      alignment: state.alignment === StatusBarAlignment.Right ? 'right' : 'left',
      command,
      priority: typeof state.priority === 'number' ? state.priority : null,
      visible: show,
    });
  };
  const item = {
    show() {
      visible = true;
      sync(true);
    },
    hide() {
      visible = false;
      sync(false);
    },
    dispose() {
      visible = false;
      sync(false);
      host.statusItems.delete(id);
    },
  };
  Object.defineProperties(item, {
    id: { value: id, enumerable: true },
    text: {
      get: () => state.text,
      set: (value) => {
        state.text = value;
        if (visible) sync(true);
      },
      enumerable: true,
    },
    tooltip: {
      get: () => state.tooltip,
      set: (value) => {
        state.tooltip = value;
        if (visible) sync(true);
      },
      enumerable: true,
    },
    command: {
      get: () => state.command,
      set: (value) => {
        state.command = value;
        if (visible) sync(true);
      },
      enumerable: true,
    },
    color: {
      get: () => state.color,
      set: (value) => {
        state.color = value;
        if (visible) sync(true);
      },
      enumerable: true,
    },
    backgroundColor: {
      get: () => state.backgroundColor,
      set: (value) => {
        state.backgroundColor = value;
        if (visible) sync(true);
      },
      enumerable: true,
    },
    name: {
      get: () => state.name,
      set: (value) => {
        state.name = value;
      },
      enumerable: true,
    },
    alignment: { get: () => state.alignment, enumerable: true },
    priority: { get: () => state.priority, enumerable: true },
  });
  host.statusItems.set(id, item);
  return item;
}

function createOutputChannel(name, options) {
  const id = `o${nextOutputChannel++}`;
  const channelName = String(name || 'Output');
  const isLogChannel = Boolean(options && typeof options === 'object' && options.log);
  const logLevelEmitter = new EventEmitter();
  let channelLogLevel = 3;
  let disposed = false;
  const send = (method, params) => {
    if (disposed) return;
    const transport = getTransport();
    if (!transport) return;
    try {
      transport.notify(method, { id, ...(params || {}) });
    } catch (_) {
      // ignore notification failures during shutdown
    }
  };
  send('output/create', { name: channelName });
  const channel = {
    name: channelName,
    get logLevel() {
      return channelLogLevel;
    },
    set logLevel(value) {
      const next = typeof value === 'number' && Number.isFinite(value) ? Math.max(0, Math.min(5, Math.trunc(value))) : channelLogLevel;
      if (next === channelLogLevel) return;
      channelLogLevel = next;
      logLevelEmitter.fire(channelLogLevel);
    },
    onDidChangeLogLevel: logLevelEmitter.event,
    append(value) {
      send('output/append', { text: String(value == null ? '' : value) });
    },
    appendLine(value) {
      send('output/append', { text: `${String(value == null ? '' : value)}\n` });
    },
    replace(value) {
      send('output/replace', { text: String(value == null ? '' : value) });
    },
    clear() {
      send('output/clear');
    },
    show() {
      send('output/show');
    },
    hide() {
      send('output/hide');
    },
    dispose() {
      if (disposed) return;
      send('output/dispose');
      disposed = true;
      logLevelEmitter.dispose();
      host.outputChannels.delete(channel);
    },
    trace(message, ...args) {
      if (!isLogChannel || channelLogLevel <= 1) this.appendLine(formatLog(message, args));
    },
    debug(message, ...args) {
      if (!isLogChannel || channelLogLevel <= 2) this.appendLine(formatLog(message, args));
    },
    info(message, ...args) {
      if (!isLogChannel || channelLogLevel <= 3) this.appendLine(formatLog(message, args));
    },
    warn(message, ...args) {
      if (!isLogChannel || channelLogLevel <= 4) this.appendLine(formatLog(message, args));
    },
    error(message, ...args) {
      const text = formatLog(message, args);
      if (!isLogChannel || channelLogLevel <= 5) this.appendLine(text);
      const transport = getTransport();
      if (transport) transport.log('error', text);
    },
  };
  host.outputChannels.add(channel);
  return channel;
}

async function showMessage(severity, message, optionsOrFirstItem, ...restItems) {
  return editorHost.showMessage(severity, message, optionsOrFirstItem, restItems);
}

function createQuickPickStub() {
  return editorHost.createQuickPick();
}

function createInputBoxStub() {
  return editorHost.createInputBox();
}

let nextTerminalId = 1;
const terminalInstances = new Map();
const onDidOpenTerminalEmitter = new EventEmitter();
const onDidCloseTerminalEmitter = new EventEmitter();
const onDidChangeActiveTerminalEmitter = new EventEmitter();
const onDidChangeTerminalStateEmitter = new EventEmitter();
const onDidStartTerminalShellExecutionEmitter = new EventEmitter();
const onDidEndTerminalShellExecutionEmitter = new EventEmitter();
const onDidChangeTerminalShellIntegrationEmitter = new EventEmitter();
const onDidWriteTerminalDataEmitter = new EventEmitter();
const onDidExecuteTerminalCommandEmitter = new EventEmitter();
const terminalShellExecutions = new Map();
let nextTerminalShellExecution = 1;
let activeTerminalState;

function resolveTerminalPid(terminal, pid) {
  if (!terminal || !terminal._state) return;
  terminal._state.pid = typeof pid === 'number' && pid > 0 ? pid : undefined;
  if (typeof terminal._state.resolveProcessId === 'function') {
    const resolve = terminal._state.resolveProcessId;
    terminal._state.resolveProcessId = null;
    resolve(terminal._state.pid);
  }
}

function createTerminalShellIntegration(terminal) {
  return {
    get cwd() {
      return terminal._state.cwd;
    },
    get env() {
      return terminal._state.shellEnv || {};
    },
    executeCommand(commandLine) {
      const text = typeof commandLine === 'string' ? commandLine : '';
      terminal.sendText(text, true);
    },
  };
}

class TerminalShellExecution {
  constructor(terminal, info) {
    const data = info && typeof info === 'object' ? info : {};
    const rawCommand = data.commandLine;
    this.terminal = terminal;
    this.commandLine =
      rawCommand && typeof rawCommand === 'object' && rawCommand.value !== undefined
        ? rawCommand
        : new TerminalShellExecutionCommand(typeof rawCommand === 'string' ? rawCommand : '', 2, true);
    this.command = this.commandLine;
    this.cwd = data.cwd;
    this._id = data.id;
    this._exitCode = undefined;
    this._finished = false;
    this._read = undefined;
  }
  get id() {
    return this._id;
  }
  get exitCode() {
    return this._exitCode;
  }
  async *read() {
    if (typeof this._read === 'function') {
      yield* this._read();
    }
  }
  _finish(code) {
    this._exitCode = typeof code === 'number' ? code : undefined;
    this._finished = true;
  }
}

function terminalShellExecutionFromEvent(terminal, raw) {
  const data = raw && typeof raw === 'object' ? raw : {};
  const id = data.executionId ? String(data.executionId) : `se${nextTerminalShellExecution++}`;
  let existing = terminalShellExecutions.get(id);
  const attachOutput = (execution, value) => {
    const text = value === undefined || value === null ? '' : String(value);
    execution._read = async function* () {
      if (text) yield text;
    };
  };
  if (existing && existing.terminal === terminal) {
    if (data.output !== undefined && data.output !== null) attachOutput(existing, data.output);
    return existing;
  }
  const commandLine = String(data.commandLine == null ? '' : data.commandLine);
  const command = {
    value: commandLine,
    confidence: typeof data.confidence === 'number' ? data.confidence : 2,
    isTrusted: data.isTrusted !== false,
  };
  const execution = new TerminalShellExecution(terminal, {
    id,
    commandLine: command,
    cwd: data.cwd === undefined ? undefined : Uri.file(String(data.cwd)),
  });
  attachOutput(execution, data.output);
  terminalShellExecutions.set(id, execution);
  return execution;
}

function __novaTerminalEvent(params) {
  const event = params && typeof params === 'object' ? params : {};
  const id = event.id === null || event.id === undefined ? '' : String(event.id);
  if (event.event === 'active' && !id) {
    activeTerminalState = undefined;
    onDidChangeActiveTerminalEmitter.fire(undefined);
    return;
  }
  const terminal = terminalInstances.get(id);
  if (!terminal) return;
  switch (event.event) {
    case 'opened':
      if (event.pid !== undefined && event.pid !== null) resolveTerminalPid(terminal, Number(event.pid));
      if (typeof event.cwd === 'string' && event.cwd) terminal._state.cwd = Uri.file(event.cwd);
      if (!terminal._state.shellIntegration) {
        terminal._state.shellIntegration = createTerminalShellIntegration(terminal);
        onDidChangeTerminalShellIntegrationEmitter.fire({ terminal, shellIntegration: terminal._state.shellIntegration });
      }
      onDidOpenTerminalEmitter.fire(terminal);
      break;
    case 'closed': {
      const code = typeof event.exitCode === 'number' ? event.exitCode : undefined;
      resolveTerminalPid(terminal, undefined);
      terminal._state.exitStatus = {
        code,
        reason: code === undefined ? TerminalExitReason.Unknown : TerminalExitReason.Process,
      };
      terminal._state.disposed = true;
      terminalInstances.delete(id);
      for (const [executionId, execution] of terminalShellExecutions) {
        if (execution.terminal === terminal) {
          terminalShellExecutions.delete(executionId);
          execution._finish(code);
          onDidEndTerminalShellExecutionEmitter.fire({ terminal, execution });
        }
      }
      if (activeTerminalState === terminal) {
        activeTerminalState = undefined;
        onDidChangeActiveTerminalEmitter.fire(undefined);
      }
      onDidCloseTerminalEmitter.fire(terminal);
      onDidChangeTerminalStateEmitter.fire(terminal);
      break;
    }
    case 'active':
      activeTerminalState = terminal;
      onDidChangeActiveTerminalEmitter.fire(terminal);
      break;
    case 'cwd':
      if (typeof event.cwd === 'string' && event.cwd) terminal._state.cwd = Uri.file(event.cwd);
      break;
    case 'data':
      if (typeof event.data === 'string') onDidWriteTerminalDataEmitter.fire({ terminal, data: event.data });
      break;
    case 'shellExecutionStart': {
      if (!terminal._state.shellIntegration) {
        terminal._state.shellIntegration = createTerminalShellIntegration(terminal);
        onDidChangeTerminalShellIntegrationEmitter.fire({ terminal, shellIntegration: terminal._state.shellIntegration });
      }
      const execution = terminalShellExecutionFromEvent(terminal, event.execution);
      onDidStartTerminalShellExecutionEmitter.fire({ terminal, execution });
      break;
    }
    case 'shellExecutionEnd': {
      const execution = terminalShellExecutionFromEvent(terminal, event.execution);
      terminalShellExecutions.delete(execution.id);
      const code = typeof event.exitCode === 'number' ? event.exitCode : undefined;
      execution._finish(code);
      onDidEndTerminalShellExecutionEmitter.fire({ terminal, execution });
      break;
    }
    default:
      break;
  }
}

function createTerminalImpl(optionsOrName) {
  const opts =
    typeof optionsOrName === 'string'
      ? { name: optionsOrName }
      : optionsOrName && typeof optionsOrName === 'object'
        ? optionsOrName
        : {};
  const id = `t${nextTerminalId++}`;
  const shellArgs = Array.isArray(opts.shellArgs)
    ? opts.shellArgs.map((arg) => String(arg == null ? '' : arg)).slice(0, 32)
    : typeof opts.shellArgs === 'string'
      ? [String(opts.shellArgs)]
      : [];
  const env = {};
  if (opts.env && typeof opts.env === 'object') {
    let count = 0;
    for (const key of Object.keys(opts.env)) {
      if (count >= 64) break;
      const value = opts.env[key];
      if (value === null || value === undefined) continue;
      env[String(key).slice(0, 128)] = String(value).slice(0, 4096);
      count++;
    }
  }
  const cwd =
    opts.cwd && typeof opts.cwd === 'object' && opts.cwd.fsPath
      ? String(opts.cwd.fsPath)
      : typeof opts.cwd === 'string'
        ? opts.cwd
        : '';
  let resolveProcessId;
  const processId = new Promise((resolve) => {
    resolveProcessId = resolve;
  });
  const state = {
    name: opts.name === undefined ? 'Nova Terminal' : String(opts.name),
    created: false,
    disposed: false,
    interacted: false,
    exitStatus: undefined,
    pid: undefined,
    resolveProcessId,
    shellIntegration: undefined,
    cwd: cwd ? Uri.file(cwd) : undefined,
  };
  const send = (method, params) => {
    if (state.disposed) return;
    const transport = getTransport();
    if (!transport) return;
    try {
      transport.notify(method, { id, ...(params || {}) });
    } catch (_) {
      // ignore notification failures during shutdown
    }
  };
  const ensureCreated = () => {
    if (state.created || state.disposed) return;
    state.created = true;
    send('terminal/create', {
      name: state.name,
      shellPath: opts.shellPath === undefined ? '' : String(opts.shellPath),
      shellArgs,
      cwd,
      env,
      color: opts.color === undefined ? '' : String(opts.color),
      icon: opts.iconPath === undefined ? '' : String(opts.iconPath),
      hideFromUser: !!opts.hideFromUser,
    });
  };
  const terminal = {
    _state: state,
    get name() {
      return state.name;
    },
    set name(value) {
      const next = String(value == null ? '' : value);
      if (!next.trim() || next === state.name) return;
      state.name = next.slice(0, 64);
      if (state.created) send('terminal/rename', { title: state.name });
    },
    processId,
    creationOptions: { ...opts },
    get exitStatus() {
      return state.exitStatus;
    },
    get state() {
      return { isInteractedWith: state.interacted };
    },
    get shellIntegration() {
      return state.shellIntegration;
    },
    sendText(text, shouldExecute = true) {
      if (state.disposed) return;
      const wasInteracted = state.interacted;
      state.interacted = true;
      ensureCreated();
      if (!wasInteracted) onDidChangeTerminalStateEmitter.fire(terminal);
      send('terminal/sendText', {
        text: String(text == null ? '' : text),
        addNewLine: shouldExecute !== false,
      });
    },
    show(preserveFocus = false) {
      if (state.disposed) return;
      const wasInteracted = state.interacted;
      state.interacted = true;
      ensureCreated();
      if (!wasInteracted) onDidChangeTerminalStateEmitter.fire(terminal);
      send('terminal/show', { preserveFocus: !!preserveFocus });
    },
    hide() {
      if (state.disposed) return;
      send('terminal/hide', {});
    },
    dispose() {
      if (state.disposed) return;
      if (state.created) send('terminal/dispose', {});
      state.disposed = true;
      resolveTerminalPid(terminal, undefined);
      const hadInstance = terminalInstances.delete(id);
      if (hadInstance && state.created) onDidCloseTerminalEmitter.fire(terminal);
    },
  };
  terminalInstances.set(id, terminal);
  ensureCreated();
  return terminal;
}

async function withProgress(options, task) {
  return editorHost.withProgress(options, task);
}

function createWebviewPanel(viewType, title, showOptions, options, restoredState) {
  const id = `w${nextWebviewPanel++}`;
  const state = {
    title: String(title == null ? '' : title),
    viewType: String(viewType == null ? 'webview' : viewType),
    html: '',
    visible: true,
    disposed: false,
    savedState: restoredState === undefined ? undefined : restoredState,
  };
  const disposeEmitter = new EventEmitter();
  const messageEmitter = new EventEmitter();
  const viewStateEmitter = new EventEmitter();
  const sendUpdate = () => {
    if (state.disposed) return;
    const transport = getTransport();
    if (!transport) return;
    try {
      transport.notify('webview/update', {
        id,
        title: state.title,
        viewType: state.viewType,
        html: state.html,
        visible: state.visible,
        state: state.savedState === undefined ? null : state.savedState,
      });
    } catch (_) {
      // ignore notification failures during shutdown
    }
  };
  const webview = {
    get html() {
      return state.html;
    },
    set html(value) {
      state.html = String(value == null ? '' : value);
      sendUpdate();
    },
    options: options && typeof options === 'object' ? options : {},
    cspSource: "'self'",
    asWebviewUri(uri) {
      return uri;
    },
    onDidReceiveMessage: messageEmitter.event,
    setState(value) {
      state.savedState = value;
      sendUpdate();
    },
    getState() {
      return state.savedState;
    },
    async postMessage(message) {
      if (state.disposed) return false;
      const transport = getTransport();
      if (transport) {
        try {
          transport.notify('webview/message', { id, message });
        } catch (_) {
          return false;
        }
      }
      return true;
    },
  };
  const panel = {
    viewType: state.viewType,
    get title() {
      return state.title;
    },
    set title(value) {
      state.title = String(value == null ? '' : value);
      sendUpdate();
    },
    get visible() {
      return state.visible;
    },
    get active() {
      return state.visible;
    },
    get viewColumn() {
      return 1;
    },
    webview,
    onDidDispose: disposeEmitter.event,
    onDidChangeViewState: viewStateEmitter.event,
    reveal() {
      if (state.disposed) return;
      state.visible = true;
      sendUpdate();
      viewStateEmitter.fire({ webviewPanel: panel });
    },
    dispose() {
      if (state.disposed) return;
      state.disposed = true;
      webviewPanels.delete(id);
      const transport = getTransport();
      if (transport) {
        try {
          transport.notify('webview/dispose', { id });
        } catch (_) {
          // ignore
        }
      }
      disposeEmitter.fire();
      disposeEmitter.dispose();
      messageEmitter.dispose();
      viewStateEmitter.dispose();
    },
    _novaReceiveMessage(message) {
      if (state.disposed) return;
      messageEmitter.fire(message);
    },
    _novaClosed() {
      if (state.disposed) return;
      state.disposed = true;
      webviewPanels.delete(id);
      disposeEmitter.fire();
      disposeEmitter.dispose();
      messageEmitter.dispose();
      viewStateEmitter.dispose();
    },
  };
  webviewPanels.set(id, panel);
  sendUpdate();
  return panel;
}

function __novaWebviewClosed(localId) {
  const panel = webviewPanels.get(String(localId || ''));
  if (panel) panel._novaClosed();
}

function __novaWebviewMessage(params) {
  const panel = webviewPanels.get(String((params && params.id) || ''));
  if (panel) panel._novaReceiveMessage(params ? params.message : undefined);
}

const webviewSerializers = new Map();
let nextWebviewSerializer = 1;

function registerWebviewPanelSerializerImpl(viewType, serializer) {
  const type = String(viewType == null ? '' : viewType).trim();
  if (!type) throw new TypeError('registerWebviewPanelSerializer expects a view type');
  if (!serializer || typeof serializer !== 'object' || typeof serializer.deserializeWebviewPanel !== 'function') {
    throw new TypeError('Webview panel serializer must implement deserializeWebviewPanel');
  }
  if (webviewSerializers.size >= 64) {
    warnOnce('webviewSerializer.limit', 'Webview panel serializer limit reached; serializer was not registered');
    return noopDisposable();
  }
  const id = `ws${nextWebviewSerializer++}`;
  webviewSerializers.set(id, { id, viewType: type, serializer });
  const transport = getTransport();
  if (transport) {
    try {
      transport.notify('webview/registerSerializer', { id, viewType: type });
    } catch (_) {
      // ignore notification failures during shutdown
    }
  }
  return new Disposable(() => {
    if (!webviewSerializers.delete(id)) return;
    const activeTransport = getTransport();
    if (activeTransport) {
      try {
        activeTransport.notify('webview/unregisterSerializer', { id });
      } catch (_) {
        // ignore
      }
    }
  });
}

async function __novaDeserializeWebviewPanel(params) {
  const viewType = String((params && params.viewType) || '');
  const savedState = params ? params.state : undefined;
  const entry = [...webviewSerializers.values()].find((item) => item.viewType === viewType);
  if (!entry) return { restored: false };
  const panel = createWebviewPanel(
    viewType,
    viewType,
    { viewColumn: 1, preserveFocus: true },
    {},
    savedState,
  );
  const source = new CancellationTokenSource();
  try {
    await Promise.resolve(entry.serializer.deserializeWebviewPanel(panel, savedState, source.token));
    return { restored: true };
  } catch (error) {
    warnOnce(
      `webviewSerializer.deserialize:${entry.id}`,
      `Webview serializer failed: ${error && error.message ? error.message : String(error)}`,
    );
    panel.dispose();
    return { restored: false };
  } finally {
    source.cancel();
    source.dispose();
  }
}

const customEditorProviders = new Map();
let nextCustomEditorProvider = 1;

class CustomTextEditorProvider {
  resolveCustomTextEditor() {
    throw new Error('CustomTextEditorProvider.resolveCustomTextEditor must be implemented');
  }
}

class CustomDocument {
  constructor(uri) {
    this.uri = uri;
  }
}

function registerCustomEditorProviderImpl(viewType, provider, options) {
  const type = String(viewType == null ? '' : viewType).trim();
  if (!type) throw new TypeError('registerCustomEditorProvider expects a view type');
  if (!provider || typeof provider !== 'object') {
    throw new TypeError('Custom editor provider must be an object');
  }
  if (
    typeof provider.resolveCustomTextEditor !== 'function' &&
    typeof provider.resolveCustomEditor !== 'function' &&
    typeof provider.openCustomDocument !== 'function'
  ) {
    throw new TypeError('Custom editor provider must implement resolveCustomTextEditor, resolveCustomEditor, or openCustomDocument');
  }
  if (customEditorProviders.size >= 64) {
    warnOnce('customEditor.limit', 'Custom editor provider limit reached; provider was not registered');
    return noopDisposable();
  }
  const id = `ce${nextCustomEditorProvider++}`;
  const opts = options && typeof options === 'object' ? options : {};
  customEditorProviders.set(id, { id, viewType: type, provider, options: opts });
  const transport = getTransport();
  if (transport) {
    try {
      transport.notify('customEditor/registerProvider', {
        id,
        viewType: type,
        supportsMultipleEditorsPerDocument: !!opts.supportsMultipleEditorsPerDocument,
        supportsUndoRedo: !!opts.supportsUndoRedo,
      });
    } catch (_) {
      // ignore
    }
  }
  return new Disposable(() => {
    if (!customEditorProviders.delete(id)) return;
    const activeTransport = getTransport();
    if (activeTransport) {
      try {
        activeTransport.notify('customEditor/unregisterProvider', { id });
      } catch (_) {
        // ignore
      }
    }
  });
}

async function openCustomEditorWithProvider(entry, uri, column) {
  const document = await openTextDocument(uri);
  const panel = createWebviewPanel(
    entry.viewType,
    path.basename(uri.fsPath || uri.path || 'Editor') || 'Editor',
    { viewColumn: column || 1 },
    entry.options && entry.options.webviewOptions ? entry.options.webviewOptions : {},
  );
  const tokenSource = new CancellationTokenSource();
  try {
    if (typeof entry.provider.resolveCustomTextEditor === 'function') {
      await Promise.resolve(entry.provider.resolveCustomTextEditor(document, panel, tokenSource.token));
    } else if (typeof entry.provider.openCustomDocument === 'function') {
      const customDocument = await Promise.resolve(
        entry.provider.openCustomDocument(uri, { backupId: undefined, untitledDocumentData: undefined }, tokenSource.token),
      );
      await Promise.resolve(entry.provider.resolveCustomEditor(customDocument, panel, tokenSource.token));
    } else if (typeof entry.provider.resolveCustomEditor === 'function') {
      await Promise.resolve(entry.provider.resolveCustomEditor(document, panel, tokenSource.token));
    }
  } catch (error) {
    warnOnce(
      `customEditor.resolve:${entry.id}`,
      `Custom editor provider failed: ${error && error.message ? error.message : String(error)}`,
    );
  }
}

async function runBuiltinCommand(command, args) {
  if (command === 'nova.openWith') {
    const target = args[0];
    const viewType = String(args[1] == null ? '' : args[1]);
    const column = typeof args[2] === 'number' ? args[2] : 1;
    const uri =
      target instanceof Uri
        ? target
        : typeof target === 'string'
          ? target.includes('://') || /^[A-Za-z][A-Za-z0-9+.-]*:/.test(target)
            ? Uri.parse(target)
            : Uri.file(target)
          : target && target.uri instanceof Uri
            ? target.uri
            : undefined;
    if (!uri) return { handled: true, value: undefined };
    if (notebookSerializersByViewType(viewType)) {
      await openNotebookDocumentWithViewType(uri, viewType);
      return { handled: true, value: undefined };
    }
    const editorEntry = [...customEditorProviders.values()].find((entry) => entry.viewType === viewType);
    if (editorEntry) {
      await openCustomEditorWithProvider(editorEntry, uri, column);
      return { handled: true, value: undefined };
    }
    if (viewType && viewType !== 'default') {
      warnOnce(`openWith:${viewType}`, `No custom editor or notebook serializer is registered for view type '${viewType}'`);
    }
    if (uri.scheme === 'file' || uri.scheme === 'untitled') {
      await window.showTextDocument(uri, { viewColumn: column });
    }
    return { handled: true, value: undefined };
  }
  if (command === 'nova.open') {
    const target = args[0];
    const uri =
      target instanceof Uri
        ? target
        : typeof target === 'string'
          ? /^[A-Za-z][A-Za-z0-9+.-]*:/.test(target)
            ? Uri.parse(target)
            : Uri.file(target)
          : target && target.uri instanceof Uri
            ? target.uri
            : undefined;
    if (uri && typeof args[1] === 'number') {
      await window.showTextDocument(uri, { viewColumn: args[1] });
    } else if (uri) {
      await window.showTextDocument(uri);
    }
    return { handled: true, value: undefined };
  }
  if (command === 'nova.diff') {
    const left = args[0] instanceof Uri ? args[0] : Uri.parse(String(args[0] || ''));
    const right = args[1] instanceof Uri ? args[1] : Uri.parse(String(args[1] || ''));
    const title = args[2] === undefined ? `Diff ${path.basename(left.fsPath)}` : String(args[2]);
    createWebviewPanel(
      'nova.diff',
      title,
      { viewColumn: 1 },
      {},
    );
    return { handled: true, value: undefined };
  }
  if (command === 'nova.saveAll') {
    if (command.endsWith('saveAll')) await workspace.saveAll();
    return { handled: true, value: undefined };
  }
  return { handled: false, value: undefined };
}

const webviewViewProviders = new Map();
let nextWebviewViewId = 1;

function contributedViewTitle(viewId) {
  const views =
    host.state.manifest &&
    host.state.manifest.contributes &&
    host.state.manifest.contributes.views;
  if (!views || typeof views !== 'object') return '';
  for (const group of Object.values(views)) {
    if (!Array.isArray(group)) continue;
    for (const view of group) {
      if (view && typeof view === 'object' && String(view.id || '') === viewId) {
        return typeof view.name === 'string' ? view.name : '';
      }
    }
  }
  return '';
}

function registerWebviewViewProviderImpl(viewId, provider, options) {
  if (!provider || typeof provider !== 'object' || typeof provider.resolveWebviewView !== 'function') {
    throw new TypeError('Webview view provider must implement resolveWebviewView');
  }
  if (webviewViewProviders.size >= 32) {
    warnOnce('webviewView.limit', 'Webview view provider limit reached; provider was not registered');
    return noopDisposable();
  }
  const id = `wv${nextWebviewViewId++}`;
  const state = {
    id,
    viewId: String(viewId == null ? '' : viewId),
    provider,
    options: options && typeof options === 'object' ? options : {},
    title:
      (options && typeof options.title === 'string' && options.title.trim() && options.title) ||
      contributedViewTitle(String(viewId == null ? '' : viewId)) ||
      String(viewId || 'Webview View'),
    description: '',
    html: '',
    disposed: false,
    view: null,
    tokenSource: new CancellationTokenSource(),
  };
  const send = (method, params) => {
    if (state.disposed) return;
    const transport = getTransport();
    if (!transport) return;
    try {
      transport.notify(method, { id, ...(params || {}) });
    } catch (_) {
      // ignore notification failures during shutdown
    }
  };
  const sendUpdate = () => {
    send('webviewView/update', {
      viewId: state.viewId,
      title: state.title,
      description: state.description,
      html: state.html,
    });
  };
  state.sendUpdate = sendUpdate;
  webviewViewProviders.set(id, state);
  send('webviewView/register', {
    viewId: state.viewId,
    title: state.title,
  });
  return new Disposable(() => {
    if (state.disposed) return;
    state.disposed = true;
    state.tokenSource.cancel();
    state.tokenSource.dispose();
    if (state.view) state.view._novaDispose();
    webviewViewProviders.delete(id);
    const transport = getTransport();
    if (transport) {
      try {
        transport.notify('webviewView/dispose', { id });
      } catch (_) {
        // ignore
      }
    }
  });
}

async function __novaResolveWebviewView(params) {
  const state = webviewViewProviders.get(String((params && params.providerId) || ''));
  if (!state || state.disposed) return { resolved: false };
  if (!state.view) {
    const disposeEmitter = new EventEmitter();
    const messageEmitter = new EventEmitter();
    const visibilityEmitter = new EventEmitter();
    const webview = {
      get html() {
        return state.html;
      },
      set html(value) {
        state.html = String(value == null ? '' : value);
        state.sendUpdate();
      },
      options:
        state.options && state.options.webviewOptions && typeof state.options.webviewOptions === 'object'
          ? state.options.webviewOptions
          : {},
      cspSource: "'self'",
      asWebviewUri(uri) {
        return uri;
      },
      onDidReceiveMessage: messageEmitter.event,
      _novaReceiveMessage(message) {
        if (state.disposed) return;
        messageEmitter.fire(message);
      },
      async postMessage(message) {
        if (state.disposed) return false;
        const transport = getTransport();
        if (transport) {
          try {
            transport.notify('webviewView/message', { id: state.id, message });
          } catch (_) {
            return false;
          }
        }
        return true;
      },
    };
    const view = {
      viewType: state.viewId,
      get title() {
        return state.title;
      },
      set title(value) {
        state.title = String(value == null ? '' : value);
        state.sendUpdate();
      },
      get description() {
        return state.description;
      },
      set description(value) {
        state.description = String(value == null ? '' : value);
        state.sendUpdate();
      },
      badge: undefined,
      webview,
      visible: true,
      onDidChangeVisibility: visibilityEmitter.event,
      onDidDispose: disposeEmitter.event,
      show() {
        if (state.disposed) return;
        state.sendUpdate();
      },
      _novaDispose() {
        disposeEmitter.fire();
        disposeEmitter.dispose();
        messageEmitter.dispose();
        visibilityEmitter.dispose();
      },
    };
    state.view = view;
    const context = {
      state: undefined,
      workspaceState: {
        get() { return undefined; },
        update() { return Promise.resolve(); },
        keys() { return []; },
      },
      subscriptions: [],
    };
    const resolution = Promise.resolve()
      .then(() => state.provider.resolveWebviewView(view, context, state.tokenSource.token))
      .catch((error) => {
        warnOnce(`webviewView.resolve:${state.id}`, `Webview view resolve failed: ${error && error.message ? error.message : String(error)}`);
      });
    let timeoutId;
    const timeout = new Promise((resolve) => {
      timeoutId = setTimeout(resolve, 100);
    });
    await Promise.race([resolution, timeout]);
    clearTimeout(timeoutId);
  }
  return { resolved: true };
}

const treeViewEmitters = new Map();

function registerTreeProvider(viewId, provider, options) {
  if (!provider || typeof provider !== 'object' || typeof provider.getChildren !== 'function') {
    throw new TypeError('Tree data provider must implement getChildren');
  }
  if (treeProviders.size >= 64) {
    warnOnce('treeProvider.limit', 'Tree view provider limit reached; additional views are ignored');
    return noopDisposable();
  }
  const id = `t${nextTreeProvider++}`;
  const title = options && typeof options.title === 'string' && options.title.trim() ? options.title : String(viewId || '');
  treeProviders.set(id, { id, viewId: String(viewId || ''), provider, title });
  const transport = getTransport();
  if (transport) {
    try {
      transport.notify('tree/register', { id, viewId: String(viewId || ''), title });
    } catch (_) {
      // ignore
    }
  }
  return new Disposable(() => {
    if (!treeProviders.has(id)) return;
    treeProviders.delete(id);
    const activeTransport = getTransport();
    if (activeTransport) {
      try {
        activeTransport.notify('tree/unregister', { id });
      } catch (_) {
        // ignore
      }
    }
  });
}

function treeElementKey(element) {
  const key = `e${nextTreeElement++}`;
  treeElements.set(key, element);
  while (treeElements.size > 4000) {
    const oldest = treeElements.keys().next().value;
    if (oldest === undefined) break;
    treeElements.delete(oldest);
  }
  return key;
}

async function __novaTreeChildren(params) {
  const providerId = String((params && params.providerId) || '');
  const record = treeProviders.get(providerId);
  if (!record) throw new Error(`Tree provider '${providerId}' is not registered by this extension`);
  let parent;
  const elementKey = params && params.elementKey ? String(params.elementKey) : '';
  if (elementKey) {
    if (!treeElements.has(elementKey)) throw new Error('Tree element is no longer available');
    parent = treeElements.get(elementKey);
  }
  const children = await Promise.resolve(record.provider.getChildren(parent));
  const list = Array.isArray(children) ? children.slice(0, 500) : [];
  const items = [];
  for (const child of list) {
    let item = child;
    if (typeof record.provider.getTreeItem === 'function') {
      item = await Promise.resolve(record.provider.getTreeItem(child));
    }
    if (!item || typeof item !== 'object') continue;
    let label = '';
    if (typeof item.label === 'string') label = item.label;
    else if (item.label && typeof item.label === 'object' && item.label.label !== undefined) label = String(item.label.label);
    else if (item.resourceUri instanceof Uri) label = path.basename(item.resourceUri.fsPath);
    let description = item.description === undefined ? '' : String(item.description);
    let tooltip = '';
    if (typeof item.tooltip === 'string') tooltip = item.tooltip;
    else if (item.tooltip && typeof item.tooltip === 'object') tooltip = String(item.tooltip.value || '');
    let command = null;
    if (item.command) {
      if (typeof item.command === 'string') command = item.command;
      else command = String(item.command.command || item.command.id || '');
    }
    items.push({
      key: treeElementKey(child),
      label,
      description,
      tooltip,
      collapsibleState: Math.max(0, Math.min(2, Number(item.collapsibleState) || 0)),
      command: command || null,
    });
  }
  return { items };
}

function createTreeViewImpl(viewId, options) {
  if (!options || !options.treeDataProvider) {
    throw new TypeError('createTreeView expects options.treeDataProvider');
  }
  const providerId = options.treeDataProvider;
  const registration = registerTreeProvider(viewId, providerId, { title: options.title });
  const id = `tv${nextTreeProvider++}`;
  const visibility = new EventEmitter();
  const selection = new EventEmitter();
  const expand = new EventEmitter();
  const collapse = new EventEmitter();
  const checkbox = new EventEmitter();
  treeViewEmitters.set(id, { visibility, selection, expand, collapse, checkbox });
  const view = {
    visible: true,
    selection: [],
    onDidChangeVisibility: visibility.event,
    onDidChangeSelection: selection.event,
    onDidExpandElement: expand.event,
    onDidCollapseElement: collapse.event,
    onDidChangeCheckboxState: checkbox.event,
    async reveal() {},
    dispose() {
      registration.dispose();
      const emitters = treeViewEmitters.get(id);
      treeViewEmitters.delete(id);
      if (emitters) {
        emitters.visibility.dispose();
        emitters.selection.dispose();
        emitters.expand.dispose();
        emitters.collapse.dispose();
        emitters.checkbox.dispose();
      }
    },
  };
  return view;
}

const terminalProfileProviders = new Map();
let nextTerminalProfileProvider = 1;
const uriHandlers = [];
let nextUriHandler = 1;
const tabGroupsEmitter = new EventEmitter();
const tabsEmitter = new EventEmitter();
const activeColorThemeEmitter = new EventEmitter();
const activeColorThemeState = { kind: ColorThemeKind.Dark };

function registerTerminalProfileProviderImpl(providerId, provider) {
  const id = String(providerId == null ? '' : providerId).trim();
  if (!id) throw new TypeError('registerTerminalProfileProvider expects a provider id');
  if (!provider || typeof provider !== 'object' || typeof provider.provideTerminalOptions !== 'function') {
    throw new TypeError('Terminal profile provider must implement provideTerminalOptions');
  }
  if (terminalProfileProviders.size >= 32) {
    warnOnce('terminal.profileProvider.limit', 'Terminal profile provider limit reached');
    return noopDisposable();
  }
  const localId = `tpf${nextTerminalProfileProvider++}`;
  terminalProfileProviders.set(localId, { localId, id, provider });
  const transport = getTransport();
  if (transport) {
    try {
      transport.notify('terminal/registerProfileProvider', { providerId: localId, id });
    } catch (_) {
      // ignore
    }
  }
  return new Disposable(() => {
    if (!terminalProfileProviders.delete(localId)) return;
    const activeTransport = getTransport();
    if (activeTransport) {
      try {
        activeTransport.notify('terminal/unregisterProfileProvider', { providerId: localId });
      } catch (_) {
        // ignore
      }
    }
  });
}

function registerUriHandlerImpl(handler) {
  if (!handler || typeof handler !== 'object' || typeof handler.handleUri !== 'function') {
    throw new TypeError('URI handler must implement handleUri');
  }
  const id = `uh${nextUriHandler++}`;
  uriHandlers.push({ id, handler });
  return new Disposable(() => {
    const index = uriHandlers.findIndex((entry) => entry.id === id);
    if (index >= 0) uriHandlers.splice(index, 1);
  });
}

async function __novaHandleUri(params) {
  const raw = params && typeof params === 'object' ? params : {};
  const value = String(raw.uri == null ? '' : raw.uri);
  if (!value) return { handled: false };
  const uri = Uri.parse(value);
  let handled = false;
  for (const entry of [...uriHandlers]) {
    try {
      await Promise.resolve(entry.handler.handleUri(uri));
      handled = true;
    } catch (error) {
      warnOnce(`uri.handle:${entry.id}`, `URI handler failed: ${error && error.message ? error.message : String(error)}`);
    }
  }
  return { handled };
}

const window = {
  get activeTextEditor() {
    return editorHost.activeEditor();
  },
  get visibleTextEditors() {
    return editorHost.visibleEditors();
  },
  get activeTerminal() {
    return activeTerminalState && !activeTerminalState._state.disposed ? activeTerminalState : undefined;
  },
  get terminals() {
    return [...terminalInstances.values()].filter((terminal) => !terminal._state.disposed);
  },
  get activeNotebookEditor() {
    return activeNotebookEditorState && !activeNotebookEditorState._disposed ? activeNotebookEditorState : undefined;
  },
  get visibleNotebookEditors() {
    return visibleNotebookEditorsList();
  },
  get state() {
    return windowState;
  },
  get activeColorTheme() {
    return activeColorThemeState;
  },
  onDidChangeActiveColorTheme: activeColorThemeEmitter.event,
  get tabGroups() {
    return {
      get all() {
        return [];
      },
      get activeTabGroup() {
        return { viewColumn: ViewColumn.One, isActive: true, tabs: [], activeTab: undefined };
      },
      onDidChangeTabs: tabsEmitter.event,
      onDidChangeTabGroups: tabGroupsEmitter.event,
      async close() {
        return true;
      },
    };
  },
  onDidChangeActiveTextEditor: onDidChangeActiveTextEditorEmitter.event,
  onDidChangeVisibleTextEditors: onDidChangeVisibleTextEditorsEmitter.event,
  onDidChangeTextEditorSelection: onDidChangeTextEditorSelectionEmitter.event,
  onDidChangeTextEditorVisibleRanges: onDidChangeTextEditorVisibleRangesEmitter.event,
  onDidChangeTextEditorOptions: onDidChangeTextEditorOptionsEmitter.event,
  onDidChangeTextEditorViewColumn: onDidChangeTextEditorViewColumnEmitter.event,
  onDidChangeWindowState: onDidChangeWindowStateEmitter.event,
  onDidOpenTerminal: onDidOpenTerminalEmitter.event,
  onDidCloseTerminal: onDidCloseTerminalEmitter.event,
  onDidChangeActiveTerminal: onDidChangeActiveTerminalEmitter.event,
  onDidChangeTerminalState: onDidChangeTerminalStateEmitter.event,
  onDidStartTerminalShellExecution: onDidStartTerminalShellExecutionEmitter.event,
  onDidEndTerminalShellExecution: onDidEndTerminalShellExecutionEmitter.event,
  onDidChangeTerminalShellIntegration: onDidChangeTerminalShellIntegrationEmitter.event,
  onDidWriteTerminalData: onDidWriteTerminalDataEmitter.event,
  onDidExecuteTerminalCommand: onDidExecuteTerminalCommandEmitter.event,
  onDidChangeActiveNotebookEditor: onDidChangeActiveNotebookEditorEmitter.event,
  onDidChangeNotebookEditorSelection: onDidChangeNotebookEditorSelectionEmitter.event,
  onDidChangeNotebookEditorVisibleRanges: onDidChangeNotebookEditorVisibleRangesEmitter.event,
  onDidChangeVisibleNotebookEditors: onDidChangeVisibleNotebookEditorsEmitter.event,
  showInformationMessage(message, optionsOrFirstItem, ...restItems) {
    return showMessage('info', message, optionsOrFirstItem, ...restItems);
  },
  showWarningMessage(message, optionsOrFirstItem, ...restItems) {
    return showMessage('warning', message, optionsOrFirstItem, ...restItems);
  },
  showErrorMessage(message, optionsOrFirstItem, ...restItems) {
    return showMessage('error', message, optionsOrFirstItem, ...restItems);
  },
  async showQuickPick(itemsOrThenable, options, token) {
    return editorHost.showQuickPick(itemsOrThenable, options, token);
  },
  async showWorkspaceFolderPick(options, token) {
    if (token && token.isCancellationRequested) return undefined;
    const folders = workspaceFolders();
    if (!folders || folders.length === 0) return undefined;
    if (folders.length === 1) return folders[0];
    const opts = options && typeof options === 'object' ? options : {};
    const picked = await editorHost.showQuickPick(
      folders.map((folder) => ({
        label: folder.name,
        description: folder.uri.fsPath,
        folder,
      })),
      {
        title: 'Select Workspace Folder',
        placeHolder: opts.placeHolder === undefined ? '' : String(opts.placeHolder),
        ignoreFocusOut: !!opts.ignoreFocusOut,
      },
      token,
    );
    return picked && picked.folder ? picked.folder : undefined;
  },
  async showInputBox(options, token) {
    return editorHost.showInputBox(options, token);
  },
  async showOpenDialog(options, token) {
    return editorHost.showOpenDialog(options, token);
  },
  async showSaveDialog(options, token) {
    return editorHost.showSaveDialog(options, token);
  },
  async showTextDocument(documentOrUri, options) {
    return editorHost.showTextDocument(documentOrUri, options);
  },
  async showNotebookDocument(documentOrUri, options) {
    let document = documentOrUri;
    if (documentOrUri instanceof Uri) {
      document = await workspace.openNotebookDocument(documentOrUri);
    } else if (typeof documentOrUri === 'string') {
      document = await workspace.openNotebookDocument(Uri.parse(documentOrUri));
    }
    if (!document || !document.uri) return undefined;
    const record = [...notebookDocuments.values()].find((item) => item.document === document || (item.document && item.document.uri && item.document.uri.toString() === document.uri.toString()));
    if (!record) return undefined;
    const editor = notebookEditorForDocument(record.document);
    editor.viewColumn = options && typeof options.viewColumn === 'number' ? options.viewColumn : editor.viewColumn || ViewColumn.One;
    if (activeNotebookEditorState !== editor) {
      activeNotebookEditorState = editor;
      onDidChangeActiveNotebookEditorEmitter.fire(editor);
    }
    onDidChangeVisibleNotebookEditorsEmitter.fire(visibleNotebookEditorsList());
    return editor;
  },
  showStatusBarMessage,
  setStatusBarMessage: showStatusBarMessage,
  createStatusBarItem,
  createOutputChannel,
  createTerminal(optionsOrName) {
    return createTerminalImpl(optionsOrName);
  },
  createWebviewPanel(viewType, title, showOptions, options) {
    return createWebviewPanel(viewType, title, showOptions, options);
  },
  registerWebviewViewProvider(viewId, provider, options) {
    return registerWebviewViewProviderImpl(viewId, provider, options);
  },
  registerWebviewPanelSerializer(viewType, serializer) {
    return registerWebviewPanelSerializerImpl(viewType, serializer);
  },
  registerCustomEditorProvider(viewType, provider, options) {
    return registerCustomEditorProviderImpl(viewType, provider, options);
  },
  registerTreeDataProvider(viewId, provider) {
    return registerTreeProvider(viewId, provider, { title: String(viewId || '') });
  },
  createTreeView(viewId, options) {
    return createTreeViewImpl(viewId, options);
  },
  createQuickPick: createQuickPickStub,
  createInputBox: createInputBoxStub,
  withProgress,
  createTextEditorDecorationType(options) {
    return editorHost.createTextEditorDecorationType(options);
  },
  setDecorations(typeOrKey, ranges) {
    editorHost.setDecorations(typeOrKey, ranges);
  },
  registerTerminalProfileProvider(providerId, provider) {
    return registerTerminalProfileProviderImpl(providerId, provider);
  },
  registerUriHandler(handler) {
    return registerUriHandlerImpl(handler);
  },
  registerExternalUriOpener() {
    return noopDisposable();
  },
  registerFileDecorationProvider(provider) {
    if (!provider || typeof provider !== 'object') throw new TypeError('File decoration provider must be an object');
    const id = `fd${nextFileDecorationProvider++}`;
    fileDecorationProviders.set(id, { id, provider });
    return new Disposable(() => {
      fileDecorationProviders.delete(id);
    });
  },
  registerTerminalLinkProvider(provider) {
    if (!provider || typeof provider !== 'object') throw new TypeError('Terminal link provider must be an object');
    const id = `tl${nextTerminalLinkProvider++}`;
    terminalLinkProviders.set(id, { id, provider });
    return new Disposable(() => {
      terminalLinkProviders.delete(id);
    });
  },
  withScmProgress(task) {
    const progress = { report() {} };
    return Promise.resolve().then(() => task(progress));
  },
  async requestTimeline() {
    return undefined;
  },
};

const commands = {
  registerCommand(command, callback, thisArg) {
    if (typeof command !== 'string' || !command) throw new TypeError('registerCommand expects a non-empty command id');
    if (typeof callback !== 'function') throw new TypeError('registerCommand expects a callback function');
    host.commands.set(command, { callback, thisArg });
    return new Disposable(() => {
      const entry = host.commands.get(command);
      if (entry && entry.callback === callback) host.commands.delete(command);
    });
  },
  registerTextEditorCommand(command, callback, thisArg) {
    if (typeof callback !== 'function') throw new TypeError('registerTextEditorCommand expects a callback function');
    return commands.registerCommand(
      command,
      (textEditor, edit, ...args) => callback.call(thisArg, textEditor, edit, ...args),
      thisArg,
    );
  },
  async executeCommand(command, ...args) {
    const builtin = await runBuiltinCommand(command, args);
    if (builtin && builtin.handled) return builtin.value;
    const entry = host.commands.get(command);
    if (!entry) {
      warnOnce(`command:${command}`, `Command '${command}' is not registered in this extension host; returning undefined`);
      return undefined;
    }
    return await Promise.resolve(entry.callback.apply(entry.thisArg, args));
  },
  async getCommands() {
    return [...host.commands.keys()];
  },
  registerDiffInformationCommand(command, callback, thisArg) {
    return commands.registerCommand(command, callback, thisArg);
  },
};

function currentExtensionDescriptor() {
  return {
    id: host.state.extensionId,
    extensionPath: host.state.extensionPath,
    extensionUri: host.state.extensionUri || Uri.file(host.state.extensionPath || '.'),
    get isActive() {
      return host.state.isActive === true;
    },
    manifest: host.state.manifest || {},
    get exports() {
      return host.state.extensionExports;
    },
    async activate() {
      return host.state.extensionExports;
    },
    extensionKind: ExtensionKind.UI,
  };
}

let descriptorCache = null;
let descriptorId = '';
const extensions = {
  getExtension(id) {
    const wanted = String(id || '').toLowerCase();
    if (!wanted || wanted !== String(host.state.extensionId || '').toLowerCase()) return undefined;
    if (!descriptorCache || descriptorId !== wanted) {
      descriptorCache = currentExtensionDescriptor();
      descriptorId = wanted;
    }
    return descriptorCache;
  },
  get all() {
    const descriptor = extensions.getExtension(host.state.extensionId);
    return descriptor ? [descriptor] : [];
  },
  onDidChange: onDidChangeExtensionsEmitter.event,
};

function hashString(value) {
  let hash = 2166136261;
  for (let i = 0; i < value.length; i++) {
    hash ^= value.charCodeAt(i);
    hash = Math.imul(hash, 16777619);
  }
  return (hash >>> 0).toString(16).padStart(8, '0');
}

let envLogLevelState = 3;
const env = {
  appName: 'Nova',
  appRoot: process.env.NOVA_APP_ROOT || '',
  language: 'en',
  uriScheme: 'nova',
  machineId: hashString(host.state.extensionId || 'nova'),
  sessionId: `${process.pid}-${Date.now()}`,
  get isTelemetryEnabled() {
    return false;
  },
  get isAppPortable() {
    return host.state.isPortable === true || process.env.NOVA_PORTABLE === '1';
  },
  get isNewAppInstall() {
    return host.state.isNewAppInstall === true;
  },
  get logLevel() {
    return envLogLevelState;
  },
  onDidChangeLogLevel: onDidChangeLogLevelEmitter.event,
  onDidChangeShell: onDidChangeShellEmitter.event,
  onDidChangeTelemetryEnabled: onDidChangeTelemetryEnabledEmitter.event,
  createTelemetryLogger(sender, options) {
    const emitter = new EventEmitter();
    const logger = {
      onDidChangeEnableStates: emitter.event,
      isUsageEnabled: false,
      isErrorsEnabled: false,
      logUsage() {},
      logError() {},
      dispose() {
        emitter.dispose();
        void sender;
        void options;
      },
    };
    return logger;
  },
  get appHost() {
    return 'desktop';
  },
  get remoteName() {
    return typeof host.state.remoteName === 'string' && host.state.remoteName ? host.state.remoteName : undefined;
  },
  get remoteAuthority() {
    return typeof host.state.remoteAuthority === 'string' ? host.state.remoteAuthority : undefined;
  },
  get shell() {
    return process.env.ComSpec || process.env.SHELL || '';
  },
  uiKind: UIKind.Desktop,
  async openExternal(uri) {
    if (!host.transport) return false;
    const target = uri instanceof Uri ? uri.toString() : String(uri == null ? '' : uri);
    const result = await host.transport.request('env.openExternal', { uri: target });
    return result === true || (result && result.opened === true);
  },
  get clipboard() {
    return {
      async readText() {
        const result = await host.transport.request('env.clipboardRead', {});
        return result && typeof result.text === 'string' ? result.text : '';
      },
      async writeText(value) {
        await host.transport.request('env.clipboardWrite', { text: String(value == null ? '' : value) });
      },
    };
  },
  async asExternalUri(uri) {
    return uri;
  },
  async appendLog() {},
};

const configuredLanguageIds = new Set();

const languages = {
  createDiagnosticCollection,
  match(selector, document) {
    if (!selector) return 0;
    if (typeof selector === 'string') {
      const language = document && document.languageId ? document.languageId : '';
      return selector === '*' || selector === language ? 10 : 0;
    }
    if (Array.isArray(selector)) {
      let score = 0;
      for (const item of selector) score = Math.max(score, languages.match(item, document));
      return score;
    }
    return 10;
  },
  getLanguages() {
    const fromHost = Array.isArray(host.state.languages)
      ? host.state.languages.filter((item) => typeof item === 'string' && item.trim())
      : [];
    const ids = new Set(fromHost);
    for (const id of configuredLanguageIds) ids.add(id);
    for (const id of Object.values(languageIdByExtension)) ids.add(id);
    ids.add('plaintext');
    return [...ids].map((id) => ({ id, aliases: [id], extensions: [], filenames: [], configuration: undefined }));
  },
  setLanguageConfiguration(languageId, configuration) {
    const id = String(languageId == null ? '' : languageId);
    if (!id) return noopDisposable();
    configuredLanguageIds.add(id);
    return new Disposable(() => {
      configuredLanguageIds.delete(id);
    });
  },
  onDidChangeDiagnostics: onDidChangeDiagnosticsEmitter.event,
  getDiagnostics(resource) {
    return editorHost.getDiagnostics(resource);
  },
  registerCompletionItemProvider(selector, provider, ...triggerCharacters) {
    return editorHost.registerProvider('completion', selector, provider, { triggerCharacters });
  },
  registerHoverProvider(selector, provider) {
    return editorHost.registerProvider('hover', selector, provider);
  },
  registerDefinitionProvider(selector, provider) {
    return editorHost.registerProvider('definition', selector, provider);
  },
  registerDeclarationProvider(selector, provider) {
    return editorHost.registerProvider('declaration', selector, provider);
  },
  registerImplementationProvider(selector, provider) {
    return editorHost.registerProvider('implementation', selector, provider);
  },
  registerTypeDefinitionProvider(selector, provider) {
    return editorHost.registerProvider('typeDefinition', selector, provider);
  },
  registerReferencesProvider(selector, provider) {
    return editorHost.registerProvider('references', selector, provider);
  },
  registerReferenceProvider(selector, provider) {
    return editorHost.registerProvider('references', selector, provider);
  },
  registerInlineCompletionItemProvider(selector, provider) {
    return editorHost.registerProvider('inlineCompletion', selector, provider);
  },
  registerDocumentHighlightProvider(selector, provider) {
    return editorHost.registerProvider('documentHighlight', selector, provider);
  },
  registerDocumentSymbolProvider(selector, provider) {
    return editorHost.registerProvider('documentSymbol', selector, provider);
  },
  registerWorkspaceSymbolProvider(provider) {
    return editorHost.registerProvider('workspaceSymbol', '*', provider);
  },
  registerCodeActionsProvider(selector, provider, metadata) {
    return editorHost.registerProvider('codeAction', selector, provider, metadata || {});
  },
  registerCodeLensProvider(selector, provider) {
    return editorHost.registerProvider('codeLens', selector, provider);
  },
  registerDocumentLinkProvider(selector, provider) {
    return editorHost.registerProvider('documentLink', selector, provider);
  },
  registerDocumentFormattingEditProvider(selector, provider) {
    return editorHost.registerProvider('formatting', selector, provider);
  },
  registerDocumentRangeFormattingEditProvider(selector, provider) {
    return editorHost.registerProvider('rangeFormatting', selector, provider);
  },
  registerOnTypeFormattingEditProvider(selector, provider, firstTriggerCharacter, ...moreTriggerCharacters) {
    const triggers = firstTriggerCharacter === undefined ? [] : [firstTriggerCharacter, ...moreTriggerCharacters];
    return editorHost.registerProvider('onTypeFormatting', selector, provider, { triggerCharacters: triggers });
  },
  registerSignatureHelpProvider(selector, provider, ...triggerCharacters) {
    return editorHost.registerProvider('signatureHelp', selector, provider, { triggerCharacters });
  },
  registerDocumentSemanticTokensProvider(selector, provider, legend) {
    return editorHost.registerProvider('semanticTokens', selector, provider, { legend });
  },
  registerDocumentRangeSemanticTokensProvider(selector, provider, legend) {
    return editorHost.registerProvider('semanticTokensRange', selector, provider, { legend });
  },
  registerRenameProvider(selector, provider) {
    return editorHost.registerProvider('rename', selector, provider);
  },
  registerCallHierarchyProvider(selector, provider) {
    return editorHost.registerProvider('callHierarchy', selector, provider);
  },
  registerTypeHierarchyProvider(selector, provider) {
    return editorHost.registerProvider('typeHierarchy', selector, provider);
  },
  registerFoldingRangeProvider(selector, provider) {
    return editorHost.registerProvider('foldingRange', selector, provider);
  },
  registerSelectionRangeProvider(selector, provider) {
    return editorHost.registerProvider('selectionRange', selector, provider);
  },
  registerLinkedEditingRangeProvider(selector, provider) {
    return editorHost.registerProvider('linkedEditingRange', selector, provider);
  },
  registerDocumentDropEditProvider(selector, provider, metadata) {
    return editorHost.registerProvider('documentDropEdit', selector, provider, metadata || {});
  },
  registerDocumentPasteEditProvider(selector, provider, metadata) {
    return editorHost.registerProvider('documentPasteEdit', selector, provider, metadata || {});
  },
  registerInlayHintsProvider(selector, provider) {
    return editorHost.registerProvider('inlayHint', selector, provider);
  },
  registerEvaluatableExpressionProvider(selector, provider) {
    return editorHost.registerProvider('evaluatableExpression', selector, provider);
  },
  registerInlineValuesProvider(selector, provider) {
    return editorHost.registerProvider('inlineValues', selector, provider);
  },
  registerDocumentColorProvider(selector, provider) {
    return editorHost.registerProvider('documentColor', selector, provider);
  },
  createLanguageStatusItem(id, selector) {
    const item = {
      id: String(id == null ? '' : id),
      name: undefined,
      selector,
      severity: LanguageStatusSeverity.Information,
      text: '',
      detail: '',
      busy: false,
      command: undefined,
      accessibilityInformation: undefined,
      dispose() {},
    };
    return item;
  },
  setTextDocumentLanguage: async (document) => document,
};

const debugConfigProviders = new Map();
const debugSessions = new Map();
let activeDebugSessionState;
let activeDebugStackItemState;
const onDidStartDebugSessionEmitter = new EventEmitter();
const onDidTerminateDebugSessionEmitter = new EventEmitter();
const onDidChangeActiveDebugSessionEmitter = new EventEmitter();
const onDidReceiveDebugSessionCustomEventEmitter = new EventEmitter();
let nextDebugProvider = 1;
const debugDescriptorFactories = new Map();
let nextDebugDescriptorFactory = 1;
const debugTrackerFactories = new Map();
let nextDebugTrackerFactory = 1;
const pendingInlineAdapters = new Map();
const inlineAdaptersBySession = new Map();
const debugTrackersBySession = new Map();
let nextInlineAdapterId = 1;

class DebugAdapterExecutable {
  constructor(command, args, options) {
    this.command = String(command == null ? '' : command);
    this.args = Array.isArray(args) ? args.map((arg) => String(arg == null ? '' : arg)) : [];
    this.options = options && typeof options === 'object' ? options : {};
  }
}

class DebugAdapterServer {
  constructor(port, host) {
    this.port = Number(port) || 0;
    this.host = host === undefined ? undefined : String(host);
  }
}

class DebugAdapterInlineImplementation {
  constructor(implementation) {
    if (!implementation || typeof implementation.handleMessage !== 'function') {
      throw new TypeError('DebugAdapterInlineImplementation expects an object implementing handleMessage');
    }
    this.implementation = implementation;
    this._novaInlineId = `ia${nextInlineAdapterId++}`;
  }
}

function notifyDebugHost(method, params) {
  const transport = getTransport();
  if (!transport) return;
  try {
    transport.notify(method, params);
  } catch (_) {
    // ignore notification failures during shutdown
  }
}

function debugSessionFake(session) {
  if (session) return session;
  return {
    id: '0',
    type: '',
    name: '',
    configuration: {},
    workspaceFolder: workspaceFolders() && workspaceFolders()[0],
    customRequest() {
      return Promise.reject(new Error('Debug session custom requests are not supported by Nova'));
    },
    getDebugProtocolBreakpoint() {
      return Promise.resolve(undefined);
    },
  };
}

function attachInlineAdapter(session, implementation) {
  const sendToHost = (message) => {
    if (!message || typeof message !== 'object') return;
    notifyDebugHost('debug/adapterReply', { sessionId: Number(session.id) || session.id, message });
    const trackers = debugTrackersBySession.get(session.id);
    if (trackers) {
      for (const tracker of trackers) {
        try {
          if (typeof tracker.onDidSendMessage === 'function') tracker.onDidSendMessage(message);
        } catch (_) {
          // tracker errors must not break debugging
        }
      }
    }
  };
  let sendListener = null;
  if (typeof implementation.onDidSendMessage === 'function') {
    try {
      sendListener = implementation.onDidSendMessage((message) => sendToHost(message));
    } catch (_) {
      sendListener = null;
    }
  }
  try {
    if (typeof implementation.sendMessage !== 'function') {
      implementation.sendMessage = sendToHost;
    }
  } catch (_) {
    // Some inline implementations expose a read-only sendMessage; handleMessage still receives traffic.
  }
  if (typeof implementation._sendMessage !== 'function') {
    try {
      implementation._sendMessage = sendToHost;
    } catch (_) {
      // ignore
    }
  }
  const originalDispose = typeof implementation.dispose === 'function' ? implementation.dispose : null;
  inlineAdaptersBySession.set(session.id, {
    implementation,
    dispose() {
      if (sendListener && typeof sendListener.dispose === 'function') {
        try {
          sendListener.dispose();
        } catch (_) {
          // ignore
        }
      }
      if (originalDispose) {
        try {
          originalDispose.call(implementation);
        } catch (_) {
          // ignore
        }
      }
    },
  });
}

function attachDebugTrackers(session) {
  if (debugTrackersBySession.has(session.id)) return;
  const trackers = [];
  for (const entry of debugTrackerFactories.values()) {
    if (entry.debugType.toLowerCase() !== String(session.type || '').toLowerCase()) continue;
    try {
      const tracker = entry.factory.createDebugAdapterTracker(session);
      if (!tracker || typeof tracker !== 'object') continue;
      trackers.push(tracker);
      if (typeof tracker.onWillStartSession === 'function') tracker.onWillStartSession();
    } catch (error) {
      warnOnce(
        `debug.tracker:${entry.id}`,
        `Debug adapter tracker factory failed: ${error && error.message ? error.message : String(error)}`,
      );
    }
  }
  if (trackers.length > 0) debugTrackersBySession.set(session.id, trackers);
}

async function __novaResolveDebugAdapter(params) {
  const entry = debugDescriptorFactories.get(String((params && params.factoryId) || ''));
  if (!entry || entry.disposed) return { descriptor: null };
  const config = params && params.config && typeof params.config === 'object' ? { ...params.config } : {};
  const debugType = String((params && params.debugType) || entry.debugType || config.type || '');
  const session = debugSessionFake({
    id: '0',
    type: debugType,
    name: String(config.name || ''),
    configuration: config,
    workspaceFolder: workspaceFolders() && workspaceFolders()[0],
    customRequest() {
      return Promise.reject(new Error('Debug session custom requests are not supported by Nova'));
    },
    getDebugProtocolBreakpoint() {
      return Promise.resolve(undefined);
    },
  });
  const executable = new DebugAdapterExecutable('', [], {});
  const tokenSource = new CancellationTokenSource();
  try {
    const descriptor = await Promise.resolve(
      entry.factory.createDebugAdapterDescriptor(session, executable),
    );
    if (!descriptor) return { descriptor: null };
    if (descriptor instanceof DebugAdapterExecutable) {
      return {
        descriptor: {
          type: 'executable',
          command: descriptor.command,
          args: descriptor.args,
          env: descriptor.options && descriptor.options.env ? descriptor.options.env : {},
        },
      };
    }
    if (descriptor instanceof DebugAdapterServer) {
      return {
        descriptor: {
          type: 'server',
          port: descriptor.port,
          host: descriptor.host || '127.0.0.1',
        },
      };
    }
    if (descriptor instanceof DebugAdapterNamedPipeServer) {
      return { descriptor: { type: 'namedPipe', path: descriptor.path } };
    }
    if (descriptor instanceof DebugAdapterInlineImplementation) {
      const list = pendingInlineAdapters.get(debugType) || [];
      list.push(descriptor.implementation);
      pendingInlineAdapters.set(debugType, list);
      return { descriptor: { type: 'inline', inlineId: descriptor._novaInlineId } };
    }
    if (descriptor && typeof descriptor === 'object') {
      if (typeof descriptor.command === 'string') {
        return {
          descriptor: {
            type: 'executable',
            command: descriptor.command,
            args: Array.isArray(descriptor.args) ? descriptor.args : [],
            env: descriptor.options && descriptor.options.env ? descriptor.options.env : {},
          },
        };
      }
      if (typeof descriptor.port === 'number') {
        return { descriptor: { type: 'server', port: descriptor.port, host: descriptor.host || '127.0.0.1' } };
      }
      if (typeof descriptor.path === 'string' && descriptor.path.trim()) {
        return { descriptor: { type: 'namedPipe', path: descriptor.path } };
      }
      if (descriptor.implementation && typeof descriptor.implementation.handleMessage === 'function') {
        const list = pendingInlineAdapters.get(debugType) || [];
        list.push(descriptor.implementation);
        pendingInlineAdapters.set(debugType, list);
        return { descriptor: { type: 'inline' } };
      }
    }
    return { descriptor: null };
  } catch (error) {
    warnOnce(
      `debug.descriptor:${entry.id}`,
      `Debug adapter descriptor factory failed: ${error && error.message ? error.message : String(error)}`,
    );
    return { descriptor: null };
  } finally {
    tokenSource.cancel();
    tokenSource.dispose();
  }
}

function __novaAdapterMessage(params) {
  const raw = params && typeof params === 'object' ? params : {};
  const sessionId = String(raw.sessionId === undefined ? '' : raw.sessionId);
  const message = raw.message;
  if (!sessionId || !message || typeof message !== 'object') return;
  const trackers = debugTrackersBySession.get(sessionId);
  if (trackers) {
    for (const tracker of trackers) {
      try {
        if (typeof tracker.onWillReceiveMessage === 'function') tracker.onWillReceiveMessage(message);
      } catch (_) {
        // ignore tracker errors
      }
    }
  }
  const attached = inlineAdaptersBySession.get(sessionId);
  if (!attached) {
    notifyDebugHost('debug/adapterReply', {
      sessionId: Number(raw.sessionId) || raw.sessionId,
      error: 'No inline debug adapter is attached to this session',
    });
    return;
  }
  const implementation = attached.implementation;
  try {
    const result = implementation.handleMessage(message);
    if (result && typeof result.then === 'function') {
      result.catch((error) => {
        notifyDebugHost('debug/adapterReply', {
          sessionId: Number(raw.sessionId) || raw.sessionId,
          error: error && error.message ? error.message : String(error),
        });
        const trackers2 = debugTrackersBySession.get(sessionId);
        if (trackers2) {
          for (const tracker of trackers2) {
            try {
              if (typeof tracker.onError === 'function') tracker.onError(error);
            } catch (_) {
              // ignore
            }
          }
        }
      });
    }
  } catch (error) {
    notifyDebugHost('debug/adapterReply', {
      sessionId: Number(raw.sessionId) || raw.sessionId,
      error: error && error.message ? error.message : String(error),
    });
    const trackers2 = debugTrackersBySession.get(sessionId);
    if (trackers2) {
      for (const tracker of trackers2) {
        try {
          if (typeof tracker.onError === 'function') tracker.onError(error);
        } catch (_) {
          // ignore
        }
      }
    }
  }
}

function __novaDebugEvent(params) {
  const event = params && typeof params === 'object' ? params : {};
  const raw = event.session && typeof event.session === 'object' ? event.session : null;
  let session;
  if (raw) {
    const id = String(raw.id === undefined ? '' : raw.id);
    session = debugSessions.get(id);
    if (!session) {
      const configuration = raw.configuration && typeof raw.configuration === 'object' ? raw.configuration : {};
      session = {
        id,
        type: String(raw.type || configuration.type || ''),
        name: String(raw.name || configuration.name || ''),
        configuration,
        workspaceFolder: workspaceFolders() && workspaceFolders().length > 0 ? workspaceFolders()[0] : undefined,
        customRequest() {
          return Promise.reject(new Error('Debug session custom requests are not supported by Nova'));
        },
        getDebugProtocolBreakpoint() {
          return Promise.resolve(undefined);
        },
      };
      debugSessions.set(id, session);
    }
  }
  switch (event.event) {
    case 'started':
      if (session) {
        const typeKey = String(session.type || '');
        const pendingInline =
          pendingInlineAdapters.get(typeKey) ||
          [...pendingInlineAdapters.entries()].find(([key]) => key.toLowerCase() === typeKey.toLowerCase())?.[1];
        if (pendingInline && pendingInline.length > 0) {
          const implementation = pendingInline.shift();
          attachInlineAdapter(session, implementation);
        }
        attachDebugTrackers(session);
        onDidStartDebugSessionEmitter.fire(session);
      }
      break;
    case 'terminated':
      if (session) {
        const trackers = debugTrackersBySession.get(session.id);
        if (trackers) {
          debugTrackersBySession.delete(session.id);
          for (const tracker of trackers) {
            try {
              if (typeof tracker.onWillStopSession === 'function') tracker.onWillStopSession();
              if (typeof tracker.onExit === 'function') tracker.onExit(event.exitCode, event.signal);
            } catch (_) {
              // ignore tracker errors
            }
          }
        }
        const attached = inlineAdaptersBySession.get(session.id);
        if (attached) {
          inlineAdaptersBySession.delete(session.id);
          if (typeof attached.dispose === 'function') attached.dispose();
        }
        debugSessions.delete(session.id);
        onDidTerminateDebugSessionEmitter.fire(session);
        if (activeDebugSessionState && activeDebugSessionState.id === session.id) {
          activeDebugSessionState = undefined;
          onDidChangeActiveDebugSessionEmitter.fire(undefined);
        }
      }
      break;
    case 'active': {
      const next = session || undefined;
      const previousId = activeDebugSessionState ? activeDebugSessionState.id : undefined;
      const nextId = next ? next.id : undefined;
      if (previousId !== nextId) {
        activeDebugSessionState = next;
        onDidChangeActiveDebugSessionEmitter.fire(next);
      }
      break;
    }
    default:
      break;
  }
}

function serializeDebugConfigForHost(config) {
  if (typeof config === 'string') return { name: config };
  const c = config && typeof config === 'object' ? config : {};
  const out = {
    name: String(c.name == null ? '' : c.name),
    type: String(c.type == null ? '' : c.type),
    request: c.request === 'attach' ? 'attach' : 'launch',
  };
  const copyString = (key) => {
    if (typeof c[key] === 'string' && c[key].trim()) out[key] = c[key];
  };
  copyString('program');
  copyString('module');
  copyString('console');
  copyString('preLaunchTask');
  copyString('framework');
  copyString('mode');
  if (Array.isArray(c.args)) out.args = c.args.map((arg) => String(arg == null ? '' : arg)).slice(0, 256);
  let cwd = '';
  if (typeof c.cwd === 'string') cwd = c.cwd;
  else if (c.cwd && typeof c.cwd === 'object' && typeof c.cwd.fsPath === 'string') cwd = c.cwd.fsPath;
  if (cwd.trim()) out.cwd = cwd;
  if (c.env && typeof c.env === 'object') {
    const env = {};
    let count = 0;
    for (const key of Object.keys(c.env)) {
      if (count >= 64) break;
      const value = c.env[key];
      if (value === null || value === undefined) continue;
      env[String(key).slice(0, 128)] = String(value).slice(0, 4096);
      count++;
    }
    out.env = env;
  }
  if (c.stopOnEntry !== undefined) out.stopOnEntry = !!c.stopOnEntry;
  if (c.processId !== undefined) out.processId = Number(c.processId) || undefined;
  if (c.privileged !== undefined) out.privileged = !!c.privileged;
  for (const key of Object.keys(c)) {
    if (Object.prototype.hasOwnProperty.call(out, key)) continue;
    const value = c[key];
    if (value === undefined || typeof value === 'function' || typeof value === 'symbol') continue;
    if (typeof value === 'string' || typeof value === 'number' || typeof value === 'boolean') {
      out[key] = value;
    }
  }
  return out;
}

async function __novaResolveDebugConfiguration(params) {
  const entry = debugConfigProviders.get(String((params && params.providerId) || ''));
  if (!entry || entry.disposed) return { resolve: false };
  const source = params && params.config && typeof params.config === 'object' ? { ...params.config } : {};
  const folders = workspaceFolders();
  const folder = folders && folders.length > 0 ? folders[0] : undefined;
  const tokenSource = new CancellationTokenSource();
  try {
    let config = source;
    if (typeof entry.provider.resolveDebugConfiguration === 'function') {
      config = await Promise.resolve(
        entry.provider.resolveDebugConfiguration(folder, config, tokenSource.token),
      );
      if (config === undefined || config === null) return { resolve: false };
    }
    if (typeof entry.provider.resolveDebugConfigurationWithSubstitutedVariables === 'function') {
      config = await Promise.resolve(
        entry.provider.resolveDebugConfigurationWithSubstitutedVariables(folder, config, tokenSource.token),
      );
      if (config === undefined || config === null) return { resolve: false };
    }
    return { resolve: true, config: config && typeof config === 'object' ? config : source };
  } catch (error) {
    warnOnce(
      `debug.resolve:${entry.id}`,
      `Debug configuration provider failed: ${error && error.message ? error.message : String(error)}`,
    );
    return { resolve: false };
  } finally {
    tokenSource.cancel();
    tokenSource.dispose();
  }
}

const debug = {
  get activeDebugSession() {
    return activeDebugSessionState;
  },
  get activeDebugConsole() {
    return { append() {}, appendLine() {} };
  },
  get breakpoints() {
    return [];
  },
  get activeStackItem() {
    return activeDebugStackItemState;
  },
  onDidChangeBreakpoints: new EventEmitter().event,
  onDidChangeActiveStackItem: onDidChangeActiveStackItemEmitter.event,
  onDidStartDebugSession: onDidStartDebugSessionEmitter.event,
  onDidTerminateDebugSession: onDidTerminateDebugSessionEmitter.event,
  onDidChangeActiveDebugSession: onDidChangeActiveDebugSessionEmitter.event,
  onDidReceiveDebugSessionCustomEvent: onDidReceiveDebugSessionCustomEventEmitter.event,
  registerDebugConfigurationProvider(debugType, provider) {
    const type = String(debugType == null ? '' : debugType).trim();
    if (!type) throw new TypeError('registerDebugConfigurationProvider expects a debug type');
    if (!provider || typeof provider !== 'object') {
      throw new TypeError('Debug configuration provider must be an object');
    }
    if (debugConfigProviders.size >= 32) {
      warnOnce('debug.provider.limit', 'Debug configuration provider limit reached; provider was not registered');
      return noopDisposable();
    }
    const id = `dp${nextDebugProvider++}`;
    const entry = { id, debugType: type, provider, disposed: false };
    debugConfigProviders.set(id, entry);
    const transport = getTransport();
    if (transport) {
      try {
        transport.notify('debug/registerProvider', { id, debugType: type });
      } catch (_) {
        // ignore
      }
    }
    return new Disposable(() => {
      if (entry.disposed) return;
      entry.disposed = true;
      debugConfigProviders.delete(id);
      const transport = getTransport();
      if (transport) {
        try {
          transport.notify('debug/unregisterProvider', { id });
        } catch (_) {
          // ignore
        }
      }
    });
  },
  registerDebugAdapterDescriptorFactory(debugType, factory) {
    const type = String(debugType == null ? '' : debugType).trim();
    if (!type) throw new TypeError('registerDebugAdapterDescriptorFactory expects a debug type');
    if (!factory || typeof factory !== 'object' || typeof factory.createDebugAdapterDescriptor !== 'function') {
      throw new TypeError('Debug adapter descriptor factory must implement createDebugAdapterDescriptor');
    }
    if (debugDescriptorFactories.size >= 64) {
      warnOnce('debug.descriptorFactory.limit', 'Debug adapter descriptor factory limit reached');
      return noopDisposable();
    }
    const id = `df${nextDebugDescriptorFactory++}`;
    const entry = { id, debugType: type, factory, disposed: false };
    debugDescriptorFactories.set(id, entry);
    notifyDebugHost('debug/registerDescriptorFactory', { id, debugType: type });
    return new Disposable(() => {
      if (entry.disposed) return;
      entry.disposed = true;
      debugDescriptorFactories.delete(id);
      notifyDebugHost('debug/unregisterDescriptorFactory', { id });
    });
  },
  registerDebugAdapterTrackerFactory(debugType, factory) {
    const type = String(debugType == null ? '' : debugType).trim();
    if (!type) throw new TypeError('registerDebugAdapterTrackerFactory expects a debug type');
    if (!factory || typeof factory !== 'object' || typeof factory.createDebugAdapterTracker !== 'function') {
      throw new TypeError('Debug adapter tracker factory must implement createDebugAdapterTracker');
    }
    if (debugTrackerFactories.size >= 64) {
      warnOnce('debug.trackerFactory.limit', 'Debug adapter tracker factory limit reached');
      return noopDisposable();
    }
    const id = `tf${nextDebugTrackerFactory++}`;
    const entry = { id, debugType: type, factory, disposed: false };
    debugTrackerFactories.set(id, entry);
    notifyDebugHost('debug/registerTrackerFactory', { id, debugType: type });
    return new Disposable(() => {
      if (entry.disposed) return;
      entry.disposed = true;
      debugTrackerFactories.delete(id);
      notifyDebugHost('debug/unregisterTrackerFactory', { id });
    });
  },
  async startDebugging(_folder, nameOrConfiguration) {
    if (typeof nameOrConfiguration !== 'string' && (!nameOrConfiguration || typeof nameOrConfiguration !== 'object')) {
      return false;
    }
    const config = serializeDebugConfigForHost(nameOrConfiguration);
    if (!String(config.name || '').trim()) return false;
    const transport = getTransport();
    if (!transport) return false;
    try {
      transport.notify('debug/start', { config });
      return true;
    } catch (_) {
      return false;
    }
  },
  async stopDebugging() {
    const transport = getTransport();
    if (!transport) return;
    try {
      transport.notify('debug/stop', {});
    } catch (_) {
      // ignore
    }
  },
  asDebugSourceUri(source, session) {
    const value = source && typeof source === 'object' ? source : {};
    const reference = Number(value.sourceReference) || 0;
    if (reference > 0) {
      const sessionId = session && session.id !== undefined ? String(session.id) : '0';
      return Uri.from({ scheme: 'debug', path: `/${sessionId}/${reference}`, query: value.name ? String(value.name) : '' });
    }
    if (typeof value.path === 'string' && value.path) {
      return Uri.file(value.path);
    }
    return Uri.parse('debug:');
  },
  addBreakpoints() {},
  removeBreakpoints() {},
};

const taskProviders = new Map();
let nextTaskProvider = 1;

function serializeTaskForHost(task) {
  const t = task && typeof task === 'object' ? task : {};
  const execution = t.execution && typeof t.execution === 'object' ? t.execution : {};
  const options =
    execution.options && typeof execution.options === 'object'
      ? execution.options
      : t.options && typeof t.options === 'object'
        ? t.options
        : {};
  let command = typeof execution.command === 'string' ? execution.command : '';
  if (!command && typeof execution.commandLine === 'string') command = execution.commandLine;
  if (!command && typeof t.command === 'string') command = t.command;
  const args = Array.isArray(execution.args)
    ? execution.args.map((arg) => String(arg == null ? '' : arg)).slice(0, 128)
    : Array.isArray(t.args)
      ? t.args.map((arg) => String(arg == null ? '' : arg)).slice(0, 128)
      : [];
  let cwd = '';
  const rawCwd = options.cwd !== undefined ? options.cwd : t.cwd;
  if (typeof rawCwd === 'string') cwd = rawCwd;
  else if (rawCwd && typeof rawCwd === 'object' && typeof rawCwd.fsPath === 'string') cwd = rawCwd.fsPath;
  const env = {};
  const rawEnv = options.env && typeof options.env === 'object' ? options.env : t.env;
  if (rawEnv && typeof rawEnv === 'object') {
    let count = 0;
    for (const key of Object.keys(rawEnv)) {
      if (count >= 64) break;
      const value = rawEnv[key];
      if (value === null || value === undefined) continue;
      env[String(key).slice(0, 128)] = String(value).slice(0, 4096);
      count++;
    }
  }
  let group = '';
  if (typeof t.group === 'string') group = t.group;
  else if (t.group && typeof t.group === 'object') group = String(t.group.id || '');
  const dependsOn = [];
  const rawDepends = t.dependsOn === undefined ? t.definition && t.definition.dependsOn : t.dependsOn;
  if (typeof rawDepends === 'string') dependsOn.push(rawDepends);
  else if (Array.isArray(rawDepends)) {
    for (const item of rawDepends.slice(0, 32)) {
      if (typeof item === 'string') dependsOn.push(item);
      else if (item && typeof item === 'object' && typeof item.name === 'string') dependsOn.push(item.name);
    }
  }
  const problemMatcher =
    typeof t.problemMatcher === 'string'
      ? t.problemMatcher
      : Array.isArray(t.problemMatcher) && typeof t.problemMatcher[0] === 'string'
        ? t.problemMatcher[0]
        : '';
  return {
    name: String(t.name == null ? '' : t.name),
    type: String(t.type || (t.definition && t.definition.type) || ''),
    command,
    args,
    cwd,
    env,
    group,
    problemMatcher,
    dependsOn,
    isBackground: !!t.isBackground,
  };
}

async function __novaProvideTasks() {
  const tasks = [];
  if (taskProviders.size === 0) return { tasks };
  const source = new CancellationTokenSource();
  try {
    for (const entry of taskProviders.values()) {
      if (tasks.length >= 200) break;
      try {
        const provided = await Promise.resolve(entry.provider.provideTasks(source.token));
        if (!Array.isArray(provided)) continue;
        for (const task of provided) {
          if (tasks.length >= 200) break;
          const serialized = serializeTaskForHost(task);
          if (serialized.name.trim() && serialized.command.trim()) tasks.push(serialized);
        }
      } catch (error) {
        warnOnce(
          `tasks.provide:${entry.id}`,
          `Task provider failed: ${error && error.message ? error.message : String(error)}`,
        );
      }
    }
  } finally {
    source.cancel();
    source.dispose();
  }
  return { tasks };
}

const tasks = {
  get taskExecutions() {
    return [];
  },
  registerTaskProvider(type, provider) {
    if (!provider || typeof provider !== 'object' || typeof provider.provideTasks !== 'function') {
      throw new TypeError('Task provider must implement provideTasks');
    }
    if (taskProviders.size >= 32) {
      warnOnce('tasks.provider.limit', 'Task provider limit reached; provider was not registered');
      return noopDisposable();
    }
    const id = `tp${nextTaskProvider++}`;
    taskProviders.set(id, { id, type: String(type || ''), provider });
    const transport = getTransport();
    if (transport) {
      try {
        transport.notify('tasks/registerProvider', { id, type: String(type || '') });
      } catch (_) {
        // ignore
      }
    }
    return new Disposable(() => {
      if (!taskProviders.delete(id)) return;
      const transport = getTransport();
      if (transport) {
        try {
          transport.notify('tasks/unregisterProvider', { id });
        } catch (_) {
          // ignore
        }
      }
    });
  },
  async fetchTasks(filter) {
    const found = [];
    if (taskProviders.size === 0) return found;
    const wantedType = filter && typeof filter === 'object' && filter.type ? String(filter.type) : '';
    const source = new CancellationTokenSource();
    try {
      for (const entry of taskProviders.values()) {
        if (found.length >= 200) break;
        try {
          const provided = await Promise.resolve(entry.provider.provideTasks(source.token));
          if (!Array.isArray(provided)) continue;
          for (const task of provided) {
            if (found.length >= 200) break;
            const type = task && typeof task === 'object' ? String(task.type || (task.definition && task.definition.type) || entry.type || '') : '';
            if (wantedType && type !== wantedType) continue;
            found.push(task);
          }
        } catch (error) {
          warnOnce(`tasks.fetch:${entry.id}`, `Task provider failed: ${error && error.message ? error.message : String(error)}`);
        }
      }
    } finally {
      source.cancel();
      source.dispose();
    }
    return found;
  },
  async executeTask(task) {
    const payload = serializeTaskForHost(task);
    if (!payload.command.trim()) {
      throw new Error('Task execution requires a command task');
    }
    const transport = getTransport();
    if (transport) transport.notify('tasks/execute', { task: payload });
  },
  onDidStartTask: new EventEmitter().event,
  onDidEndTask: new EventEmitter().event,
  onDidStartTaskProcess: new EventEmitter().event,
  onDidEndTaskProcess: new EventEmitter().event,
};

const authProviders = new Map();
let nextAuthProvider = 1;
const onDidChangeSessionsEmitter = new EventEmitter();
const authSessionsCache = new Map();

function authProviderKey(providerId) {
  return String(providerId == null ? '' : providerId).trim();
}

function normalizeScopes(scopes) {
  if (!Array.isArray(scopes)) return [];
  return [...new Set(scopes.map((scope) => String(scope == null ? '' : scope)).filter(Boolean))];
}

function normalizeAuthSession(session, providerId) {
  if (!session || typeof session !== 'object') return undefined;
  const id = String(session.id == null ? '' : session.id);
  if (!id) return undefined;
  const account =
    session.account && typeof session.account === 'object'
      ? {
          id: String(session.account.id == null ? '' : session.account.id),
          label: String(session.account.label == null ? '' : session.account.label),
        }
      : { id: providerId, label: session.accountLabel || providerId };
  return {
    id,
    accessToken: String(session.accessToken == null ? '' : session.accessToken),
    account,
    scopes: normalizeScopes(session.scopes),
    idToken: session.idToken === undefined ? undefined : String(session.idToken),
  };
}

function authSessionMatches(session, scopes, account) {
  if (!session) return false;
  if (account && account.id && session.account.id !== String(account.id)) return false;
  if (account && !account.id && account.label && session.account.label !== String(account.label)) return false;
  return scopes.every((scope) => session.scopes.includes(scope));
}

function authProviderEntry(providerId) {
  const wanted = authProviderKey(providerId);
  for (const entry of authProviders.values()) {
    if (entry.providerId === wanted) return entry;
  }
  return undefined;
}

async function authFetchSessions(entry, scopes, options) {
  const scopesForCall = normalizeScopes(scopes);
  const provider = entry.provider;
  let sessions;
  try {
    const getter = provider.getSessions;
    if (typeof getter === 'function') {
      sessions = await Promise.resolve(
        getter.call(provider, scopesForCall, {
          account: options && options.account ? options.account : undefined,
          loginHint: options && options.loginHint ? String(options.loginHint) : undefined,
          allowInteraction: false,
        }),
      );
    } else if (typeof provider.getSession === 'function') {
      const single = await Promise.resolve(provider.getSession(scopesForCall));
      sessions = single ? [single] : [];
    } else {
      sessions = [];
    }
  } catch (error) {
    warnOnce(
      `authentication.getSessions:${entry.id}`,
      `Authentication provider failed to list sessions: ${error && error.message ? error.message : String(error)}`,
    );
    sessions = [];
  }
  const normalized = (Array.isArray(sessions) ? sessions : [])
    .map((session) => normalizeAuthSession(session, entry.providerId))
    .filter(Boolean);
  authSessionsCache.set(entry.providerId, normalized);
  return normalized;
}

async function authFireProviderEvent(entry, added, removed, changed) {
  const event = {
    provider: { id: entry.providerId, label: entry.label },
    accounts: [...new Set(added.concat(changed).map((session) => session.account))],
    added,
    removed,
    changed,
  };
  entry.emitter.fire(event);
  onDidChangeSessionsEmitter.fire(event);
}

function authCreateSessionWithProvider(entry, scopes, options) {
  if (typeof entry.provider.createSession !== 'function') {
    return Promise.reject(new Error(`Authentication provider '${entry.providerId}' cannot create sessions`));
  }
  return Promise.resolve(
    entry.provider.createSession(normalizeScopes(scopes), {
      account: options && options.account ? options.account : undefined,
      loginHint: options && options.loginHint ? String(options.loginHint) : undefined,
    }),
  ).then((raw) => normalizeAuthSession(raw, entry.providerId));
}

const authentication = {
  async getSession(providerIds, scopes, options) {
    const ids = Array.isArray(providerIds) ? providerIds : [providerIds];
    const normalizedScopes = normalizeScopes(scopes);
    const opts = options && typeof options === 'object' ? options : {};
    for (const providerId of ids) {
      const entry = authProviderEntry(providerId);
      if (!entry) continue;
      const cached = authSessionsCache.get(entry.providerId) || [];
      const found = cached.find((session) => authSessionMatches(session, normalizedScopes, opts.account));
      if (found) return found;
      const fetched = await authFetchSessions(entry, normalizedScopes, opts);
      const match = fetched.find((session) => authSessionMatches(session, normalizedScopes, opts.account));
      if (match) return match;
      if (opts.createIfNone || opts.forceNewSession) {
        try {
          const created = await authCreateSessionWithProvider(entry, normalizedScopes, opts);
          if (created) {
            const next = (authSessionsCache.get(entry.providerId) || []).filter((item) => item.id !== created.id);
            next.push(created);
            authSessionsCache.set(entry.providerId, next);
            await authFireProviderEvent(entry, [created], [], []);
            return created;
          }
        } catch (error) {
          warnOnce(
            `authentication.getSession:${entry.id}`,
            `Authentication session request failed: ${error && error.message ? error.message : String(error)}`,
          );
        }
      }
    }
    return undefined;
  },
  async requestSession(providerId, scopes, options) {
    const entry = authProviderEntry(providerId);
    if (!entry) return undefined;
    const normalizedScopes = normalizeScopes(scopes);
    const opts = options && typeof options === 'object' ? options : {};
    if (!opts.forceNewSession) {
      const existing = await this.getSession([providerId], normalizedScopes, opts);
      if (existing) return existing;
    }
    try {
      const created = await authCreateSessionWithProvider(entry, normalizedScopes, opts);
      if (!created) return undefined;
      const next = (authSessionsCache.get(entry.providerId) || []).filter((item) => item.id !== created.id);
      next.push(created);
      authSessionsCache.set(entry.providerId, next);
      await authFireProviderEvent(entry, [created], [], []);
      return created;
    } catch (error) {
      warnOnce(
        `authentication.requestSession:${entry.id}`,
        `Authentication request failed: ${error && error.message ? error.message : String(error)}`,
      );
      return undefined;
    }
  },
  onDidChangeSessions: onDidChangeSessionsEmitter.event,
  registerAuthenticationProvider(providerId, label, provider, options) {
    const id = authProviderKey(providerId);
    if (!id) throw new TypeError('registerAuthenticationProvider expects a provider id');
    if (!provider || typeof provider !== 'object') {
      throw new TypeError('Authentication provider must be an object');
    }
    if (authProviders.size >= 32) {
      warnOnce('authentication.provider.limit', 'Authentication provider limit reached');
      return noopDisposable();
    }
    const localId = `au${nextAuthProvider++}`;
    const entry = {
      id: localId,
      providerId: id,
      label: String(label == null ? '' : label),
      provider,
      options: options && typeof options === 'object' ? options : {},
      emitter: new EventEmitter(),
      subscription: undefined,
      disposed: false,
    };
    const onProviderChange = provider.onDidChangeSessions;
    if (onProviderChange && typeof onProviderChange === 'function') {
      try {
        entry.subscription = onProviderChange.call(provider, async (event) => {
          const normalize = (list) =>
            (Array.isArray(list) ? list : [])
              .map((session) => normalizeAuthSession(session, entry.providerId))
              .filter(Boolean);
          const added = normalize(event && event.added);
          const changed = normalize(event && event.changed);
          const removed = normalize(event && event.removed);
          const removedIds = new Set(removed.map((session) => session.id));
          const current = (authSessionsCache.get(entry.providerId) || []).filter((session) => !removedIds.has(session.id));
          const byId = new Map(current.map((session) => [session.id, session]));
          for (const session of added.concat(changed)) byId.set(session.id, session);
          authSessionsCache.set(entry.providerId, [...byId.values()]);
          await authFireProviderEvent(entry, added, removed, changed);
        });
      } catch (_) {
        // provider event subscription is optional
      }
    }
    authProviders.set(localId, entry);
    notifyDebugHost('auth/registerProvider', {
      providerId: localId,
      id: entry.providerId,
      label: entry.label,
      supportsMultipleAccounts: !!entry.options.supportsMultipleAccounts,
    });
    authFetchSessions(entry, [], {}).catch(() => {});
    return new Disposable(() => {
      if (entry.disposed) return;
      entry.disposed = true;
      if (entry.subscription && typeof entry.subscription.dispose === 'function') entry.subscription.dispose();
      entry.emitter.dispose();
      authProviders.delete(localId);
      authSessionsCache.delete(entry.providerId);
      notifyDebugHost('auth/unregisterProvider', { providerId: localId });
    });
  },
  async removeSession(providerId, sessionId) {
    const entry = authProviderEntry(providerId);
    if (!entry) return;
    const id = String(sessionId == null ? '' : sessionId);
    try {
      if (typeof entry.provider.removeSession === 'function') {
        await Promise.resolve(entry.provider.removeSession(id));
      }
    } catch (error) {
      warnOnce(
        `authentication.removeSession:${entry.id}`,
        `Authentication removeSession failed: ${error && error.message ? error.message : String(error)}`,
      );
      return;
    }
    const current = authSessionsCache.get(entry.providerId) || [];
    const removed = current.filter((session) => session.id === id);
    authSessionsCache.set(entry.providerId, current.filter((session) => session.id !== id));
    await authFireProviderEvent(entry, [], removed, []);
  },
  async getAccounts() {
    const accounts = [];
    const seen = new Set();
    for (const entry of authProviders.values()) {
      const sessions = authSessionsCache.get(entry.providerId) || [];
      for (const session of sessions) {
        const key = `${session.account.id}\u0000${session.account.label}`;
        if (seen.has(key)) continue;
        seen.add(key);
        accounts.push({ id: session.account.id, label: session.account.label });
      }
    }
    return accounts;
  },
};

const sourceControls = new Map();
let nextSourceControl = 1;
let nextScmResource = 1;
const onDidChangeSourceControlsEmitter = new EventEmitter();

function scmCommandString(value) {
  if (!value) return '';
  if (typeof value === 'string') return value;
  if (typeof value === 'object') return String(value.command || value.id || '');
  return '';
}

function createScmInputBox(control) {
  return {
    get value() {
      return control._model.inputValue;
    },
    set value(next) {
      control._model.inputValue = String(next == null ? '' : next);
      if (!control._fromHost) control._sendUpdate();
    },
    get placeholder() {
      return control._model.inputPlaceholder;
    },
    set placeholder(next) {
      control._model.inputPlaceholder = String(next == null ? '' : next);
      control._sendUpdate();
    },
    get visible() {
      return control._model.inputVisible;
    },
    set visible(next) {
      control._model.inputVisible = !!next;
      control._sendUpdate();
    },
    get enabled() {
      return control._model.inputEnabled;
    },
    set enabled(next) {
      control._model.inputEnabled = !!next;
      control._sendUpdate();
    },
    validateInput: undefined,
    show() {
      control._model.inputVisible = true;
      control._sendUpdate();
    },
    hide() {
      control._model.inputVisible = false;
      control._sendUpdate();
    },
  };
}

function createScmResourceGroup(control, groupId, groupLabel) {
  const group = {
    id: String(groupId == null ? '' : groupId),
    get label() {
      return this._label;
    },
    set label(value) {
      this._label = String(value == null ? '' : value);
      control._sendUpdate();
    },
    _label: String(groupLabel == null ? '' : groupLabel),
    hideWhenEmpty: false,
    _states: [],
    get resourceStates() {
      return this._states;
    },
    set resourceStates(value) {
      this._states = Array.isArray(value) ? value.slice() : [];
      for (const state of this._states) {
        if (state && typeof state === 'object' && !state._novaHandle) state._novaHandle = `r${nextScmResource++}`;
      }
      control._sendUpdate();
    },
    dispose() {
      control._groups = control._groups.filter((item) => item !== group);
      control._sendUpdate();
    },
  };
  control._groups.push(group);
  return group;
}

function serializeScmControl(control) {
  const groups = control._groups.map((group, groupIndex) => ({
    key: `${group.id || 'group'}:${groupIndex}`,
    id: group.id,
    label: group._label,
    hideWhenEmpty: !!group.hideWhenEmpty,
    resources: (Array.isArray(group._states) ? group._states : []).slice(0, 4000).map((resource, index) => {
      const raw = resource && typeof resource === 'object' ? resource : {};
      const handle = raw._novaHandle || `r${nextScmResource++}`;
      if (!raw._novaHandle) raw._novaHandle = handle;
      const uri = raw.resourceUri instanceof Uri ? raw.resourceUri : raw.resourceUri ? Uri.from(raw.resourceUri) : undefined;
      const decorations = raw.decorations && typeof raw.decorations === 'object' ? raw.decorations : {};
      const flags = [];
      if (decorations.faded) flags.push('faded');
      if (decorations.strikeThrough) flags.push('strikethrough');
      if (decorations.color && decorations.color.id) flags.push(`color:${decorations.color.id}`);
      if (decorations.backgroundColor && decorations.backgroundColor.id) flags.push(`bg:${decorations.backgroundColor.id}`);
      let label = raw.label;
      if (!label && uri) label = path.basename(uri.fsPath || uri.path || '') || uri.path || 'Resource';
      if (!label) label = `Resource ${index + 1}`;
      let description = '';
      if (uri && uri.fsPath) {
        const relative = asRelativePath(uri);
        if (relative && relative !== label) description = relative;
      }
      const tooltip =
        typeof raw.tooltip === 'string'
          ? raw.tooltip
          : raw.tooltip && typeof raw.tooltip === 'object' && raw.tooltip.value !== undefined
            ? String(raw.tooltip.value)
            : typeof decorations.tooltip === 'string'
              ? decorations.tooltip
              : '';
      return {
        handle,
        label: String(label),
        description,
        tooltip,
        command: raw.command ? (typeof raw.command === 'string' ? raw.command : { command: String(raw.command.command || raw.command.id || '') }) : null,
        decorations: flags,
        contextValue: raw.contextValue === undefined ? '' : String(raw.contextValue),
      };
    }),
  }));
  return {
    id: control._localId,
    sourceControlId: control.id,
    label: control._label,
    rootUri: control._rootUri instanceof Uri ? control._rootUri.toString() : '',
    contextValue: control._contextValue === undefined ? '' : String(control._contextValue),
    inputValue: control._model.inputValue,
    inputPlaceholder: control._model.inputPlaceholder,
    inputVisible: control._model.inputVisible,
    inputEnabled: control._model.inputEnabled,
    acceptCommand: control._acceptCommand
      ? {
          command: scmCommandString(control._acceptCommand),
          arguments: Array.isArray(control._acceptCommand.arguments) ? control._acceptCommand.arguments : undefined,
        }
      : null,
    quickDiff: !!control._quickDiffProvider,
    statusBarCommands: (Array.isArray(control._statusBarCommands) ? control._statusBarCommands : []).slice(0, 16).map((command) => ({
      command: scmCommandString(command),
      title: command && typeof command === 'object' ? String(command.title || '') : '',
      tooltip: command && typeof command === 'object' && command.tooltip ? String(command.tooltip) : '',
    })),
    groups,
  };
}

const scm = {
  createSourceControl(id, label, rootUri) {
    const sourceId = String(id == null ? '' : id);
    if (!sourceId) throw new TypeError('createSourceControl expects an id');
    if (sourceControls.size >= 32) {
      warnOnce('scm.limit', 'Source control limit reached; source control was not registered');
      return {
        id: sourceId,
        label: String(label == null ? '' : label),
        inputBox: { value: '', placeholder: '', visible: true, enabled: true, show() {}, hide() {} },
        statusBarCommands: [],
        createResourceGroup(groupId, groupLabel) {
          return { id: groupId, label: groupLabel, resourceStates: [], dispose() {} };
        },
        dispose() {},
      };
    }
    const localId = `sc${nextSourceControl++}`;
    const control = {
      _localId: localId,
      _fromHost: false,
      _groups: [],
      _model: { inputValue: '', inputPlaceholder: '', inputVisible: true, inputEnabled: true },
      _label: String(label == null ? '' : label),
      _rootUri: rootUri,
      _contextValue: '',
      _statusBarCommands: [],
      _quickDiffProvider: undefined,
      _acceptCommand: undefined,
      id: sourceId,
      get label() {
        return this._label;
      },
      set label(value) {
        this._label = String(value == null ? '' : value);
        this._sendUpdate();
      },
      get rootUri() {
        return this._rootUri;
      },
      set rootUri(value) {
        this._rootUri = value;
        this._sendUpdate();
      },
      get contextValue() {
        return this._contextValue;
      },
      set contextValue(value) {
        this._contextValue = String(value == null ? '' : value);
        this._sendUpdate();
      },
      get statusBarCommands() {
        return this._statusBarCommands;
      },
      set statusBarCommands(value) {
        this._statusBarCommands = Array.isArray(value) ? value.slice() : [];
        this._sendUpdate();
      },
      get quickDiffProvider() {
        return this._quickDiffProvider;
      },
      set quickDiffProvider(value) {
        this._quickDiffProvider = value;
        this._sendUpdate();
      },
      get acceptInputCommand() {
        return this._acceptCommand;
      },
      set acceptInputCommand(value) {
        this._acceptCommand = value;
        this._sendUpdate();
      },
      createResourceGroup(resourceGroupId, resourceGroupLabel) {
        if (control._groups.length >= 128) {
          return { id: resourceGroupId, label: resourceGroupLabel, resourceStates: [], dispose() {} };
        }
        const group = createScmResourceGroup(control, resourceGroupId, resourceGroupLabel);
        control._sendUpdate();
        return group;
      },
      dispose() {
        if (control._disposed) return;
        control._disposed = true;
        sourceControls.delete(localId);
        sendScm('scm/dispose', { id: localId });
      },
    };
    control.inputBox = createScmInputBox(control);
    control._sendUpdate = () => {
      if (!control._disposed) sendScm('scm/update', serializeScmControl(control));
    };
    control._disposed = false;
    sourceControls.set(localId, control);
    sendScm('scm/create', serializeScmControl(control));
    onDidChangeSourceControlsEmitter.fire();
    return control;
  },
  registerQuickDiffProvider(selector, provider) {
    return new Disposable(() => {
      void selector;
      void provider;
    });
  },
  inputBox: {
    value: '',
    placeholder: '',
    visible: true,
    enabled: true,
    show() {},
    hide() {},
  },
  onDidChangeSourceControls: onDidChangeSourceControlsEmitter.event,
};

function sendScm(method, params) {
  const transport = getTransport();
  if (!transport) return;
  try {
    transport.notify(method, params);
  } catch (_) {
    // ignore notification failures during shutdown
  }
}

async function __novaAuthRequestSession(params) {
  const localId = String((params && params.providerId) || '');
  const entry = authProviders.get(localId);
  if (!entry) return;
  const scopes = Array.isArray(params && params.scopes) ? params.scopes.map(String) : [];
  try {
    await authentication.requestSession(entry.providerId, scopes, {});
  } catch (_) {
    // requestSession reports provider failures through warnOnce
  }
}

function __novaScmInput(params) {
  const control = sourceControls.get(String((params && params.id) || ''));
  if (!control) return;
  control._fromHost = true;
  try {
    control._model.inputValue = String(params.value == null ? '' : params.value);
    control._sendUpdate();
  } finally {
    control._fromHost = false;
  }
}

async function __novaScmAccept(params) {
  const control = sourceControls.get(String((params && params.id) || ''));
  if (!control) return;
  control._fromHost = true;
  try {
    control._model.inputValue = String(params.value == null ? '' : params.value);
    control._sendUpdate();
  } finally {
    control._fromHost = false;
  }
  const command = control._acceptCommand;
  const commandId = scmCommandString(command);
  if (!commandId) return;
  const args = command && Array.isArray(command.arguments) ? command.arguments : [];
  try {
    await commands.executeCommand(commandId, ...args);
  } catch (error) {
    warnOnce(`scm.accept:${control._localId}`, `SCM accept command failed: ${error && error.message ? error.message : String(error)}`);
  }
}

const chatParticipants = new Map();
let nextChatParticipant = 1;
const chatRequestTokens = new Map();
const onDidReceiveFeedbackEmitter = new EventEmitter();

function chatTextFromPart(part) {
  if (part === null || part === undefined) return '';
  if (typeof part === 'string') return part;
  if (typeof part.markdown === 'function') {
    return String(part.markdown || '');
  }
  if (part instanceof ChatResponseMarkdownPart) return String(part.value || '');
  if (part instanceof ChatResponseMarkdownWithVulnerabilitiesPart) return String(part.value || '');
  if (part instanceof ChatResponseProgressPart) return part.value ? String(part.value) : '';
  if (part instanceof ChatResponseAnchorPart) {
    const title = part.title ? String(part.title) : '';
    const uri = part.uri && typeof part.uri.toString === 'function' ? part.uri.toString() : '';
    return title && uri ? `[${title}](${uri})` : title || uri;
  }
  if (part instanceof ChatResponseCommandButtonPart) {
    const title = part.value && part.value.title ? String(part.value.title) : '';
    return title ? `[${title}]` : '';
  }
  if (part instanceof ChatResponseReferencePart) {
    const ref = part.value;
    if (ref && typeof ref === 'object' && ref.uri) return '';
    return '';
  }
  if (part instanceof ChatResponseFileTreePart) {
    return '';
  }
  if (typeof part.value === 'string') return part.value;
  if (part.value && typeof part.value === 'object') {
    if (typeof part.value.value === 'string') return part.value.value;
    if (typeof part.value.snippet === 'string') return part.value.snippet;
  }
  return '';
}

class ChatResponseMarkdownPart {
  constructor(value) {
    this.value = value;
  }
}
class ChatResponseMarkdownWithVulnerabilitiesPart {
  constructor(value, vulnerabilities) {
    this.value = value;
    this.vulnerabilities = vulnerabilities || [];
  }
}
class ChatResponseProgressPart {
  constructor(value) {
    this.value = value;
  }
}
class ChatResponseAnchorPart {
  constructor(value, title) {
    this.value = value;
    this.title = title;
  }
  get uri() {
    return this.value;
  }
  set uri(value) {
    this.value = value;
  }
}
class ChatResponseCommandButtonPart {
  constructor(value) {
    this.value = value;
  }
}
class ChatResponseReferencePart {
  constructor(value, iconPath) {
    this.value = value;
    this.iconPath = iconPath;
  }
}
class ChatResponseFileTreePart {
  constructor(value, baseUri) {
    this.value = value;
    this.baseUri = baseUri;
  }
}
class ChatResponseCodeblockUriPart {
  constructor(value, isEdit) {
    this.value = value;
    this.isEdit = isEdit;
  }
}
class ChatResponseTextEditPart {
  constructor(uri, edits) {
    this.uri = uri;
    this.edits = edits;
  }
}
class ChatResponseNotebookEditPart {
  constructor(uri, edits) {
    this.uri = uri;
    this.edits = edits;
  }
}
class ChatResponseMovePart {
  constructor(uri, range) {
    this.uri = uri;
    this.range = range;
  }
}
class ChatResponseWorkspaceEditPart {
  constructor(edits) {
    this.edits = edits;
  }
}
class ChatResponseConfirmationPart {
  constructor(title, message, data, buttons) {
    this.title = title;
    this.message = message;
    this.data = data;
    this.buttons = buttons;
  }
}
class ChatRequestTurn {
  constructor(prompt, command, references, participant, toolReferences, editedFileEvents) {
    this.prompt = String(prompt == null ? '' : prompt);
    this.command = command;
    this.references = references || [];
    this.participant = participant;
    this.toolReferences = toolReferences || [];
    this.editedFileEvents = editedFileEvents || [];
  }
}
class ChatResponseTurn {
  constructor(response, command, participant, result) {
    this.response = response || [];
    this.command = command;
    this.participant = participant;
    this.result = result || {};
  }
}
class ChatFollowup {
  constructor(prompt, label, command, participant) {
    this.prompt = prompt;
    this.label = label;
    this.command = command;
    this.participant = participant;
  }
}
class ChatReference {
  constructor(variableName, value, level) {
    this.variableName = variableName;
    this.value = value;
    this.level = level;
  }
}

function sendChatEvent(method, params) {
  const transport = getTransport();
  if (!transport) return;
  try {
    transport.notify(method, params);
  } catch (_) {
    // ignore notification failures during shutdown
  }
}

async function __novaChatRequest(params) {
  const raw = params && typeof params === 'object' ? params : {};
  const requestId = String(raw.requestId == null ? '' : raw.requestId);
  const participantId = String(raw.participantId == null ? '' : raw.participantId);
  if (!requestId) return;
  const entry = [...chatParticipants.values()].find((item) => item.id === participantId || item.participantId === participantId);
  if (!entry) {
    sendChatEvent('chat/stream', { requestId, event: 'error', message: `Chat participant '${participantId}' is not registered` });
    return;
  }
  const tokenSource = new CancellationTokenSource();
  chatRequestTokens.set(requestId, tokenSource);
  sendChatEvent('chat/stream', {
    requestId,
    participantId: entry.id,
    event: 'start',
    prompt: String(raw.prompt == null ? '' : raw.prompt),
  });
  let wrote = false;
  const writeDelta = (text) => {
    if (!text) return;
    wrote = true;
    sendChatEvent('chat/stream', { requestId, event: 'delta', text: String(text) });
  };
  const stream = {
    markdown(value) {
      writeDelta(value && typeof value === 'object' ? String(value.value || '') : String(value == null ? '' : value));
    },
    progress(value) {
      writeDelta(String(value == null ? '' : value));
    },
    anchor(value, title) {
      const uri = value instanceof Uri ? value.toString() : value && value.toString ? value.toString() : String(value || '');
      writeDelta(title ? `\n\n[${title}](${uri})\n\n` : uri);
    },
    button(value) {
      const command = value && typeof value === 'object' ? value.command || value.value || '' : value;
      const title = value && typeof value === 'object' && value.title ? value.title : String(command || '');
      if (title) writeDelta(`\n\n[${title}]\n\n`);
    },
    filetree(value) {
      const rows = Array.isArray(value) ? value : [];
      const lines = rows
        .map((row) => {
          if (row && typeof row === 'object') return `${'  '.repeat(Number(row.level) || 0)}- ${row.name || ''}`;
          return String(row);
        })
        .join('\n');
      if (lines) writeDelta(`\n\n${lines}\n\n`);
    },
    reference(value) {
      const ref = value && typeof value === 'object' && value.value !== undefined ? value.value : value;
      if (ref instanceof Uri) writeDelta(` ${ref.fsPath}`);
      else if (typeof ref === 'string') writeDelta(` ${ref}`);
    },
    push(part) {
      writeDelta(chatTextFromPart(part));
    },
    confirmation(title, message) {
      writeDelta(`\n\n${title || 'Confirm'}: ${message || ''}\n\n`);
    },
  };
  const history = [];
  if (Array.isArray(raw.history)) {
    for (const item of raw.history.slice(-32)) {
      if (!item || typeof item !== 'object') continue;
      if (item.role === 'assistant' || item.role === 'response') {
        history.push(new ChatResponseTurn([new ChatResponseMarkdownPart(String(item.content || ''))], undefined, entry.participant));
      } else {
        history.push(new ChatRequestTurn(String(item.content || ''), undefined, [], entry.participant));
      }
    }
  }
  const request = {
    prompt: String(raw.prompt == null ? '' : raw.prompt),
    command: raw.command === undefined ? undefined : String(raw.command),
    references: [],
    sessionId: requestId,
    toolReferences: [],
    toolInvocationToken: {},
    model: undefined,
    acceptedConfirmationData: undefined,
  };
  const context = {
    history,
    yieldRequest: undefined,
    chatSession: undefined,
  };
  const handler =
    typeof entry.handler === 'function'
      ? entry.handler
      : typeof entry.participant._handler === 'function'
        ? entry.participant._handler
        : typeof entry.participant.request === 'function'
          ? entry.participant.request
          : undefined;
  if (!handler) {
    sendChatEvent('chat/stream', { requestId, event: 'error', message: `Chat participant '${participantId}' has no request handler` });
    chatRequestTokens.delete(requestId);
    tokenSource.dispose();
    return;
  }
  try {
    await Promise.resolve(handler.call(entry.participant, request, context, stream, tokenSource.token));
    if (tokenSource.token.isCancellationRequested) {
      sendChatEvent('chat/stream', { requestId, event: 'cancelled' });
    } else {
      sendChatEvent('chat/stream', { requestId, event: 'done' });
    }
  } catch (error) {
    if (error instanceof CancellationError || tokenSource.token.isCancellationRequested) {
      sendChatEvent('chat/stream', { requestId, event: 'cancelled' });
    } else {
      sendChatEvent('chat/stream', {
        requestId,
        event: 'error',
        message: error && error.message ? error.message : String(error),
      });
    }
  } finally {
    chatRequestTokens.delete(requestId);
    tokenSource.dispose();
  }
}

const chat = {
  createChatParticipant(id, handler) {
    const participantId = String(id == null ? '' : id).trim();
    if (!participantId) throw new TypeError('createChatParticipant expects an id');
    if (chatParticipants.size >= 32) {
      warnOnce('chat.participant.limit', 'Chat participant limit reached');
      return { id: participantId, dispose() {} };
    }
    const localId = `cp${nextChatParticipant++}`;
    const participant = {
      _handler: typeof handler === 'function' ? handler : undefined,
      _name: participantId,
      _fullName: participantId,
      _description: '',
      _isDefault: false,
      id: participantId,
      iconPath: undefined,
      history: [],
      request: typeof handler === 'function' ? handler : undefined,
      get name() {
        return this._name;
      },
      set name(value) {
        this._name = String(value == null ? '' : value);
        this._notifyUpdate();
      },
      get fullName() {
        return this._fullName;
      },
      set fullName(value) {
        this._fullName = String(value == null ? '' : value);
        this._notifyUpdate();
      },
      get description() {
        return this._description;
      },
      set description(value) {
        this._description = String(value == null ? '' : value);
        this._notifyUpdate();
      },
      get isDefault() {
        return this._isDefault;
      },
      set isDefault(value) {
        this._isDefault = !!value;
        this._notifyUpdate();
      },
      _notifyUpdate() {
        if (!chatParticipants.has(localId)) return;
        sendChatEvent('chat/updateParticipant', {
          participantId: localId,
          id: participant.id,
          name: participant._name,
          fullName: participant._fullName,
          description: participant._description,
          isDefault: !!participant._isDefault,
        });
      },
      dispose() {
        if (!chatParticipants.delete(localId)) return;
        sendChatEvent('chat/unregisterParticipant', { participantId: localId });
      },
    };
    chatParticipants.set(localId, { id: localId, participantId, handler: participant._handler, participant });
    sendChatEvent('chat/registerParticipant', {
      participantId: localId,
      id: participantId,
      name: participant.name,
      fullName: participant.fullName,
      description: participant.description,
      isDefault: !!participant.isDefault,
    });
    return participant;
  },
  onDidReceiveFeedback: onDidReceiveFeedbackEmitter.event,
};

function __novaChatCancel(params) {
  const requestId = String((params && params.requestId) || '');
  const source = chatRequestTokens.get(requestId);
  if (source) source.cancel();
}

const lmToolsEmitter = new EventEmitter();
const languageModelChatProviders = new Map();
const mcpServerDefinitionProviders = new Map();
const languageModelTools = new Map();
let nextLanguageModelProvider = 1;
const lm = {
  selectChatModels: async () => [],
  onDidChangeChatModels: new EventEmitter().event,
  get tools() {
    return [...languageModelTools.values()].map((entry) => ({
      name: entry.name,
      description: entry.tool && entry.tool.tooltip ? String(entry.tool.tooltip) : entry.tool && entry.tool.description ? String(entry.tool.description) : '',
      inputSchema: entry.tool && entry.tool.inputSchema ? entry.tool.inputSchema : {},
      tags: entry.tool && Array.isArray(entry.tool.tags) ? entry.tool.tags.slice() : [],
    }));
  },
  onDidChangeTools: lmToolsEmitter.event,
  registerTool(name, tool) {
    const toolName = String(name == null ? '' : name).trim();
    if (!toolName) throw new TypeError('registerTool expects a tool name');
    if (!tool || typeof tool !== 'object' || typeof tool.invoke !== 'function') {
      throw new TypeError('Language model tool must implement invoke');
    }
    languageModelTools.set(toolName, { name: toolName, tool });
    lmToolsEmitter.fire();
    return new Disposable(() => {
      if (languageModelTools.get(toolName)?.tool === tool) {
        languageModelTools.delete(toolName);
        lmToolsEmitter.fire();
      }
    });
  },
  registerLanguageModelChatProvider(vendor, provider) {
    const vendorName = String(vendor == null ? '' : vendor).trim();
    if (!vendorName) throw new TypeError('registerLanguageModelChatProvider expects a vendor');
    if (!provider || typeof provider !== 'object') {
      throw new TypeError('Language model chat provider must be an object');
    }
    const key = `${vendorName}:${nextLanguageModelProvider++}`;
    languageModelChatProviders.set(key, { key, vendor: vendorName, provider });
    return new Disposable(() => {
      languageModelChatProviders.delete(key);
    });
  },
  registerMcpServerDefinitionProvider(id, provider) {
    const providerId = String(id == null ? '' : id).trim();
    if (!providerId) throw new TypeError('registerMcpServerDefinitionProvider expects an id');
    if (!provider || typeof provider !== 'object') {
      throw new TypeError('MCP server definition provider must be an object');
    }
    mcpServerDefinitionProviders.set(providerId, { id: providerId, provider });
    return new Disposable(() => {
      mcpServerDefinitionProviders.delete(providerId);
    });
  },
  async invokeTool(name, options, token) {
    const toolName = String(name == null ? '' : name);
    const entry = languageModelTools.get(toolName);
    if (!entry) throw new Error(`Language model tool '${toolName}' is not registered`);
    const tokenSource = token ? null : new CancellationTokenSource();
    try {
      return await Promise.resolve(entry.tool.invoke(options && typeof options === 'object' ? options : {}, token || tokenSource.token));
    } finally {
      if (tokenSource) {
        tokenSource.cancel();
        tokenSource.dispose();
      }
    }
  },
};

const notebookSerializers = new Map();
const notebookCellStatusBarItemProviders = new Map();
const notebookRendererMessaging = new Map();
const notebookControllers = new Map();
const notebookDocuments = new Map();
const notebookEditorsByDocument = new Map();
let activeNotebookEditorState;
let nextNotebookEditor = 1;

function visibleNotebookEditorsList() {
  return [...notebookEditorsByDocument.values()].filter((editor) => !editor._disposed);
}

function notebookEditorForDocument(document) {
  const key = document && document.uri ? document.uri.toString() : String(nextNotebookEditor);
  const existing = notebookEditorsByDocument.get(key);
  if (existing) return existing;
  const editor = {
    _id: `ne${nextNotebookEditor++}`,
    _disposed: false,
    notebook: document,
    viewColumn: ViewColumn.One,
    selections: [],
    visibleRanges: [],
    revealRange() {},
    onDidChangeViewColumn: new EventEmitter().event,
    onDidChangeSelection: new EventEmitter().event,
    onDidChangeVisibleRanges: new EventEmitter().event,
  };
  notebookEditorsByDocument.set(key, editor);
  return editor;
}
let nextNotebookSerializer = 1;
let nextNotebookController = 1;
let nextNotebookCell = 1;
let nextNotebookDocument = 1;

class NotebookData {
  constructor(cells, metadata) {
    this.cells = Array.isArray(cells) ? cells : [];
    this.metadata = metadata && typeof metadata === 'object' ? metadata : {};
  }
}

class NotebookCellData {
  constructor(kind, value, languageId) {
    this.kind = kind === NotebookCellKind.Markup ? NotebookCellKind.Markup : NotebookCellKind.Code;
    this.value = String(value == null ? '' : value);
    this.languageId = String(languageId == null ? 'plaintext' : languageId);
    this.metadata = {};
    this.outputs = [];
    this.executionSummary = undefined;
  }
}

class NotebookCellOutputItem {
  constructor(data, mime) {
    this.data = data instanceof Uint8Array ? data : Uint8Array.from(data || []);
    this.mime = String(mime == null ? 'application/octet-stream' : mime);
  }
  static text(value, mime) {
    const text = String(value == null ? '' : value);
    return new NotebookCellOutputItem(Buffer.from(text, 'utf8'), mime || 'text/plain');
  }
  static json(value, mime) {
    return new NotebookCellOutputItem(Buffer.from(JSON.stringify(value), 'utf8'), mime || 'text/x-json');
  }
  static stdout(value) {
    return NotebookCellOutputItem.text(value, 'application/vnd.code.notebook.stdout');
  }
  static stderr(value) {
    return NotebookCellOutputItem.text(value, 'application/vnd.code.notebook.stderr');
  }
  static error(value) {
    return NotebookCellOutputItem.text(
      typeof value === 'string' ? value : value && value.message ? value.message : String(value),
      'application/vnd.code.notebook.error',
    );
  }
}

class NotebookCellOutput {
  constructor(items, metadata) {
    this.items = Array.isArray(items) ? items : [];
    this.metadata = metadata && typeof metadata === 'object' ? metadata : {};
  }
}

class NotebookRange {
  constructor(start, end) {
    this.start = Number(start) || 0;
    this.end = Math.max(this.start, Number(end) || 0);
  }
  get isEmpty() {
    return this.start === this.end;
  }
  with(change) {
    const next = change || {};
    return new NotebookRange(
      next.start !== undefined ? next.start : this.start,
      next.end !== undefined ? next.end : this.end,
    );
  }
}

class NotebookEdit {
  constructor(range, newCells, newNotebookMetadata) {
    this.range = range instanceof NotebookRange ? range : new NotebookRange(0, 0);
    this.newCells = Array.isArray(newCells) ? newCells : [];
    this.newNotebookMetadata = newNotebookMetadata;
  }
  static replaceCells(range, newCells) {
    return new NotebookEdit(range, newCells);
  }
  static insertCells(index, newCells) {
    return new NotebookEdit(new NotebookRange(index, index), newCells);
  }
  static deleteCells(range) {
    return new NotebookEdit(range, []);
  }
  static updateCellMetadata(index, newCellMetadata) {
    return { kind: 'updateCellMetadata', index, newCellMetadata };
  }
  static updateNotebookMetadata(newNotebookMetadata) {
    return { kind: 'updateNotebookMetadata', newNotebookMetadata };
  }
}

function notebookOutputToText(output) {
  if (output === null || output === undefined) return '';
  if (typeof output === 'string') return output;
  const items = Array.isArray(output.items) ? output.items : Array.isArray(output) ? output : [];
  const parts = [];
  for (const item of items) {
    if (!item) continue;
    if (item instanceof NotebookCellOutputItem) {
      try {
        const isError = item.mime === 'application/vnd.code.notebook.error';
        const text = Buffer.from(item.data).toString('utf8');
        if (isError) {
          try {
            const parsed = JSON.parse(text);
            parts.push(String(parsed.message || parsed.traceback || text));
          } catch (_) {
            parts.push(text);
          }
        } else {
          parts.push(text);
        }
      } catch (_) {
        // ignore undecodable output
      }
      continue;
    }
    if (typeof item.text === 'string') {
      parts.push(item.text);
      continue;
    }
    if (typeof item.value === 'string') {
      parts.push(item.value);
      continue;
    }
    if (item.mime && item.value !== undefined) {
      parts.push(typeof item.value === 'string' ? item.value : JSON.stringify(item.value));
    }
  }
  return parts.join('').slice(-32768);
}

function notebookCellLanguage(cell) {
  if (cell.languageId) return String(cell.languageId);
  if (cell.document && cell.document.languageId) return String(cell.document.languageId);
  return 'plaintext';
}

function notebookCellValue(cell) {
  if (typeof cell.value === 'string') return cell.value;
  if (cell.document && typeof cell.document.getText === 'function') return cell.document.getText();
  return '';
}

function serializeNotebookDataForHost(record) {
  return {
    key: record.key,
    uri: record.uri.toString(),
    viewType: record.viewType,
    title: record.title,
    dirty: !!record.dirty,
    cells: record.cells.map((cell, index) => ({
      index,
      kind: cell.kind,
      languageId: cell.languageId,
      value: cell._value,
      outputs: cell.outputs.map(notebookOutputToText).filter((text) => text !== ''),
      running: cell._running === true,
    })),
  };
}

function sendNotebookUpdate(record) {
  if (!record || record.closed) return;
  const transport = getTransport();
  if (!transport) return;
  try {
    transport.notify('notebooks/updateDoc', serializeNotebookDataForHost(record));
  } catch (_) {
    // ignore
  }
}

function makeCellDocument(record, cell) {
  const uri = Uri.from({
    scheme: 'nova-notebook-cell',
    authority: record.uri.authority || 'nova',
    path: `${record.uri.path || '/'}/cell-${cell._index}`,
  });
  const doc = {
    uri,
    fileName: uri.fsPath,
    isUntitled: false,
    languageId: cell.languageId,
    version: 1,
    isDirty: false,
    isClosed: false,
    eol: EndOfLine.LF,
    get lineCount() {
      return cell._value.split(/\r?\n/).length;
    },
    getText(range) {
      if (!range) return cell._value;
      try {
        return cell._value.slice(doc.offsetAt(range.start), doc.offsetAt(range.end));
      } catch (_) {
        return cell._value;
      }
    },
    lineAt(lineOrPosition) {
      const line = typeof lineOrPosition === 'number' ? lineOrPosition : lineOrPosition && lineOrPosition.line ? lineOrPosition.line : 0;
      const lines = cell._value.split(/\r?\n/);
      const safe = Math.max(0, Math.min(lines.length - 1, line));
      const raw = lines[safe] || '';
      let offset = 0;
      for (let i = 0; i < safe; i++) offset += (lines[i] || '').length + 1;
      return {
        lineNumber: safe,
        text: raw,
        range: new Range(safe, 0, safe, raw.length),
        rangeIncludingLineBreak: new Range(safe, 0, Math.min(safe + 1, lines.length - 1), safe + 1 < lines.length ? (lines[safe + 1] || '').length : raw.length),
        firstNonWhitespaceCharacterIndex: raw.search(/\S|$/),
        isEmptyOrWhitespace: raw.trim().length === 0,
      };
    },
    offsetAt(position) {
      const targetLine = Math.max(0, position ? Number(position.line) || 0 : 0);
      const targetChar = Math.max(0, position ? Number(position.character) || 0 : 0);
      const lines = cell._value.split(/\r?\n/);
      let offset = 0;
      for (let i = 0; i < targetLine && i < lines.length; i++) offset += (lines[i] || '').length + 1;
      const lineText = lines[Math.min(targetLine, lines.length - 1)] || '';
      return offset + Math.min(targetChar, lineText.length);
    },
    positionAt(offset) {
      const safeOffset = Math.max(0, Math.min(cell._value.length, Number(offset) || 0));
      const before = cell._value.slice(0, safeOffset);
      const lines = before.split(/\r?\n/);
      return new Position(lines.length - 1, lines[lines.length - 1].length);
    },
    async save() {
      return false;
    },
    validateRange(range) {
      return range;
    },
    validatePosition(position) {
      return position;
    },
  };
  return doc;
}

function makeNotebookCellObject(record, cell, index) {
  const document = makeCellDocument(record, cell);
  return {
    get index() {
      return index;
    },
    get notebook() {
      return record.document;
    },
    get kind() {
      return cell.kind;
    },
    get document() {
      return document;
    },
    get outputs() {
      return cell.outputs;
    },
    get metadata() {
      return cell.metadata || {};
    },
    set metadata(value) {
      cell.metadata = value && typeof value === 'object' ? value : {};
      sendNotebookUpdate(record);
    },
    get executionSummary() {
      return cell.executionSummary;
    },
    _novaCell: cell,
  };
}

function createNotebookRecord({ key, uri, viewType, title, cells, metadata, dirty, untitled }) {
  const record = {
    key,
    uri,
    viewType,
    title,
    metadata: metadata && typeof metadata === 'object' ? metadata : {},
    dirty: !!dirty,
    untitled: !!untitled,
    closed: false,
    cells: [],
    document: null,
  };
  record.cells = (Array.isArray(cells) ? cells : []).slice(0, 2048).map((raw, index) => {
    const source = raw && typeof raw === 'object' ? raw : {};
    const kind = source.kind === NotebookCellKind.Markup ? NotebookCellKind.Markup : NotebookCellKind.Code;
    const languageId = String(source.languageId == null ? 'plaintext' : source.languageId);
    const value = String(source.value == null ? '' : source.value);
    const outputs = Array.isArray(source.outputs)
      ? source.outputs.map((output) => (output instanceof NotebookCellOutput ? output : new NotebookCellOutput(output && output.items ? output.items : [NotebookCellOutputItem.text(String(output))])))
      : [];
    const cell = {
      kind,
      languageId,
      _value: value,
      outputs,
      metadata: source.metadata && typeof source.metadata === 'object' ? source.metadata : {},
      executionSummary: source.executionSummary,
      _running: false,
      _index: index,
      _record: record,
      _cellObject: null,
    };
    cell._cellObject = makeNotebookCellObject(record, cell, index);
    return cell;
  });
  const document = {
    get uri() {
      return record.uri;
    },
    get fileName() {
      return record.uri.fsPath;
    },
    get notebookType() {
      return record.viewType;
    },
    get version() {
      return 1;
    },
    get isDirty() {
      return !!record.dirty;
    },
    get isUntitled() {
      return !!record.untitled;
    },
    get isClosed() {
      return !!record.closed;
    },
    get metadata() {
      return record.metadata;
    },
    get cells() {
      return record.cells.map((cell) => cell._cellObject);
    },
    cellAt(index) {
      return record.cells[index] ? record.cells[index]._cellObject : undefined;
    },
    getCells() {
      return document.cells;
    },
  };
  record.document = document;
  return record;
}

function notebookSerializerForViewType(viewType) {
  const wanted = String(viewType || '');
  for (const entry of notebookSerializers.values()) {
    if (entry.viewType === wanted) return entry;
  }
  return undefined;
}

function notebookSerializersByViewType(viewType) {
  return notebookSerializerForViewType(viewType);
}

function notebookSerializerForUri(uri, preferredViewType) {
  const preferred = preferredViewType ? notebookSerializerForViewType(preferredViewType) : undefined;
  if (preferred) return preferred;
  const fileName = path.basename(uri.fsPath || uri.path || '').toLowerCase();
  const contributed = notebookContributedTypesForExtension();
  for (const type of contributed) {
    const entry = notebookSerializerForViewType(type);
    if (entry) return entry;
  }
  for (const entry of notebookSerializers.values()) {
    const patterns = Array.isArray(entry.options.filenamePatterns) ? entry.options.filenamePatterns : [];
    for (const pattern of patterns) {
      const text = String(pattern || '').toLowerCase();
      if (text.startsWith('*') && fileName.endsWith(text.slice(1))) return entry;
      if (text === fileName) return entry;
    }
  }
  for (const entry of notebookSerializers.values()) {
    if (fileName.endsWith('.ipynb') && entry.viewType.includes('ipynb')) return entry;
  }
  return [...notebookSerializers.values()][0];
}

function notebookContributedTypesForExtension() {
  const contributed =
    host.state.manifest &&
    host.state.manifest.contributes &&
    host.state.manifest.contributes.notebooks;
  if (!Array.isArray(contributed)) return [];
  return contributed
    .map((item) => (item && typeof item === 'object' && typeof item.type === 'string' ? item.type : ''))
    .filter(Boolean);
}

async function openNotebookDocumentWithViewType(uriOrType, preferredViewType, content) {
  let uri;
  let viewType = preferredViewType;
  let providedData;
  if (uriOrType instanceof Uri || (typeof uriOrType === 'string' && uriOrType.includes(':'))) {
    uri = uriOrType instanceof Uri ? uriOrType : Uri.parse(uriOrType);
  } else {
    viewType = preferredViewType || String(uriOrType || '');
    uri = Uri.from({ scheme: 'untitled', path: `/${String(uriOrType || 'notebook')}-${nextNotebookDocument++}.${viewType.replace(/[^A-Za-z0-9]+/g, '_')}` });
    if (content instanceof NotebookData) providedData = content;
  }
  if (!uri) throw new TypeError('openNotebookDocument expects a Uri or notebook type');
  const existing = notebookDocuments.get(uri.toString());
  if (existing && !existing.closed) return existing.document;
  const entry = notebookSerializerForUri(uri, viewType);
  if (!entry) throw new Error(`No notebook serializer is registered for '${viewType || uri.toString()}'`);
  viewType = entry.viewType;
  let data = providedData;
  if (!data && entry.serializer && typeof entry.serializer.deserializeNotebook === 'function') {
    let bytes;
    if (content instanceof Uint8Array) {
      bytes = content;
    } else if (uri.scheme === 'file') {
      try {
        bytes = await workspaceFs.readFile(uri);
      } catch (_) {
        bytes = new Uint8Array();
      }
    } else {
      bytes = new Uint8Array();
    }
    const tokenSource = new CancellationTokenSource();
    try {
      data = await Promise.resolve(entry.serializer.deserializeNotebook(bytes, tokenSource.token));
    } catch (error) {
      warnOnce(
        `notebooks.deserialize:${entry.id}`,
        `Notebook deserialize failed: ${error && error.message ? error.message : String(error)}`,
      );
      data = new NotebookData([], {});
    } finally {
      tokenSource.cancel();
      tokenSource.dispose();
    }
  }
  if (!(data instanceof NotebookData)) {
    data = data && typeof data === 'object' ? new NotebookData(data.cells || [], data.metadata || {}) : new NotebookData([], {});
  }
  const key = `nb${nextNotebookDocument++}`;
  const title = path.basename(uri.fsPath || uri.path || 'Notebook') || 'Notebook';
  const record = createNotebookRecord({
    key,
    uri,
    viewType,
    title,
    cells: data.cells,
    metadata: data.metadata,
    dirty: uri.scheme === 'untitled',
    untitled: uri.scheme === 'untitled',
  });
  record.serializerId = entry.id;
  notebookDocuments.set(uri.toString(), record);
  sendNotebookUpdate(record);
  onDidOpenNotebookDocumentEmitter.fire(record.document);
  return record.document;
}

function notifyNotebookController(controller) {
  if (!controller) return;
  const params = {
    controllerId: controller._localId,
    id: controller.id,
    notebookType: controller.notebookType,
    label: controller.label,
    description: controller.description || '',
    detail: controller.detail || '',
    supportedLanguages: Array.isArray(controller.supportedLanguages) ? controller.supportedLanguages : [],
    supportsExecutionOrder: !!controller.supportsExecutionOrder,
  };
  const transport = getTransport();
  if (!transport) return;
  try {
    transport.notify(controller._registered ? 'notebooks/updateController' : 'notebooks/registerController', params);
    controller._registered = true;
  } catch (_) {
    // ignore
  }
}

function makeCellExecution(controller, cellObject) {
  const cell = cellObject && cellObject._novaCell ? cellObject._novaCell : undefined;
  const record = cell ? cell._record : undefined;
  const tokenSource = new CancellationTokenSource();
  let started = false;
  let ended = false;
  const outputForItem = (item) => (item instanceof NotebookCellOutput ? item : new NotebookCellOutput(Array.isArray(item) ? item : [item]));
  const execution = {
    token: tokenSource.token,
    cell: cellObject,
    notebook: record ? record.document : undefined,
    executionOrder: undefined,
    async start() {
      if (started || !cell) return;
      started = true;
      cell._running = true;
      if (record) {
        record.dirty = true;
        sendNotebookUpdate(record);
      }
    },
    async end(success) {
      if (ended) return;
      ended = true;
      tokenSource.cancel();
      tokenSource.dispose();
      if (cell) {
        cell._running = false;
        cell.executionSummary = {
          executionOrder: execution.executionOrder,
          success: success !== false,
          timing: cell.executionSummary && cell.executionSummary.timing ? cell.executionSummary.timing : undefined,
        };
        if (record) {
          record.dirty = true;
          sendNotebookUpdate(record);
        }
      }
    },
    async clearOutput() {
      if (!cell) return;
      cell.outputs = [];
      if (record) sendNotebookUpdate(record);
    },
    async replaceOutput(outputs) {
      if (!cell) return;
      cell.outputs = (Array.isArray(outputs) ? outputs : [outputs]).map(outputForItem);
      if (record) sendNotebookUpdate(record);
    },
    async appendOutput(output) {
      if (!cell) return;
      cell.outputs.push(outputForItem(output));
      if (record) sendNotebookUpdate(record);
    },
    async replaceOutputItems(items, output) {
      if (!cell) return;
      const list = Array.isArray(items) ? items : [items];
      if (output) {
        output.items = list;
      } else {
        cell.outputs = [new NotebookCellOutput(list)];
      }
      if (record) sendNotebookUpdate(record);
    },
    async appendOutputItems(items, output) {
      if (!cell) return;
      const list = Array.isArray(items) ? items : [items];
      if (output) {
        if (!Array.isArray(output.items)) output.items = [];
        output.items.push(...list);
      } else {
        const last = cell.outputs[cell.outputs.length - 1];
        if (last) last.items.push(...list);
        else cell.outputs.push(new NotebookCellOutput(list));
      }
      if (record) sendNotebookUpdate(record);
    },
  };
  return execution;
}

const notebooks = {
  registerNotebookSerializer(viewType, serializer, options) {
    const type = String(viewType == null ? '' : viewType).trim();
    if (!type) throw new TypeError('registerNotebookSerializer expects a notebook type');
    if (!serializer || typeof serializer !== 'object') {
      throw new TypeError('Notebook serializer must be an object');
    }
    if (notebookSerializers.size >= 32) {
      warnOnce('notebooks.serializer.limit', 'Notebook serializer limit reached');
      return noopDisposable();
    }
    const id = `ns${nextNotebookSerializer++}`;
    const opts = options && typeof options === 'object' ? options : {};
    const entry = { id, viewType: type, serializer, options: opts };
    notebookSerializers.set(id, entry);
    const transport = getTransport();
    if (transport) {
      try {
        transport.notify('notebooks/registerSerializer', {
          serializerId: id,
          viewType: type,
          filenamePatterns: Array.isArray(opts.filenamePatterns) ? opts.filenamePatterns : [],
        });
      } catch (_) {
        // ignore
      }
    }
    return new Disposable(() => {
      if (!notebookSerializers.delete(id)) return;
      const activeTransport = getTransport();
      if (activeTransport) {
        try {
          activeTransport.notify('notebooks/unregisterSerializer', { serializerId: id });
        } catch (_) {
          // ignore
        }
      }
    });
  },
  createNotebookController(id, notebookType, label, handler) {
    const controllerId = String(id == null ? '' : id).trim();
    const type = String(notebookType == null ? '' : notebookType).trim();
    if (!controllerId || !type) throw new TypeError('createNotebookController expects an id and notebook type');
    if (notebookControllers.size >= 32) {
      warnOnce('notebooks.controller.limit', 'Notebook controller limit reached');
      return {
        id: controllerId,
        notebookType: type,
        label: String(label == null ? '' : label),
        createNotebookCellExecution() {
          return { start() {}, end() {}, clearOutput() {}, replaceOutput() {}, appendOutput() {}, replaceOutputItems() {}, appendOutputItems() {} };
        },
        dispose() {},
      };
    }
    const localId = `nc${nextNotebookController++}`;
    const controller = {
      _localId: localId,
      _registered: false,
      id: controllerId,
      notebookType: type,
      _label: String(label == null ? '' : label),
      _description: '',
      _detail: '',
      _supportsExecutionOrder: false,
      _supportedLanguages: undefined,
      get label() {
        return this._label;
      },
      set label(value) {
        this._label = String(value == null ? '' : value);
        notifyNotebookController(this);
      },
      get description() {
        return this._description;
      },
      set description(value) {
        this._description = String(value == null ? '' : value);
        notifyNotebookController(this);
      },
      get detail() {
        return this._detail;
      },
      set detail(value) {
        this._detail = String(value == null ? '' : value);
        notifyNotebookController(this);
      },
      get supportsExecutionOrder() {
        return this._supportsExecutionOrder;
      },
      set supportsExecutionOrder(value) {
        this._supportsExecutionOrder = !!value;
        notifyNotebookController(this);
      },
      get supportedLanguages() {
        return this._supportedLanguages;
      },
      set supportedLanguages(value) {
        this._supportedLanguages = Array.isArray(value) ? value.slice() : undefined;
        notifyNotebookController(this);
      },
      executeHandler: typeof handler === 'function' ? handler : undefined,
      interruptHandler: undefined,
      onDidChangeSelectedNotebooks: new EventEmitter().event,
      createNotebookCellExecution(cell) {
        return makeCellExecution(controller, cell);
      },
      updateNotebookDocuments(documents) {
        for (const doc of Array.isArray(documents) ? documents : []) {
          const record = [...notebookDocuments.values()].find((item) => item.document === doc);
          if (record) sendNotebookUpdate(record);
        }
      },
      dispose() {
        if (controller._disposed) return;
        controller._disposed = true;
        notebookControllers.delete(localId);
        const transport = getTransport();
        if (transport) {
          try {
            transport.notify('notebooks/unregisterController', { controllerId: localId });
          } catch (_) {
            // ignore
          }
        }
      },
    };
    notebookControllers.set(localId, controller);
    notifyNotebookController(controller);
    return controller;
  },
  registerNotebookCellStatusBarItemProvider(notebookType, provider) {
    const type = String(notebookType == null ? '' : notebookType).trim();
    if (!type) throw new TypeError('registerNotebookCellStatusBarItemProvider expects a notebook type');
    if (!provider || (typeof provider !== 'object' && typeof provider !== 'function')) {
      throw new TypeError('Notebook cell status bar item provider must be an object');
    }
    if (notebookCellStatusBarItemProviders.size >= 32) {
      warnOnce('notebooks.statusBar.limit', 'Notebook cell status bar item provider limit reached');
      return noopDisposable();
    }
    const id = `nsb${nextNotebookSerializer++}`;
    const entry = { id, notebookType: type, provider };
    notebookCellStatusBarItemProviders.set(id, entry);
    return new Disposable(() => {
      notebookCellStatusBarItemProviders.delete(id);
    });
  },
  createRendererMessaging(rendererId) {
    const id = String(rendererId == null ? '' : rendererId).trim();
    if (!id) throw new TypeError('createRendererMessaging expects a renderer id');
    const existing = notebookRendererMessaging.get(id);
    if (existing) return existing;
    const emitter = new EventEmitter();
    let disposed = false;
    const messaging = {
      onDidReceiveMessage: emitter.event,
      async postMessage(message, editorOrId) {
        void message;
        void editorOrId;
        return false;
      },
      dispose() {
        if (disposed) return;
        disposed = true;
        notebookRendererMessaging.delete(id);
      },
    };
    notebookRendererMessaging.set(id, messaging);
    return messaging;
  },
  onDidOpenNotebookDocument: onDidOpenNotebookDocumentEmitter.event,
  onDidChangeNotebookDocument: onDidChangeNotebookDocumentEmitter.event,
  onDidSaveNotebookDocument: onDidSaveNotebookDocumentEmitter.event,
  onDidCloseNotebookDocument: onDidCloseNotebookDocumentEmitter.event,
};

async function __novaExecuteNotebookCell(params) {
  const raw = params && typeof params === 'object' ? params : {};
  const key = String(raw.key == null ? '' : raw.key);
  const record = [...notebookDocuments.values()].find((item) => item.key === key && !item.closed);
  if (!record) return;
  const cell = record.cells[Number(raw.cellIndex) || 0];
  if (!cell) return;
  let controller;
  if (raw.controllerId) {
    controller =
      notebookControllers.get(String(raw.controllerId)) ||
      [...notebookControllers.values()].find((item) => item.id === String(raw.controllerId));
  }
  if (!controller) {
    controller = [...notebookControllers.values()].find((item) => item.notebookType === record.viewType);
  }
  if (!controller) {
    controller = [...notebookControllers.values()].find((item) => {
      const langs = Array.isArray(item.supportedLanguages) ? item.supportedLanguages : [];
      return langs.length === 0 || langs.includes(cell.languageId);
    });
  }
  if (!controller || typeof controller.executeHandler !== 'function') {
    warnOnce('notebooks.noController', `No notebook controller is registered for '${record.viewType}'`);
    return;
  }
  const tokenSource = new CancellationTokenSource();
  try {
    const cellObject = cell._cellObject;
    await Promise.resolve(controller.executeHandler([cellObject], record.document, controller, tokenSource.token));
  } catch (error) {
    warnOnce(
      `notebooks.execute:${record.key}`,
      `Notebook cell execution failed: ${error && error.message ? error.message : String(error)}`,
    );
  } finally {
    tokenSource.cancel();
    tokenSource.dispose();
    cell._running = false;
    sendNotebookUpdate(record);
  }
}

const TestRunProfileKind = {
  Run: 1,
  Debug: 2,
  Coverage: 3,
  Error: 4,
};

class TestTag {
  constructor(id) {
    this.id = String(id == null ? '' : id);
  }
}

class TestMessage extends MarkdownString {
  constructor(message) {
    super(message === undefined ? '' : String(message));
  }
}

class TestRunRequest {
  constructor(include, exclude, profile, continuous, preserveFocus) {
    this.include = include;
    this.exclude = exclude;
    this.profile = profile;
    this.continuous = !!continuous;
    this.preserveFocus = !!preserveFocus;
  }
}

let nextTestController = 1;
let nextTestProfile = 1;
let nextTestItem = 1;
let nextTestRun = 1;
const testControllers = new Map();
const onDidChangeTestResultsEmitter = new EventEmitter();

function testControllerById(id) {
  for (const controller of testControllers.values()) {
    if (controller.id === id) return controller;
  }
  return undefined;
}

function makeTestItemCollection(owner, item) {
  const map = new Map();
  const collection = {
    get size() {
      return map.size;
    },
    add(child) {
      if (!child || typeof child !== 'object' || !child.id) throw new TypeError('Test item requires an id');
      child.parent = item || undefined;
      map.set(String(child.id), child);
      child._controller = owner;
      child._parentId = item ? item.id : undefined;
      owner._scheduleItems();
      return child;
    },
    delete(id) {
      const removed = map.delete(String(id));
      if (removed) owner._scheduleItems();
    },
    replace(items) {
      map.clear();
      for (const child of Array.isArray(items) ? items : []) {
        if (!child || typeof child !== 'object' || !child.id) continue;
        child.parent = item || undefined;
        child._controller = owner;
        child._parentId = item ? item.id : undefined;
        map.set(String(child.id), child);
      }
      owner._scheduleItems();
    },
    get(id) {
      return map.get(String(id));
    },
    forEach(callback, thisArg) {
      for (const value of map.values()) callback.call(thisArg, value, collection);
    },
    [Symbol.iterator]() {
      return map.values();
    },
    _map: map,
  };
  return collection;
}

function serializeTestItem(item) {
  return {
    id: String(item.id),
    parentId: item._parentId === undefined ? null : String(item._parentId),
    label: String(item.label == null ? '' : item.label),
    description: item.description === undefined ? '' : String(item.description),
    sortText: item.sortText === undefined ? '' : String(item.sortText),
    canResolveChildren: !!item.canResolveChildren,
    busy: !!item.busy,
    uri: item.uri instanceof Uri ? item.uri.toString() : typeof item.uri === 'string' ? item.uri : '',
    range: item.range instanceof Range ? `${item.range.start.line}:${item.range.start.character}-${item.range.end.line}:${item.range.end.character}` : null,
  };
}

function notifyTestRunEvent(controller, runId, payload) {
  const transport = getTransport();
  if (!transport) return;
  try {
    transport.notify('tests/runEvent', {
      controllerId: controller._localId,
      runId: String(runId),
      ...payload,
    });
  } catch (_) {
    // ignore notification failures during shutdown
  }
}

function createControllerTestRun(controller, runId) {
  let ended = false;
  const startedItems = new Set();
  const run = {
    token: undefined,
    name: undefined,
    _runId: runId,
    enqueued(test) {
      if (!test) return;
      startedItems.add(String(test.id));
      notifyTestRunEvent(controller, runId, { event: 'enqueued', itemId: String(test.id) });
    },
    started(test) {
      if (!test) return;
      startedItems.add(String(test.id));
      notifyTestRunEvent(controller, runId, { event: 'started', itemId: String(test.id) });
    },
    passed(test, duration) {
      if (!test || ended) return;
      notifyTestRunEvent(controller, runId, {
        event: 'passed',
        itemId: String(test.id),
        duration: typeof duration === 'number' ? duration : undefined,
      });
    },
    failed(test, message, duration) {
      if (!test || ended) return;
      const text = message instanceof TestMessage ? message.value || message.message || '' : typeof message === 'string' ? message : message && message.message ? message.message : '';
      notifyTestRunEvent(controller, runId, {
        event: 'failed',
        itemId: String(test.id),
        duration: typeof duration === 'number' ? duration : undefined,
        message: String(text),
      });
    },
    errored(test, message, duration) {
      if (!test || ended) return;
      const text = message instanceof TestMessage ? message.value || message.message || '' : typeof message === 'string' ? message : message && message.message ? message.message : '';
      notifyTestRunEvent(controller, runId, {
        event: 'errored',
        itemId: String(test.id),
        duration: typeof duration === 'number' ? duration : undefined,
        message: String(text),
      });
    },
    skipped(test) {
      if (!test || ended) return;
      notifyTestRunEvent(controller, runId, { event: 'skipped', itemId: String(test.id) });
    },
    appendOutput(output, test, location) {
      void location;
      const text = typeof output === 'string' ? output : output instanceof Uint8Array ? Buffer.from(output).toString('utf8') : String(output || '');
      if (test) {
        notifyTestRunEvent(controller, runId, { event: 'output', itemId: String(test.id), text });
      }
    },
    end() {
      if (ended) return;
      ended = true;
      notifyTestRunEvent(controller, runId, { event: 'end', itemId: '', failed: 0 });
      controller._activeRuns.delete(runId);
    },
  };
  controller._activeRuns.set(runId, run);
  return run;
}

const tests = {
  TestRunProfileKind,
  TestMessage,
  TestTag,
  TestRunRequest,
  createTestController(id, label) {
    const controllerId = String(id == null ? '' : id).trim();
    if (!controllerId) throw new TypeError('createTestController expects an id');
    if (testControllers.size >= 32) {
      warnOnce('tests.controller.limit', 'Test controller limit reached');
      return {
        id: controllerId,
        label: String(label == null ? '' : label),
        items: makeTestItemCollection({ _scheduleItems() {} }, undefined),
        createTestItem(itemId, itemLabel) {
          return { id: itemId, label: itemLabel, children: makeTestItemCollection({ _scheduleItems() {} }, undefined) };
        },
        createRunProfile(profileId, profileLabel, kind, runHandler) {
          return { id: profileId, label: profileLabel, kind, runHandler, dispose() {} };
        },
        createTestRun() {
          return { enqueued() {}, passed() {}, failed() {}, skipped() {}, errored() {}, started() {}, end() {}, appendOutput() {} };
        },
        invalidateTestResults() {},
        dispose() {},
      };
    }
    const localId = `tc${nextTestController++}`;
    const onDidChangeResults = new EventEmitter();
    let itemsScheduled = false;
    const controller = {
      _localId: localId,
      _registered: false,
      _activeRuns: new Map(),
      _profiles: [],
      _itemsRoot: null,
      id: controllerId,
      label: String(label == null ? '' : label),
      resolveHandler: undefined,
      refreshHandler: undefined,
      onDidChangeResults: onDidChangeResults.event,
      createTestItem(itemId, itemLabel, itemUri) {
        const item = {
          _controller: controller,
          _parentId: undefined,
          id: String(itemId == null ? '' : itemId),
          label: String(itemLabel == null ? '' : itemLabel),
          uri: itemUri,
          range: undefined,
          description: undefined,
          sortText: undefined,
          tags: undefined,
          canResolveChildren: false,
          busy: false,
          error: undefined,
        };
        item.children = makeTestItemCollection(controller, item);
        return item;
      },
      createRunProfile(profileId, profileLabel, kind, runHandler, isDefault, tag, supportsContinuousRun) {
        const profile = {
          _localId: `tp${nextTestProfile++}`,
          id: String(profileId == null ? '' : profileId),
          label: String(profileLabel == null ? '' : profileLabel),
          kind: Number(kind) || TestRunProfileKind.Run,
          runHandler,
          isDefault: !!isDefault,
          tag,
          supportsContinuousRun: !!supportsContinuousRun,
          configureHandler: undefined,
          dispose() {
            controller._profiles = controller._profiles.filter((item) => item !== profile);
            scheduleControllerNotify(controller);
          },
        };
        controller._profiles.push(profile);
        scheduleControllerNotify(controller);
        return profile;
      },
      createTestRun(request, name, persist) {
        void persist;
        const existing = request && request.id ? controller._activeRuns.get(String(request.id)) : undefined;
        if (existing) return existing;
        const runId = `tr${nextTestRun++}`;
        const run = createControllerTestRun(controller, runId);
        run.name = name;
        return run;
      },
      invalidateTestResults(item) {
        void item;
        notifyTestRunEvent(controller, 'invalidate', { event: 'invalidate', itemId: item && item.id ? String(item.id) : '' });
      },
      dispose() {
        if (controller._disposed) return;
        controller._disposed = true;
        testControllers.delete(localId);
        onDidChangeResults.dispose();
        const transport = getTransport();
        if (transport) {
          try {
            transport.notify('tests/unregisterController', { controllerId: localId });
          } catch (_) {
            // ignore
          }
        }
      },
    };
    controller.items = makeTestItemCollection(controller, null);
    controller._itemsRoot = controller.items;
    controller._scheduleItems = () => {
      if (itemsScheduled || controller._disposed) return;
      itemsScheduled = true;
      setImmediate(() => {
        itemsScheduled = false;
        sendTestItems(controller);
      });
    };
    testControllers.set(localId, controller);
    notifyTestController(controller);
    return controller;
  },
  onDidChangeTestResults: onDidChangeTestResultsEmitter.event,
};

function notifyTestController(controller) {
  if (!controller || controller._disposed) return;
  const transport = getTransport();
  if (!transport) return;
  const profiles = controller._profiles.map((profile) => ({
    id: profile._localId,
    label: profile.label,
    kind: profile.kind === TestRunProfileKind.Debug ? 'debug' : profile.kind === TestRunProfileKind.Coverage ? 'coverage' : profile.kind === TestRunProfileKind.Error ? 'error' : 'run',
    isDefault: !!profile.isDefault,
  }));
  try {
    transport.notify(controller._registered ? 'tests/updateController' : 'tests/registerController', {
      controllerId: controller._localId,
      id: controller.id,
      label: controller.label,
      profiles,
    });
    controller._registered = true;
  } catch (_) {
    // ignore
  }
}

function scheduleControllerNotify(controller) {
  if (controller._notifyScheduled) return;
  controller._notifyScheduled = true;
  setImmediate(() => {
    controller._notifyScheduled = false;
    notifyTestController(controller);
  });
}

function sendTestItems(controller, parent = null, replace = true) {
  const transport = getTransport();
  if (!transport || controller._disposed) return;
  const collection = parent ? parent.children : controller.items;
  const items = [];
  if (collection && collection._map) {
    for (const child of collection._map.values()) items.push(serializeTestItem(child));
  }
  try {
    transport.notify('tests/items', {
      controllerId: controller._localId,
      parentId: parent ? String(parent.id) : null,
      replace,
      items,
    });
  } catch (_) {
    // ignore
  }
  if (parent && parent._expanded) {
    for (const child of collection ? collection._map?.values() || [] : []) {
      if (child.children && child.children.size > 0) sendTestItems(controller, child, true);
    }
  }
}

function findTestItem(controller, itemId) {
  if (!itemId || !controller) return undefined;
  const visit = (collection) => {
    if (!collection || !collection._map) return undefined;
    for (const item of collection._map.values()) {
      if (String(item.id) === itemId) return item;
      const nested = visit(item.children);
      if (nested) return nested;
    }
    return undefined;
  };
  return visit(controller.items);
}

async function __novaTestRefresh(params) {
  const controller = testControllers.get(String((params && params.controllerId) || ''));
  if (!controller || typeof controller.refreshHandler !== 'function') return;
  const tokenSource = new CancellationTokenSource();
  try {
    await Promise.resolve(controller.refreshHandler(tokenSource.token));
    sendTestItems(controller);
    notifyTestController(controller);
  } catch (error) {
    warnOnce(`tests.refresh:${controller._localId}`, `Test refresh failed: ${error && error.message ? error.message : String(error)}`);
  } finally {
    tokenSource.cancel();
    tokenSource.dispose();
  }
}

async function __novaTestResolve(params) {
  const controller = testControllers.get(String((params && params.controllerId) || ''));
  if (!controller) return;
  const parentId = params && params.parentId ? String(params.parentId) : '';
  const item = parentId ? findTestItem(controller, parentId) : undefined;
  if (parentId && item) item._expanded = true;
  if (typeof controller.resolveHandler === 'function') {
    const tokenSource = new CancellationTokenSource();
    try {
      await Promise.resolve(controller.resolveHandler(item));
      if (!parentId) sendTestItems(controller);
      else if (item) sendTestItems(controller, item);
      notifyTestController(controller);
    } catch (error) {
      warnOnce(`tests.resolve:${controller._localId}`, `Test resolve failed: ${error && error.message ? error.message : String(error)}`);
    } finally {
      tokenSource.cancel();
      tokenSource.dispose();
    }
  } else if (parentId && item) {
    sendTestItems(controller, item);
  }
}

async function __novaTestRun(params) {
  const raw = params && typeof params === 'object' ? params : {};
  const controller = testControllers.get(String(raw.controllerId || ''));
  if (!controller) return;
  const profile =
    controller._profiles.find((item) => item._localId === String(raw.profileId || '') || item.id === String(raw.profileId || '')) ||
    controller._profiles[0];
  if (!profile || typeof profile.runHandler !== 'function') {
    warnOnce('tests.noProfile', 'Test run requested without a configured run profile');
    return;
  }
  const include = [];
  if (raw.itemId) {
    const item = findTestItem(controller, String(raw.itemId));
    if (item) include.push(item);
  }
  const runId = String(raw.runId || `tr${nextTestRun++}`);
  const request = new TestRunRequest(include.length > 0 ? include : undefined, undefined, profile, false, false);
  request.id = runId;
  const run = createControllerTestRun(controller, runId);
  const tokenSource = new CancellationTokenSource();
  run.token = tokenSource.token;
  try {
    await Promise.resolve(profile.runHandler(request, tokenSource.token));
  } catch (error) {
    for (const item of include) {
      run.errored(item, new TestMessage(error && error.message ? error.message : String(error)));
    }
    warnOnce(`tests.run:${controller._localId}`, `Test run failed: ${error && error.message ? error.message : String(error)}`);
  } finally {
    tokenSource.cancel();
    tokenSource.dispose();
    run.end();
  }
}

if (host.transport) {
  host.transport.setNotificationHandler((method, params) => {
    if (method === 'webview/closed') {
      __novaWebviewClosed(params && params.id);
      return;
    }
    if (method === 'webview/receiveMessage') {
      __novaWebviewMessage(params);
      return;
    }
    if (method === 'webviewView/receiveMessage') {
      const provider = webviewViewProviders.get(String((params && params.id) || ''));
      if (provider && provider.view && provider.view.webview && typeof provider.view.webview._novaReceiveMessage === 'function') {
        provider.view.webview._novaReceiveMessage(params ? params.message : undefined);
      }
      return;
    }
    if (method === 'webview/deserialize') {
      __novaDeserializeWebviewPanel(params).catch(() => {});
      return;
    }
    if (method === 'terminal/event') {
      __novaTerminalEvent(params);
      return;
    }
    if (method === 'debug/event') {
      __novaDebugEvent(params);
      return;
    }
    if (method === 'debug/adapterMessage') {
      __novaAdapterMessage(params);
      return;
    }
    if (method === 'scm/input') {
      __novaScmInput(params);
      return;
    }
    if (method === 'scm/acceptInput') {
      __novaScmAccept(params).catch(() => {});
      return;
    }
    if (method === 'tests/refresh') {
      __novaTestRefresh(params).catch(() => {});
      return;
    }
    if (method === 'tests/resolve') {
      __novaTestResolve(params).catch(() => {});
      return;
    }
    if (method === 'tests/run') {
      __novaTestRun(params).catch(() => {});
      return;
    }
    if (method === 'chat/request') {
      __novaChatRequest(params).catch(() => {});
      return;
    }
    if (method === 'chat/cancel') {
      __novaChatCancel(params);
      return;
    }
    if (method === 'auth/requestSession') {
      __novaAuthRequestSession(params);
      return;
    }
    if (method === 'notebooks/executeCell') {
      __novaExecuteNotebookCell(params).catch(() => {});
      return;
    }
    editorHost.handleNotification(method, params);
  });
}

function __novaInitialize(params) {
  editorHost.initialize(params || {});
}

async function __novaInvokeProvider(params) {
  return editorHost.invokeProvider(params || {});
}


const NotebookCellKind = { Markup: 1, Code: 2 };
const NotebookCellStatusBarAlignment = { Left: 1, Right: 2 };
const NotebookCellExecutionState = { Idle: 1, Pending: 2, Executing: 3 };
const NotebookCellRunState = { Running: 1, Idle: 2, Success: 3, Error: 4 };
const NotebookDocumentChangeReason = { Undo: 1, Redo: 2 };
const NotebookEditorRevealType = { Default: 0, InCenter: 1, InCenterIfOutsideViewport: 2, AtTop: 3 };
const ChatResultFeedbackKind = { Unhelpful: 0, Helpful: 1 };
const ChatVariableLevel = { Short: 1, Medium: 2, Full: 3 };
const CommentMode = { Editing: 0, Preview: 1 };
const CommentThreadCollapsibleState = { Collapsed: 0, Expanded: 1 };
const CommentThreadState = { Unresolved: 0, Resolved: 1 };
const CommentThreadRevealOptionsFocus = { First: 0, Last: 1 };
const CompletionTriggerKind = { Invoke: 0, TriggerCharacter: 1, TriggerForIncompleteCompletions: 2 };
const CompletionItemTag = { Deprecated: 1 };
const CompletionItemInsertTextRule = { None: 0, KeepWhitespace: 1, InsertAsSnippet: 4 };
const SignatureHelpTriggerKind = { Invoke: 1, TriggerCharacter: 2, ContentChange: 3 };
const SymbolTag = { Deprecated: 1 };
const CodeActionTriggerKind = { Invoke: 1, Automatic: 2 };
const CodeActionReason = { Invoke: 1, Automatic: 2, SourceFixAll: 3, SourceOrganizeImports: 4 };
const TextDocumentChangeReason = { Undo: 1, Redo: 2 };
const TextEditorCursorStyle = { Line: 1, Block: 2, Underline: 3, LineThin: 4, BlockOutline: 5, UnderlineThin: 6 };
const TextEditorLineNumbersStyle = { Off: 0, On: 1, Relative: 2 };
const TextEditorClickModifier = { Alt: 1, CtrlCmd: 2 };
const InlayHintKind = { Type: 1, Parameter: 2 };
const InlineCompletionTriggerKind = { Invoke: 0, Automatic: 1 };
const TerminalLocation = { Panel: 1, Editor: 2 };
const TerminalShellType = { sh: 'sh', bash: 'bash', zsh: 'zsh', fish: 'fish', pwsh: 'pwsh', powershell: 'powershell', cmd: 'cmd', gitbash: 'gitbash', csh: 'csh', ksh: 'ksh' };
const EnvironmentVariableMutability = { Mutable: 1, Workspace: 2 };
const TaskRevealKind = { Always: 1, Silent: 2, Never: 3 };
const TaskPanelKind = { Shared: 1, Dedicated: 2, New: 3 };
const TreeItemCheckboxState = { Unchecked: 0, Checked: 1 };
const TreeItemSelectionState = { Unselected: 0, Selected: 1 };
const FileSystemProviderCapabilities = {
  FileReadWrite: 1,
  FileReadonly: 2,
  FileOpenReadWriteClose: 4,
  DiskFileReadWriteClose: 8,
  FileFolderCopy: 16,
  FileRealpath: 32,
  PathCaseSensitive: 64,
  PathCaseSensitiveExplicit: 128,
  PathCaseInsensitive: 256,
  PathCaseInsensitiveExplicit: 512,
  PathCaseSensitiveMask: 320,
  Trash: 1024,
};
const FileSystemProviderErrorCode = {
  FileNotFound: 'FileNotFound',
  FileExists: 'FileExists',
  FileNotADirectory: 'FileNotADirectory',
  FileIsADirectory: 'FileIsADirectory',
  NoPermissions: 'NoPermissions',
  Unavailable: 'Unavailable',
  EntryNotADirectory: 'EntryNotADirectory',
  EntryIsADirectory: 'EntryIsADirectory',
  EntryExists: 'EntryExists',
  EntryNotFound: 'EntryNotFound',
  Unknown: 'Unknown',
};
const DocumentDropOrPasteEditKind = class DocumentDropOrPasteEditKind {
  constructor(value) {
    this.value = String(value == null ? '' : value);
  }
  toString() {
    return this.value;
  }
  static Empty = new DocumentDropOrPasteEditKind('');
  static Text = new DocumentDropOrPasteEditKind('text');
  static Provider = new DocumentDropOrPasteEditKind('text');
  static URI = new DocumentDropOrPasteEditKind('uri');
};

class LocationLink {
  constructor(targetUri, targetRange, targetSelectionRange) {
    this.targetUri = targetUri;
    this.targetRange = targetRange;
    this.targetSelectionRange = targetSelectionRange;
    this.originSelectionRange = undefined;
  }
}

class DocumentLink {
  constructor(range, target) {
    this.range = range;
    this.target = target;
    this.tooltip = undefined;
  }
}

class Color {
  constructor(red, green, blue, alpha) {
    this.red = Number(red) || 0;
    this.green = Number(green) || 0;
    this.blue = Number(blue) || 0;
    this.alpha = alpha === undefined ? 1 : Number(alpha) || 0;
  }
}

class ColorInformation {
  constructor(range, color) {
    this.range = range;
    this.color = color;
  }
}

class ColorPresentation {
  constructor(label) {
    this.label = String(label == null ? '' : label);
    this.textEdit = undefined;
    this.additionalTextEdits = undefined;
  }
}

class FoldingRange {
  constructor(start, end, kind) {
    this.start = Number(start) || 0;
    this.end = Number(end) || 0;
    this.kind = kind;
  }
}

class SelectionRange {
  constructor(range, parent) {
    this.range = range;
    this.parent = parent;
  }
}

class InlayHintLabelPart {
  constructor(value) {
    this.value = String(value == null ? '' : value);
    this.tooltip = undefined;
    this.location = undefined;
    this.command = undefined;
  }
}

class InlayHint {
  constructor(position, label, kind) {
    this.position = position;
    this.label = label;
    this.kind = kind;
    this.tooltip = undefined;
    this.textEdits = undefined;
    this.paddingLeft = undefined;
    this.paddingRight = undefined;
  }
}

class CallHierarchyItem {
  constructor(kind, name, detail, uri, range, selectionRange) {
    this.kind = kind;
    this.name = name;
    this.detail = detail;
    this.uri = uri;
    this.range = range;
    this.selectionRange = selectionRange;
    this.tags = undefined;
  }
}

class CallHierarchyIncomingCall {
  constructor(from, fromRanges) {
    this.from = from;
    this.fromRanges = fromRanges || [];
  }
}

class CallHierarchyOutgoingCall {
  constructor(to, fromRanges) {
    this.to = to;
    this.fromRanges = fromRanges || [];
  }
}

class TypeHierarchyItem {
  constructor(kind, name, detail, uri, range, selectionRange) {
    this.kind = kind;
    this.name = name;
    this.detail = detail;
    this.uri = uri;
    this.range = range;
    this.selectionRange = selectionRange;
    this.tags = undefined;
  }
}

class LinkedEditingRanges {
  constructor(ranges, wordPattern) {
    this.ranges = ranges || [];
    this.wordPattern = wordPattern;
  }
}

class EvaluatableExpression {
  constructor(range, expression) {
    this.range = range;
    this.expression = expression;
  }
}

class InlineValueText {
  constructor(range, text) {
    this.range = range;
    this.text = String(text == null ? '' : text);
  }
}

class InlineValueVariableLookup {
  constructor(range, variableName, caseSensitiveLookup) {
    this.range = range;
    this.variableName = variableName;
    this.caseSensitiveLookup = caseSensitiveLookup !== false;
  }
}

class InlineValueEvaluatableExpression {
  constructor(range, expression) {
    this.range = range;
    this.expression = expression;
  }
}

class DataTransferItem {
  constructor(value, mimeType) {
    this.value = value;
    this.mimeType = String(mimeType == null ? 'text/plain' : mimeType);
  }
  asString() {
    return Promise.resolve(typeof this.value === 'string' ? this.value : this.value instanceof Uint8Array ? Buffer.from(this.value).toString('utf8') : String(this.value));
  }
  asFile() {
    return undefined;
  }
}

class DataTransfer {
  constructor() {
    this._items = new Map();
  }
  get(mimeType) {
    return this._items.get(mimeType);
  }
  set(mimeType, value) {
    this._items.set(mimeType, value);
  }
  forEach(callback, thisArg) {
    for (const [mime, item] of this._items) callback.call(thisArg, mime, item, this);
  }
  [Symbol.iterator]() {
    return this._items.entries();
  }
  static async fromString(value, mimeType) {
    const transfer = new DataTransfer();
    transfer.set(mimeType || 'text/plain', new DataTransferItem(value, mimeType || 'text/plain'));
    return transfer;
  }
}

class DocumentDropEdit {
  constructor(insertText, title, kind) {
    this.insertText = insertText;
    this.title = title;
    this.kind = kind;
    this.additionalEdit = undefined;
    this.yieldTo = undefined;
  }
}

class DocumentPasteEdit {
  constructor(insertText, title, kind) {
    this.insertText = insertText;
    this.title = title;
    this.kind = kind;
    this.additionalEdit = undefined;
    this.yieldTo = undefined;
  }
}

class ShellQuotedString {
  constructor(value, quoting) {
    this.value = String(value == null ? '' : value);
    this.quoting = quoting || ShellQuoting.Strong;
  }
}

const ShellQuoting = { Escape: 1, Strong: 2, Weak: 3 };

class ShellExecution {
  constructor(commandOrCommandLine, argsOrOptions, options) {
    if (typeof commandOrCommandLine === 'string' && (Array.isArray(argsOrOptions) || argsOrOptions === undefined)) {
      this.commandLine = commandOrCommandLine;
      this.command = undefined;
      this.args = undefined;
      this.options = options && typeof options === 'object' ? options : {};
    } else {
      this.command = commandOrCommandLine;
      this.args = Array.isArray(argsOrOptions) ? argsOrOptions : [];
      this.options = options && typeof options === 'object' ? options : {};
      this.commandLine = undefined;
    }
  }
}

class ProcessExecution {
  constructor(process, args, options) {
    this.process = process;
    this.args = args;
    this.options = options;
  }
}

class CustomExecution {
  constructor(callback) {
    this.callback = callback;
  }
}

class TaskGroup {
  constructor(id, label) {
    this.id = id;
    this.label = label;
    this.isDefault = undefined;
  }
  static Clean = new TaskGroup('clean', 'Clean');
  static Build = new TaskGroup('build', 'Build');
  static Rebuild = new TaskGroup('rebuild', 'Rebuild');
  static Test = new TaskGroup('test', 'Test');
}

class Task {
  constructor(definition, scope, name, source, execution, problemMatchers) {
    this.definition = definition || {};
    this.scope = scope;
    this.name = name;
    this.source = source;
    this.execution = execution;
    this.problemMatchers = problemMatchers;
    this.isBackground = false;
    this.group = undefined;
    this.presentationOptions = undefined;
    this.runOptions = undefined;
    this.detail = undefined;
    this.presentationOptions = {};
  }
}

class TaskDefinition {
  constructor(type, required, properties) {
    this.type = type;
    this.required = required || [];
    this.properties = properties || {};
  }
}

class DebugProtocolMessage {
  constructor() {
    this.seq = 0;
    this.type = '';
  }
}

class DebugProtocolBreakpoint {
  constructor(id, session) {
    this.id = id;
    this.session = session;
  }
}

class DebugSession {
  constructor(id, type, name, configuration) {
    this.id = id;
    this.type = type;
    this.name = name;
    this.configuration = configuration || {};
    this.workspaceFolder = workspaceFolders() && workspaceFolders()[0];
  }
  customRequest() {
    return Promise.reject(new Error('Debug session custom requests are not supported by Nova'));
  }
  getDebugProtocolBreakpoint() {
    return Promise.resolve(undefined);
  }
}

class DebugConfigurationProvider {
  provideDebugConfigurations() {}
  resolveDebugConfiguration(folder, config) {
    return config;
  }
  resolveDebugConfigurationWithSubstitutedVariables(folder, config) {
    return config;
  }
  provideDebugAdapter() {}
}

class DebugAdapterDescriptorFactory {
  createDebugAdapterDescriptor(session, executable) {
    return executable;
  }
}

class DebugAdapterTrackerFactory {
  createDebugAdapterTracker(session) {
    return undefined;
  }
}

class DebugAdapterTracker {
  onWillStartSession() {}
  onWillReceiveMessage(message) {}
  onDidSendMessage(message) {}
  onWillStopSession() {}
  onError(error) {}
  onExit(code, signal) {}
}

class SourceControl {
  constructor(id, label, rootUri) {
    this.id = id;
    this.label = label;
    this.rootUri = rootUri;
    this.inputBox = { value: '', placeholder: '', visible: true, enabled: true, show() {}, hide() {} };
    this.statusBarCommands = [];
    this.quickDiffProvider = undefined;
    this.acceptInputCommand = undefined;
    this.contextValue = '';
  }
  createResourceGroup(id, label) {
    return new SourceControlResourceGroup(id, label);
  }
  dispose() {}
}

class SourceControlResourceGroup {
  constructor(id, label) {
    this.id = id;
    this.label = label;
    this.resourceStates = [];
    this.hideWhenEmpty = false;
  }
  dispose() {}
}

class SourceControlResourceState {
  constructor(resourceUri, decorations, command, contextValue) {
    this.resourceUri = resourceUri;
    this.decorations = decorations;
    this.command = command;
    this.contextValue = contextValue;
  }
}

class SourceControlInputBox {
  constructor() {
    this.value = '';
    this.placeholder = '';
    this.visible = true;
    this.enabled = true;
  }
  show() {}
  hide() {}
}

class QuickDiffProvider {
  provideOriginalResource(uri, token) {
    return Promise.resolve(undefined);
  }
}

class AuthenticationSession {
  constructor(id, accessToken, account, scopes) {
    this.id = id;
    this.accessToken = accessToken;
    this.account = account;
    this.scopes = scopes || [];
  }
}

class AuthenticationSessionAccountInformation {
  constructor(id, label) {
    this.id = id;
    this.label = label;
  }
}

class AuthenticationProviderAuthenticationSessionsChangeEvent {
  constructor(added, removed, changed) {
    this.added = added || [];
    this.removed = removed || [];
    this.changed = changed || [];
  }
}

class AuthenticationProviderOptions {
  constructor(supportsMultipleAccounts) {
    this.supportsMultipleAccounts = !!supportsMultipleAccounts;
  }
}

class AuthenticationSessionsChangeEvent {
  constructor(provider, added, removed, changed) {
    this.provider = provider;
    this.accounts = [...new Set((added || []).concat(changed || []).map((session) => session.account))];
    this.added = added || [];
    this.removed = removed || [];
    this.changed = changed || [];
  }
}

class AuthenticationProvider {
  getSessions(scopes, options) {
    void scopes;
    void options;
    return Promise.resolve([]);
  }
  createSession(scopes) {
    return Promise.reject(new Error(`Authentication provider does not implement createSession for ${scopes}`));
  }
  removeSession() {
    return Promise.reject(new Error('Authentication provider does not implement removeSession'));
  }
}

class ChatParticipant {
  constructor(id, handler) {
    this.id = id;
    this.name = id;
    this.fullName = id;
    this.description = '';
    this.iconPath = undefined;
    this.isDefault = false;
    this.history = [];
    this.request = handler;
  }
  dispose() {}
}

class ChatRequest {
  constructor(prompt, command, references, sessionId, toolInvocationToken) {
    this.prompt = String(prompt == null ? '' : prompt);
    this.command = command;
    this.references = references || [];
    this.sessionId = sessionId;
    this.toolReferences = [];
    this.toolInvocationToken = toolInvocationToken;
  }
}

class ChatContext {
  constructor(history, yieldRequest) {
    this.history = history || [];
    this.yieldRequest = yieldRequest;
  }
}

class ChatResponseStream {
  markdown(value) {
    this._sink && this._sink.markdown(value);
  }
  progress(value) {
    this._sink && this._sink.progress(value);
  }
  anchor(value, title) {
    this._sink && this._sink.anchor(value, title);
  }
  button(value) {
    this._sink && this._sink.button(value);
  }
  filetree(value) {
    this._sink && this._sink.filetree(value);
  }
  reference(value) {
    this._sink && this._sink.reference(value);
  }
  push(part) {
    this._sink && this._sink.push(part);
  }
  confirmation(title, message) {
    this._sink && this._sink.confirmation(title, message);
  }
}

class ChatResult {
  constructor(metadata) {
    this.metadata = metadata || {};
  }
}

class ChatResultFeedback {
  constructor(result, kind) {
    this.result = result;
    this.kind = kind;
  }
}

class ChatResultFeedbackKindConstants {
  static Unhelpful = ChatResultFeedbackKind.Unhelpful;
  static Helpful = ChatResultFeedbackKind.Helpful;
}

class TestItem {
  constructor(id, label) {
    this.id = String(id == null ? '' : id);
    this.label = String(label == null ? '' : label);
    this.description = undefined;
    this.sortText = undefined;
    this.uri = undefined;
    this.range = undefined;
    this.canResolveChildren = false;
    this.busy = false;
    this.tags = undefined;
    this.error = undefined;
    this.parent = undefined;
    this.children = undefined;
  }
}

class TestRunProfile {
  constructor(label, kind, runHandler) {
    this.label = label;
    this.kind = kind;
    this.runHandler = runHandler;
    this.isDefault = false;
    this.configureHandler = undefined;
  }
  dispose() {}
}

class TestRun {
  enqueued() {}
  started() {}
  passed() {}
  failed() {}
  skipped() {}
  errored() {}
  appendOutput() {}
  end() {}
}

class TestController {
  constructor(id, label) {
    this.id = id;
    this.label = label;
    this.items = undefined;
    this.resolveHandler = undefined;
    this.refreshHandler = undefined;
  }
  createTestItem(id, label, uri) {
    const item = new TestItem(id, label);
    item.uri = uri;
    return item;
  }
  createRunProfile(profileId, label, kind, runHandler, isDefault, tag, supportsContinuousRun) {
    const profile = new TestRunProfile(label, kind, runHandler);
    profile.id = profileId;
    profile.isDefault = !!isDefault;
    profile.tag = tag;
    profile.supportsContinuousRun = !!supportsContinuousRun;
    return profile;
  }
  createTestRun() {
    return new TestRun();
  }
  invalidateTestResults() {}
  dispose() {}
}

class NotebookCell {
  constructor(notebook, index, document, kind) {
    this.notebook = notebook;
    this.index = index;
    this.document = document;
    this.kind = kind;
    this.outputs = [];
    this.metadata = {};
    this.executionSummary = undefined;
  }
}

class NotebookDocument {
  constructor(uri, notebookType, version, cells, metadata) {
    this.uri = uri;
    this.notebookType = notebookType;
    this.version = version || 1;
    this.cells = cells || [];
    this.metadata = metadata || {};
    this.isDirty = false;
    this.isClosed = false;
    this.isUntitled = false;
    this.fileName = uri && uri.fsPath ? uri.fsPath : '';
  }
  cellAt(index) {
    return this.cells[index];
  }
  getCells() {
    return this.cells;
  }
}

class NotebookCellExecution {
  constructor(cell, token) {
    this.cell = cell;
    this.token = token;
    this.executionOrder = undefined;
  }
  async start() {}
  async end() {}
  async clearOutput() {}
  async replaceOutput() {}
  async appendOutput() {}
  async replaceOutputItems() {}
  async appendOutputItems() {}
}

class NotebookController {
  constructor(id, notebookType, label) {
    this.id = id;
    this.notebookType = notebookType;
    this.label = label;
    this.description = '';
    this.detail = '';
    this.supportsExecutionOrder = false;
    this.supportedLanguages = undefined;
    this.executeHandler = undefined;
    this.interruptHandler = undefined;
    this.onDidChangeSelectedNotebooks = new EventEmitter().event;
  }
  createNotebookCellExecution(cell) {
    return new NotebookCellExecution(cell, new CancellationTokenSource().token);
  }
  updateNotebookDocuments() {}
  dispose() {}
}

class NotebookSerializer {
  deserializeNotebook() {
    return Promise.resolve(new NotebookData([], {}));
  }
  serializeNotebook() {
    return Promise.resolve(new Uint8Array());
  }
}

class NotebookCellStatusBarItem {
  constructor(text, alignment) {
    this.text = String(text == null ? '' : text);
    this.alignment = alignment === NotebookCellStatusBarAlignment.Right ? NotebookCellStatusBarAlignment.Right : NotebookCellStatusBarAlignment.Left;
    this.command = undefined;
    this.tooltip = undefined;
    this.accessibilityInformation = undefined;
    this.priority = undefined;
  }
  show() {}
  hide() {}
  dispose() {}
}

class NotebookCellStatusBarItemProvider {
  provideCellStatusBarItems() {
    return undefined;
  }
}

class TerminalShellIntegration {
  constructor(cwd) {
    this.cwd = cwd;
    this.env = {};
  }
  executeCommand() {}
}

class TerminalShellExecutionCommand {
  constructor(value, confidence, isTrusted) {
    this.value = String(value == null ? '' : value);
    this.confidence = confidence === undefined ? 2 : confidence;
    this.isTrusted = isTrusted !== false;
  }
}

class TerminalShellExecutionStartEvent {
  constructor(terminal, execution) {
    this.terminal = terminal;
    this.execution = execution;
  }
}

class TerminalShellExecutionEndEvent {
  constructor(terminal, execution, exitCode) {
    this.terminal = terminal;
    this.execution = execution;
    this.exitCode = exitCode;
  }
}

class TerminalProfile {
  constructor(options) {
    this.options = options;
  }
}

class TerminalProfileProvider {
  provideTerminalProfile(token) {
    void token;
    return Promise.resolve(undefined);
  }
}

class TerminalOptions {
  constructor(name, shellPath, shellArgs) {
    this.name = name;
    this.shellPath = shellPath;
    this.shellArgs = shellArgs;
  }
}

class TextDocumentContentProvider {
  provideTextDocumentContent(uri, token) {
    void uri;
    void token;
    return '';
  }
}

class FileSystemProvider {
  watch() {
    return new Disposable(() => {});
  }
  stat() {
    return Promise.reject(FileSystemError.Unavailable());
  }
  readDirectory() {
    return Promise.reject(FileSystemError.Unavailable());
  }
  createDirectory() {
    return Promise.reject(FileSystemError.NoPermissions());
  }
  readFile() {
    return Promise.reject(FileSystemError.FileNotFound());
  }
  writeFile() {
    return Promise.reject(FileSystemError.NoPermissions());
  }
  delete() {
    return Promise.reject(FileSystemError.NoPermissions());
  }
  rename() {
    return Promise.reject(FileSystemError.NoPermissions());
  }
  copy() {
    return Promise.reject(FileSystemError.NoPermissions());
  }
}

class UriHandler {
  handleUri(uri) {
    void uri;
  }
}

class WebviewPanel {
  constructor(viewType, title, webview, options) {
    this.viewType = viewType;
    this.title = title;
    this.webview = webview;
    this.options = options;
    this.iconPath = undefined;
  }
  reveal() {}
  onDidDispose() {
    return new Disposable(() => {});
  }
  onDidChangeViewState() {
    return new Disposable(() => {});
  }
  dispose() {}
}

class WebviewView {
  constructor() {
    this.viewType = '';
    this.title = undefined;
    this.description = undefined;
    this.webview = undefined;
  }
  show() {}
  onDidChangeVisibility() {
    return new Disposable(() => {});
  }
  onDidDispose() {
    return new Disposable(() => {});
  }
}

class WebviewPanelSerializer {
  deserializeWebviewPanel() {
    return Promise.resolve();
  }
}

class WebviewViewProvider {
  resolveWebviewView() {}
}

class CustomEditorProvider {
  openCustomDocument() {
    return Promise.reject(new Error('openCustomDocument must be implemented'));
  }
  resolveCustomEditor() {}
  saveCustomDocument() {
    return Promise.resolve(true);
  }
  saveCustomDocumentAs() {
    return Promise.resolve(true);
  }
  revertCustomDocument() {
    return Promise.resolve(true);
  }
  backupCustomDocument() {
    return Promise.resolve({ id: '', delete() {} });
  }
}

class CustomReadonlyEditorProvider {
  openCustomDocument() {
    return Promise.reject(new Error('openCustomDocument must be implemented'));
  }
  resolveCustomEditor() {}
}

class TreeItemLabel {
  constructor(label, highlights) {
    this.label = String(label == null ? '' : label);
    this.highlights = highlights;
  }
}

class TreeDataProvider {
  getTreeItem(element) {
    return element;
  }
  getChildren() {
    return Promise.resolve([]);
  }
  onDidChangeTreeData() {
    return new Disposable(() => {});
  }
}

class TreeView {
  constructor() {
    this.visible = true;
    this.selection = [];
    this.onDidExpandElement = new EventEmitter().event;
    this.onDidCollapseElement = new EventEmitter().event;
    this.onDidChangeSelection = new EventEmitter().event;
    this.onDidChangeVisibility = new EventEmitter().event;
    this.onDidChangeCheckboxState = new EventEmitter().event;
  }
  reveal() {
    return Promise.resolve();
  }
  dispose() {}
}

class Comment {
  constructor(body, mode, author) {
    this.body = body;
    this.mode = mode === undefined ? CommentMode.Editing : mode;
    this.author = author || { name: '' };
    this.contextValue = undefined;
    this.label = undefined;
    this.timestamp = undefined;
  }
}

class CommentReply {
  constructor(author, body) {
    this.author = author;
    this.body = body;
    this.mode = CommentMode.Editing;
    this.contextValue = undefined;
  }
}

class CommentThread {
  constructor(uri, range, comments) {
    this.uri = uri;
    this.range = range;
    this.comments = comments || [];
    this.collapsibleState = undefined;
    this.canReply = true;
    this.contextValue = undefined;
    this.label = undefined;
    this.state = undefined;
    this.context = undefined;
  }
  dispose() {}
}

class CommentController {
  constructor(id, label) {
    this.id = id;
    this.label = label;
    this.options = undefined;
    this.commentingRangeProvider = undefined;
    this.onDidCreateCommentThread = new EventEmitter().event;
    this._threads = [];
  }
  createCommentThread(uri, range, comments) {
    const thread = new CommentThread(uri, range, comments);
    this._threads.push(thread);
    return thread;
  }
  dispose() {}
}

const comments = {
  createCommentController(id, label) {
    return new CommentController(String(id == null ? '' : id), String(label == null ? '' : label));
  },
};

const portsEmitter = new EventEmitter();
const ports = {
  onDidChange: portsEmitter.event,
  get resolvedPorts() {
    return [];
  },
  get attributesKnown() {
    return false;
  },
  async resolve() {
    return undefined;
  },
  async forward() {},
  async unforward() {},
};

const version = '1.144.0';


const DebugConfigurationProviderTriggerKind = {
  Initial: 1,
  Dynamic: 2,
};

const DebugConsoleMode = {
  Separate: 0,
  MergeWithParent: 1,
};

const DocumentPasteTriggerKind = {
  Automatic: 0,
  PasteAs: 1,
};

const EnvironmentVariableMutatorType = {
  Replace: 1,
  Append: 2,
  Prepend: 3,
};

const FilePermission = {
  Readonly: 1,
};

const FoldingRangeKind = {
  Comment: 1,
  Imports: 2,
  Region: 3,
};

const IndentAction = {
  None: 0,
  Indent: 1,
  IndentOutdent: 2,
  Outdent: 3,
};

const InputBoxValidationSeverity = {
  Info: 1,
  Warning: 2,
  Error: 3,
};

const LanguageModelChatMessageRole = {
  User: 1,
  Assistant: 2,
};

const LanguageModelChatToolMode = {
  Auto: 1,
  Required: 2,
};

const LogLevel = {
  Off: 0,
  Trace: 1,
  Debug: 2,
  Info: 3,
  Warning: 4,
  Error: 5,
};

const NotebookControllerAffinity = {
  Default: 1,
  Preferred: 2,
};

const QuickInputButtonLocation = {
  Title: 1,
  Inline: 2,
  Input: 3,
};

const QuickInputButtons = {
  Back: { iconPath: new ThemeIcon('arrow-left'), tooltip: 'Back' },
};

const SyntaxTokenType = {
  Other: 0,
  Comment: 1,
  String: 2,
  RegEx: 3,
};

const TerminalShellExecutionCommandLineConfidence = {
  Low: 0,
  Medium: 1,
  High: 2,
};

const TimelineTriggerKind = {
  Invoke: 1,
  Automatic: 2,
};

class Breakpoint {
  constructor(enabled, condition, hitCondition, logMessage) {
    this.id = 'bp' + String(nextTestRun++) + '-' + String(Date.now());
    this.enabled = enabled !== false;
    this.condition = condition;
    this.hitCondition = hitCondition;
    this.logMessage = logMessage;
  }
}

class SourceBreakpoint extends Breakpoint {
  constructor(location, enabled, condition, hitCondition, logMessage) {
    super(enabled, condition, hitCondition, logMessage);
    this.location = location;
  }
}

class FunctionBreakpoint extends Breakpoint {
  constructor(functionName, enabled, condition, hitCondition, logMessage) {
    super(enabled, condition, hitCondition, logMessage);
    this.functionName = String(functionName == null ? '' : functionName);
  }
}

class DebugAdapterNamedPipeServer {
  constructor(pathValue) {
    this.path = String(pathValue == null ? '' : pathValue);
  }
}

class DebugStackFrame {
  constructor(session, threadId, frameId) {
    this.session = session;
    this.threadId = Number(threadId) || 0;
    this.frameId = Number(frameId) || 0;
  }
}

class DebugThread {
  constructor(session, threadId) {
    this.session = session;
    this.threadId = Number(threadId) || 0;
  }
}

class FileDecoration {
  constructor(badge, tooltip, color) {
    this.badge = badge;
    this.tooltip = tooltip;
    this.color = color;
    this.propagate = false;
  }
}

class InlineCompletionItem {
  constructor(insertText, range, command) {
    this.insertText = insertText;
    this.range = range;
    this.command = command;
    this.filterText = undefined;
  }
}

class InlineCompletionList {
  constructor(items) {
    this.items = Array.isArray(items) ? items : [];
  }
}

class LanguageModelTextPart {
  constructor(value) {
    this.value = String(value == null ? '' : value);
  }
}

class LanguageModelDataPart {
  constructor(data, mimeType) {
    this.data = data instanceof Uint8Array ? data : new Uint8Array(data || []);
    this.mimeType = String(mimeType == null ? '' : mimeType);
  }
  static image(data, mime) {
    return new LanguageModelDataPart(data, mime);
  }
  static json(value, mime) {
    const encoded = new TextEncoder().encode(JSON.stringify(value));
    return new LanguageModelDataPart(encoded, mime || 'application/json');
  }
  static text(value, mime) {
    const encoded = new TextEncoder().encode(String(value == null ? '' : value));
    return new LanguageModelDataPart(encoded, mime || 'text/plain');
  }
}

class LanguageModelPromptTsxPart {
  constructor(value) {
    this.value = value;
  }
}

class LanguageModelToolCallPart {
  constructor(callId, name, input) {
    this.callId = String(callId == null ? '' : callId);
    this.name = String(name == null ? '' : name);
    this.input = input && typeof input === 'object' ? input : {};
  }
}

class LanguageModelToolResultPart {
  constructor(callId, content) {
    this.callId = String(callId == null ? '' : callId);
    this.content = Array.isArray(content) ? content : [];
  }
}

class LanguageModelToolResult {
  constructor(content) {
    this.content = Array.isArray(content) ? content : [];
  }
}

class LanguageModelChatMessage {
  constructor(role, content, name) {
    this.role = role === LanguageModelChatMessageRole.Assistant ? LanguageModelChatMessageRole.Assistant : LanguageModelChatMessageRole.User;
    if (typeof content === 'string') this.content = [new LanguageModelTextPart(content)];
    else this.content = Array.isArray(content) ? content : [];
    this.name = name;
  }
  static User(content, name) {
    return new LanguageModelChatMessage(LanguageModelChatMessageRole.User, content, name);
  }
  static Assistant(content, name) {
    return new LanguageModelChatMessage(LanguageModelChatMessageRole.Assistant, content, name);
  }
}

class LanguageModelError extends Error {
  constructor(message, code) {
    super(message == null ? '' : String(message));
    this.name = 'LanguageModelError';
    this.code = String(code == null ? 'Unknown' : code);
  }
  static NoPermissions(message) {
    return new LanguageModelError(message || 'No permissions for the language model', 'NoPermissions');
  }
  static Blocked(message) {
    return new LanguageModelError(message || 'The language model request was blocked', 'Blocked');
  }
  static NotFound(message) {
    return new LanguageModelError(message || 'The language model was not found', 'NotFound');
  }
}

class McpHttpServerDefinition {
  constructor(label, uri, headers, version) {
    this.label = String(label == null ? '' : label);
    this.uri = uri;
    this.headers = headers && typeof headers === 'object' ? { ...headers } : {};
    this.version = version;
  }
}

class McpStdioServerDefinition {
  constructor(label, command, args, env, version) {
    this.label = String(label == null ? '' : label);
    this.cwd = undefined;
    this.command = String(command == null ? '' : command);
    this.args = Array.isArray(args) ? args.map((arg) => String(arg)) : [];
    this.env = env && typeof env === 'object' ? { ...env } : {};
    this.version = version;
  }
}

class SemanticTokensLegend {
  constructor(tokenTypes, tokenModifiers) {
    this.tokenTypes = Array.isArray(tokenTypes) ? tokenTypes.map(String) : [];
    this.tokenModifiers = Array.isArray(tokenModifiers) ? tokenModifiers.map(String) : [];
  }
}

class SemanticTokens {
  constructor(data, resultId) {
    this.data = data instanceof Uint32Array ? data : new Uint32Array(data || []);
    this.resultId = resultId;
  }
}

class SemanticTokensBuilder {
  constructor(legend) {
    this._legend = legend;
    this._data = [];
    this._prevLine = 0;
    this._prevChar = 0;
  }
  push(lineOrRange, charOrType, lengthOrModifiers, tokenType, tokenModifiers) {
    let line;
    let char;
    let length;
    let type;
    let modifiers;
    if (lineOrRange instanceof Range) {
      line = lineOrRange.start.line;
      char = lineOrRange.start.character;
      length = Math.max(0, lineOrRange.end.line === line ? lineOrRange.end.character - lineOrRange.start.character : 0);
      const types = this._legend && Array.isArray(this._legend.tokenTypes) ? this._legend.tokenTypes : [];
      const modifierTypes = this._legend && Array.isArray(this._legend.tokenModifiers) ? this._legend.tokenModifiers : [];
      type = types.indexOf(String(charOrType));
      if (type < 0) return;
      modifiers = 0;
      if (Array.isArray(lengthOrModifiers)) {
        for (const modifier of lengthOrModifiers) {
          const index = modifierTypes.indexOf(String(modifier));
          if (index >= 0 && index < 31) modifiers |= 1 << index;
        }
      }
    } else {
      line = Number(lineOrRange) || 0;
      char = Number(charOrType) || 0;
      length = Math.max(0, Number(lengthOrModifiers) || 0);
      type = Number(tokenType) || 0;
      modifiers = Number(tokenModifiers) || 0;
    }
    const deltaLine = line - this._prevLine;
    if (deltaLine < 0) return;
    const deltaChar = deltaLine === 0 ? char - this._prevChar : char;
    if (deltaChar < 0) return;
    this._data.push(deltaLine, deltaChar, length, type, modifiers);
    this._prevLine = line;
    this._prevChar = char;
  }
  build(resultId) {
    return new SemanticTokens(Uint32Array.from(this._data), resultId);
  }
}

class SemanticTokensEdit {
  constructor(start, deleteCount, data) {
    this.start = Number(start) || 0;
    this.deleteCount = Number(deleteCount) || 0;
    this.data = data instanceof Uint32Array ? data : data === undefined ? undefined : new Uint32Array(data);
  }
}

class SemanticTokensEdits {
  constructor(edits, resultId) {
    this.edits = Array.isArray(edits) ? edits : [];
    this.resultId = resultId;
  }
}

class SnippetTextEdit {
  constructor(range, snippet) {
    this.range = range;
    this.snippet = snippet instanceof SnippetString ? snippet : new SnippetString(String(snippet == null ? '' : snippet));
    this.keepWhitespace = undefined;
  }
  static replace(range, snippet) {
    return new SnippetTextEdit(range, snippet);
  }
  static insert(position, snippet) {
    return new SnippetTextEdit(new Range(position, position), snippet);
  }
}

class BranchCoverage {
  constructor(executed, location, label) {
    this.executed = executed;
    this.location = location;
    this.label = label;
  }
}

class StatementCoverage {
  constructor(executed, location, branches) {
    this.executed = executed;
    this.location = location;
    this.branches = Array.isArray(branches) ? branches : [];
  }
}

class DeclarationCoverage {
  constructor(name, executed, location) {
    this.name = String(name == null ? '' : name);
    this.executed = executed;
    this.location = location;
  }
}

class TestCoverageCount {
  constructor(covered, total) {
    this.covered = Number(covered) || 0;
    this.total = Number(total) || 0;
  }
}

class FileCoverage {
  constructor(uri, statementCoverage, branchCoverage, declarationCoverage, includesTests) {
    this.uri = uri;
    this.statementCoverage = statementCoverage;
    this.branchCoverage = branchCoverage;
    this.declarationCoverage = declarationCoverage;
    this.includesTests = includesTests;
  }
  static fromDetails(uri, details) {
    const list = Array.isArray(details) ? details : [];
    const statements = list.filter((detail) => detail instanceof StatementCoverage);
    const declarations = list.filter((detail) => detail instanceof DeclarationCoverage);
    const branches = [];
    for (const statement of statements) {
      for (const branch of Array.isArray(statement.branches) ? statement.branches : []) branches.push(branch);
    }
    const countExecuted = (entries) => entries.filter((entry) => Boolean(entry && entry.executed)).length;
    return new FileCoverage(
      uri,
      new TestCoverageCount(countExecuted(statements), statements.length),
      branches.length > 0 ? new TestCoverageCount(countExecuted(branches), branches.length) : undefined,
      declarations.length > 0 ? new TestCoverageCount(countExecuted(declarations), declarations.length) : undefined,
    );
  }
}

class TabInputText {
  constructor(uri) {
    this.uri = uri;
  }
}

class TabInputTextDiff {
  constructor(original, modified) {
    this.original = original;
    this.modified = modified;
  }
}

class TabInputCustom {
  constructor(uri, viewType) {
    this.uri = uri;
    this.viewType = String(viewType == null ? '' : viewType);
  }
}

class TabInputWebview {
  constructor(viewType) {
    this.viewType = String(viewType == null ? '' : viewType);
  }
}

class TabInputNotebook {
  constructor(uri, notebookType) {
    this.uri = uri;
    this.notebookType = String(notebookType == null ? '' : notebookType);
  }
}

class TabInputNotebookDiff {
  constructor(original, modified, notebookType) {
    this.original = original;
    this.modified = modified;
    this.notebookType = String(notebookType == null ? '' : notebookType);
  }
}

class TabInputTerminal {
  constructor() {}
}

class TelemetryTrustedValue {
  constructor(value) {
    this.value = value;
  }
}

class TerminalLink {
  constructor(startIndex, length, tooltip) {
    this.startIndex = Number(startIndex) || 0;
    this.length = Number(length) || 0;
    this.tooltip = tooltip;
  }
}

class TestMessageStackFrame {
  constructor(label, uri, position) {
    this.label = String(label == null ? '' : label);
    this.uri = uri;
    this.position = position;
  }
}

class TimelineItem {
  constructor(labelOrResource, timestamp) {
    this.timestamp = Number(timestamp) || 0;
    if (labelOrResource instanceof Uri) {
      this.resourceUri = labelOrResource;
    } else {
      this.label = String(labelOrResource == null ? '' : labelOrResource);
    }
    this.id = undefined;
    this.iconPath = undefined;
    this.description = undefined;
    this.tooltip = undefined;
    this.command = undefined;
    this.contextValue = undefined;
    this.accessibilityInformation = undefined;
  }
}

const l10n = {
  bundle: undefined,
  uri: undefined,
  t(messageOrOptions, ...args) {
    let message;
    let params;
    if (messageOrOptions && typeof messageOrOptions === 'object' && !Array.isArray(messageOrOptions)) {
      message = String(messageOrOptions.message == null ? '' : messageOrOptions.message);
      params = messageOrOptions.args;
    } else {
      message = String(messageOrOptions == null ? '' : messageOrOptions);
      if (args.length === 1 && args[0] && typeof args[0] === 'object' && !Array.isArray(args[0])) {
        params = args[0];
      } else {
        params = args;
      }
    }
    if (params && typeof params === 'object' && !Array.isArray(params)) {
      return message.replace(/\{([A-Za-z0-9_]+)\}/g, (match, key) =>
        Object.prototype.hasOwnProperty.call(params, key) ? String(params[key]) : match,
      );
    }
    if (Array.isArray(params) && params.length > 0) {
      return message.replace(/\{(\d+)\}/g, (match, index) => {
        const value = params[Number(index)];
        return value === undefined ? match : String(value);
      });
    }
    return message;
  },
};

module.exports = {
  version,
  BranchCoverage,
  Breakpoint,
  DebugAdapterNamedPipeServer,
  DebugConfigurationProviderTriggerKind,
  DebugConsoleMode,
  DebugStackFrame,
  DebugThread,
  DeclarationCoverage,
  DocumentPasteTriggerKind,
  EnvironmentVariableMutatorType,
  FileCoverage,
  FileDecoration,
  FilePermission,
  FoldingRangeKind,
  FunctionBreakpoint,
  IndentAction,
  InlineCompletionItem,
  InlineCompletionList,
  InputBoxValidationSeverity,
  LanguageModelChatMessage,
  LanguageModelChatMessageRole,
  LanguageModelChatToolMode,
  LanguageModelDataPart,
  LanguageModelError,
  LanguageModelPromptTsxPart,
  LanguageModelTextPart,
  LanguageModelToolCallPart,
  LanguageModelToolResult,
  LanguageModelToolResultPart,
  LogLevel,
  McpHttpServerDefinition,
  McpStdioServerDefinition,
  NotebookControllerAffinity,
  QuickInputButtonLocation,
  QuickInputButtons,
  SemanticTokens,
  SemanticTokensBuilder,
  SemanticTokensEdit,
  SemanticTokensEdits,
  SemanticTokensLegend,
  SnippetTextEdit,
  SourceBreakpoint,
  StatementCoverage,
  SyntaxTokenType,
  TabInputCustom,
  TabInputNotebook,
  TabInputNotebookDiff,
  TabInputTerminal,
  TabInputText,
  TabInputTextDiff,
  TabInputWebview,
  TelemetryTrustedValue,
  TerminalLink,
  TerminalShellExecutionCommandLineConfidence,
  TestCoverageCount,
  TestMessageStackFrame,
  TimelineItem,
  TimelineTriggerKind,
  l10n,
  Disposable,
  EventEmitter,
  CancellationTokenSource,
  CancellationError,
  Uri,
  RelativePattern,
  Position,
  Range,
  Selection,
  Location,
  LocationLink,
  DocumentHighlight,
  DocumentHighlightKind,
  Diagnostic,
  DiagnosticRelatedInformation,
  DiagnosticSeverity,
  DiagnosticTag,
  MarkdownString,
  SnippetString,
  ThemeColor,
  ThemeIcon,
  CompletionItem,
  CompletionItemKind,
  CompletionItemLabel: class CompletionItemLabel {
    constructor(label, detail, description) {
      this.label = label;
      this.detail = detail;
      this.description = description;
    }
  },
  CompletionItemTag,
  CompletionItemInsertTextRule,
  CompletionTriggerKind,
  CompletionList,
  Hover,
  ParameterInformation,
  SignatureInformation,
  SignatureHelp,
  SignatureHelpTriggerKind,
  DocumentSymbol,
  SymbolInformation,
  SymbolKind,
  SymbolTag,
  CodeAction,
  CodeActionKind,
  CodeActionTriggerKind,
  CodeActionReason,
  CodeLens,
  TextEdit,
  WorkspaceEdit,
  TreeItem,
  TreeItemLabel,
  TreeItemCollapsibleState,
  TreeItemCheckboxState,
  TreeItemSelectionState,
  TreeDataProvider,
  TreeView,
  FileType,
  FileChangeType,
  FileSystemError,
  FileSystemProvider,
  FileSystemProviderCapabilities,
  FileSystemProviderErrorCode,
  TextDocumentContentProvider,
  DocumentLink,
  Color,
  ColorInformation,
  ColorPresentation,
  FoldingRange,
  SelectionRange,
  InlayHint,
  InlayHintLabelPart,
  InlayHintKind,
  CallHierarchyItem,
  CallHierarchyIncomingCall,
  CallHierarchyOutgoingCall,
  TypeHierarchyItem,
  LinkedEditingRanges,
  EvaluatableExpression,
  InlineValueText,
  InlineValueVariableLookup,
  InlineValueEvaluatableExpression,
  InlineCompletionTriggerKind,
  DataTransfer,
  DataTransferItem,
  DocumentDropEdit,
  DocumentPasteEdit,
  DocumentDropOrPasteEditKind,
  ShellExecution,
  ShellQuotedString,
  ShellQuoting,
  ProcessExecution,
  CustomExecution,
  Task,
  TaskDefinition,
  TaskGroup,
  TaskScope,
  TaskRevealKind,
  TaskPanelKind,
  TerminalShellExecution,
  TerminalShellExecutionCommand,
  TerminalShellExecutionStartEvent,
  TerminalShellExecutionEndEvent,
  TerminalShellIntegration,
  TerminalProfile,
  TerminalProfileProvider,
  TerminalOptions,
  TerminalLocation,
  TerminalShellType,
  TerminalExitReason,
  UriHandler,
  ConfigurationTarget,
  StatusBarAlignment,
  ViewColumn,
  ProgressLocation,
  EndOfLine,
  ExtensionMode,
  ExtensionKind,
  UIKind,
  ColorThemeKind,
  QuickPickItemKind,
  TextDocumentSaveReason,
  TextDocumentChangeReason,
  TextEditorRevealType,
  TextEditorSelectionChangeKind,
  TextEditorCursorStyle,
  TextEditorLineNumbersStyle,
  TextEditorClickModifier,
  OverviewRulerLane,
  DecorationRangeBehavior,
  EnvironmentVariableMutability,
  LanguageStatusSeverity,
  DebugSession,
  DebugConfigurationProvider,
  DebugAdapterDescriptorFactory,
  DebugAdapterExecutable,
  DebugAdapterServer,
  DebugAdapterInlineImplementation,
  DebugAdapterTrackerFactory,
  DebugAdapterTracker,
  DebugProtocolMessage,
  DebugProtocolBreakpoint,
  SourceControl,
  SourceControlResourceGroup,
  SourceControlResourceState,
  SourceControlInputBox,
  QuickDiffProvider,
  AuthenticationProvider,
  AuthenticationSession,
  AuthenticationSessionAccountInformation,
  AuthenticationProviderAuthenticationSessionsChangeEvent,
  AuthenticationProviderOptions,
  AuthenticationSessionsChangeEvent,
  ChatParticipant,
  ChatRequest,
  ChatContext,
  ChatResponseStream,
  ChatResponseMarkdownPart,
  ChatResponseMarkdownWithVulnerabilitiesPart,
  ChatResponseProgressPart,
  ChatResponseAnchorPart,
  ChatResponseCommandButtonPart,
  ChatResponseReferencePart,
  ChatResponseFileTreePart,
  ChatResponseCodeblockUriPart,
  ChatResponseTextEditPart,
  ChatResponseNotebookEditPart,
  ChatResponseMovePart,
  ChatResponseWorkspaceEditPart,
  ChatResponseConfirmationPart,
  ChatRequestTurn,
  ChatResponseTurn,
  ChatFollowup,
  ChatReference,
  ChatResult,
  ChatResultFeedback,
  ChatResultFeedbackKind,
  ChatVariableLevel,
  NotebookData,
  NotebookCellData,
  NotebookCellOutput,
  NotebookCellOutputItem,
  NotebookRange,
  NotebookEdit,
  NotebookCellKind,
  NotebookCellStatusBarAlignment,
  NotebookCellExecutionState,
  NotebookCellRunState,
  NotebookDocumentChangeReason,
  NotebookEditorRevealType,
  NotebookCell,
  NotebookDocument,
  NotebookCellExecution,
  NotebookController,
  NotebookSerializer,
  NotebookCellStatusBarItem,
  NotebookCellStatusBarItemProvider,
  TestRunProfileKind,
  TestMessage,
  TestTag,
  TestRunRequest,
  TestItem,
  TestRunProfile,
  TestRun,
  TestController,
  Comment,
  CommentReply,
  CommentThread,
  CommentController,
  CommentMode,
  CommentThreadCollapsibleState,
  CommentThreadState,
  CommentThreadRevealOptionsFocus,
  workspace,
  window,
  commands,
  extensions,
  env,
  languages,
  debug,
  tasks,
  authentication,
  scm,
  chat,
  lm,
  notebooks,
  tests,
  comments,
  ports,
  __novaInitialize,
  __novaInvokeProvider,
  __novaTreeChildren,
  __novaResolveWebviewView,
  __novaProvideTasks,
  __novaResolveDebugConfiguration,
  __novaResolveDebugAdapter,
  __novaAdapterMessage,
  __novaExecuteNotebookCell,
  __novaHandleUri,
  __novaWebviewClosed,
  __novaWebviewMessage,
};
