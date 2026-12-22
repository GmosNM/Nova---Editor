'use strict';

const path = require('node:path');

function normalizeFsPath(value) {
  const text = String(value == null ? '' : value);
  if (process.platform !== 'win32') return text;
  if (text.startsWith('\\\\?\\UNC\\')) return `\\\\${text.slice(8)}`;
  if (text.startsWith('\\\\?\\')) return text.slice(4);
  return text;
}

function createEditorHost(deps) {
  const {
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
  } = deps;

  const suppliedEmitters = deps.emitters && typeof deps.emitters === 'object' ? deps.emitters : {};
  const emitterFor = (name) => (suppliedEmitters[name] ? suppliedEmitters[name] : new EventEmitter());
  const onDidChangeConfigurationEmitter = emitterFor('onDidChangeConfiguration');
  const onDidChangeWorkspaceFoldersEmitter = emitterFor('onDidChangeWorkspaceFolders');
  const onDidOpenTextDocumentEmitter = emitterFor('onDidOpenTextDocument');
  const onDidCloseTextDocumentEmitter = emitterFor('onDidCloseTextDocument');
  const onDidChangeTextDocumentEmitter = emitterFor('onDidChangeTextDocument');
  const onDidSaveTextDocumentEmitter = emitterFor('onDidSaveTextDocument');
  const onWillSaveTextDocumentEmitter = emitterFor('onWillSaveTextDocument');
  const onDidChangeActiveTextEditorEmitter = emitterFor('onDidChangeActiveTextEditor');
  const onDidChangeVisibleTextEditorsEmitter = emitterFor('onDidChangeVisibleTextEditors');
  const onDidChangeTextEditorSelectionEmitter = emitterFor('onDidChangeTextEditorSelection');
  const onDidChangeTextEditorVisibleRangesEmitter = emitterFor('onDidChangeTextEditorVisibleRanges');
  const onDidChangeTextEditorOptionsEmitter = emitterFor('onDidChangeTextEditorOptions');
  const onDidChangeTextEditorViewColumnEmitter = emitterFor('onDidChangeTextEditorViewColumn');
  const onDidGrantWorkspaceTrustEmitter = emitterFor('onDidGrantWorkspaceTrust');
  const onDidChangeDiagnosticsEmitter = emitterFor('onDidChangeDiagnostics');
  const onDidChangeWindowStateEmitter = emitterFor('onDidChangeWindowState');

  const liveDocs = new Map();
  const externalDocs = new Map();
  const editorStates = new Map();
  const editorObjects = new Map();
  const watchers = new Map();
  const providers = new Map();
  const progressTokens = new Map();
  const providerTokens = new Map();
  const diagnosticCollections = new Map();
  let nextWatcher = 1;
  let nextProvider = 1;
  let nextProgress = 1;
  let nextProviderToken = 1;
  let nextDiagnosticCollection = 1;
  let activePathKey = null;
  let visibleKeys = [];
  let providerCallSequence = 1;

  function transport() {
    return host.transport;
  }

  function notify(method, params) {
    if (host.transport) host.transport.notify(method, params);
  }

  function request(method, params) {
    return host.transport.request(method, params);
  }

  function delay(ms) {
    return new Promise((resolve) => setTimeout(resolve, ms));
  }

  async function requestPending(method, params) {
    const result = await request(method, params);
    if (result && typeof result === 'object' && typeof result.pendingId === 'string') {
      const pendingId = result.pendingId;
      for (;;) {
        const polled = await request('bridge.poll', { id: pendingId });
        if (polled && polled.pending === true) {
          await delay(20);
          continue;
        }
        if (polled && Object.prototype.hasOwnProperty.call(polled, 'value')) return polled.value;
        return null;
      }
    }
    if (result && typeof result === 'object' && Object.prototype.hasOwnProperty.call(result, 'value')) {
      return result.value;
    }
    return result;
  }

  function docKey(fsPath) {
    const resolved = path.resolve(normalizeFsPath(fsPath));
    return process.platform === 'win32' ? resolved.toLowerCase() : resolved;
  }

  function splitLines(text) {
    return String(text).split(/\r\n|\r|\n/);
  }

  function offsetAtText(content, lines, position) {
    const line = Math.max(0, Math.min(position.line, lines.length - 1));
    let offset = 0;
    for (let i = 0; i < line; i++) {
      offset += lines[i].length;
      const match = /\r\n|\r|\n/.exec(content.slice(offset));
      if (match && match.index === 0) offset += match[0].length;
    }
    return Math.min(content.length, offset + Math.max(0, position.character));
  }

  function createDocument(options) {
    const uri = options.uri;
    let content = String(options.text == null ? '' : options.text);
    let lines = splitLines(content);
    let version = typeof options.version === 'number' ? options.version : 1;
    let dirty = !!options.isDirty;
    let closed = !!options.isClosed;
    const document = {
      uri,
      fileName: uri.fsPath,
      isUntitled: !!options.isUntitled,
      languageId: options.languageId || languageIdForPath(uri.fsPath),
      get version() {
        return version;
      },
      get isDirty() {
        return dirty;
      },
      get isClosed() {
        return closed;
      },
      get eol() {
        return content.includes('\r\n') ? 2 : 1;
      },
      get lineCount() {
        return lines.length;
      },
      getText(range) {
        if (!range) return content;
        return content.slice(offsetAtText(content, lines, range.start), offsetAtText(content, lines, range.end));
      },
      lineAt(lineOrPosition) {
        const line = typeof lineOrPosition === 'number' ? lineOrPosition : lineOrPosition.line;
        const index = Math.max(0, Math.min(line, lines.length - 1));
        const lineText = lines[index];
        const range = new Range(index, 0, index, lineText.length);
        let rangeIncludingLineBreak = range;
        if (index < lines.length - 1) {
          rangeIncludingLineBreak = new Range(index, 0, index + 1, 0);
        }
        return {
          lineNumber: index,
          text: lineText,
          range,
          rangeIncludingLineBreak,
          firstNonWhitespaceCharacterIndex: lineText.search(/\S|$/),
          isEmptyOrWhitespace: lineText.trim().length === 0,
        };
      },
      offsetAt(position) {
        return offsetAtText(content, lines, position);
      },
      positionAt(offset) {
        let remaining = Math.max(0, Math.min(offset, content.length));
        for (let line = 0; line < lines.length; line++) {
          if (remaining <= lines[line].length) return new Position(line, remaining);
          remaining -= lines[line].length;
          const currentOffset = offsetAtText(content, lines, new Position(line, 0));
          const nextOffset = offsetAtText(content, lines, new Position(line + 1, 0));
          const newlineLength = Math.max(1, nextOffset - currentOffset - lines[line].length);
          if (remaining > 0) remaining = Math.max(0, remaining - newlineLength);
        }
        return new Position(lines.length - 1, lines[lines.length - 1].length);
      },
      validatePosition(position) {
        const line = Math.max(0, Math.min(Math.floor(Number(position.line) || 0), lines.length - 1));
        const character = Math.max(0, Math.min(Math.floor(Number(position.character) || 0), lines[line].length));
        return new Position(line, character);
      },
      validateRange(range) {
        return new Range(this.validatePosition(range.start), this.validatePosition(range.end));
      },
      getWordRangeAtPosition(position, regex) {
        const line = this.lineAt(position).text;
        const character = Math.min(Math.max(0, position.character), line.length);
        const pattern = regex instanceof RegExp ? regex : /[A-Za-z0-9_$]+/g;
        const flags = pattern.flags.includes('g') ? pattern.flags : `${pattern.flags}g`;
        const matcher = new RegExp(pattern.source, flags);
        let match;
        while ((match = matcher.exec(line))) {
          const start = match.index;
          const end = start + match[0].length;
          if (start <= character && character <= end) {
            return new Range(position.line, start, position.line, end);
          }
          if (start > character) break;
          if (match[0].length === 0) matcher.lastIndex++;
        }
        return undefined;
      },
      async save() {
        if (options.transient) return false;
        const saved = await requestPending('editor.saveDocument', { path: uri.fsPath });
        if (saved) dirty = false;
        return !!saved;
      },
      _setContent(text, nextVersion, nextDirty) {
        content = String(text == null ? '' : text);
        lines = splitLines(content);
        if (typeof nextVersion === 'number') version = nextVersion;
        if (typeof nextDirty === 'boolean') dirty = nextDirty;
      },
      _setVersion(nextVersion) {
        if (typeof nextVersion === 'number') version = nextVersion;
      },
      _setDirty(nextDirty) {
        dirty = !!nextDirty;
      },
      _setClosed(nextClosed) {
        closed = !!nextClosed;
      },
    };
    return document;
  }

  function createTransientDocument(data) {
    const uri = Uri.file(String((data && data.path) || ''));
    return createDocument({
      uri,
      text: data && typeof data.text === 'string' ? data.text : '',
      languageId: data && data.languageId ? String(data.languageId) : languageIdForPath(uri.fsPath),
      version: data && typeof data.version === 'number' ? data.version : 1,
      isDirty: !!(data && data.isDirty),
      transient: true,
    });
  }

  function positionDto(position) {
    return { line: Math.max(0, Number(position && position.line) || 0), character: Math.max(0, Number(position && position.character) || 0) };
  }

  function rangeDto(range) {
    return {
      start: positionDto(range && range.start ? range.start : new Position(0, 0)),
      end: positionDto(range && range.end ? range.end : new Position(0, 0)),
    };
  }

  function selectionDto(selection) {
    return {
      anchor: positionDto(selection && selection.anchor ? selection.anchor : new Position(0, 0)),
      active: positionDto(selection && selection.active ? selection.active : new Position(0, 0)),
    };
  }

  function rangeFromDto(dto) {
    const start = dto && dto.start ? dto.start : { line: 0, character: 0 };
    const end = dto && dto.end ? dto.end : start;
    return new Range(new Position(start.line, start.character), new Position(end.line, end.character));
  }

  function positionFromDto(dto) {
    return new Position(dto && dto.line, dto && dto.character);
  }

  function selectionFromDto(dto) {
    const anchor = positionFromDto(dto && dto.anchor);
    const active = positionFromDto(dto && dto.active);
    return new Selection(anchor, active);
  }

  function selectionFromState(state) {
    if (state && state.selection) return selectionFromDto(state.selection);
    return new Selection(new Position(0, 0), new Position(0, 0));
  }

  function selectionsFromState(state) {
    if (state && Array.isArray(state.selections) && state.selections.length > 0) {
      return state.selections.map(selectionFromDto);
    }
    return [selectionFromState(state)];
  }

  function fullRange(document) {
    const last = document.lineAt(document.lineCount - 1);
    return new Range(new Position(0, 0), new Position(document.lineCount - 1, last.text.length));
  }

  class TextEditorEdit {
    constructor(document) {
      this._document = document;
      this._ops = [];
    }

    replace(location, value) {
      if (location instanceof Range) {
        this._ops.push({ range: rangeDto(location), newText: String(value == null ? '' : value) });
      } else if (location && location.line !== undefined) {
        this._ops.push({ range: rangeDto(new Range(location, location)), newText: String(value == null ? '' : value) });
      } else {
        throw new TypeError('TextEditorEdit.replace expects a Range or Position');
      }
    }

    insert(location, value) {
      if (!location || location.line === undefined) throw new TypeError('TextEditorEdit.insert expects a Position');
      this._ops.push({ range: rangeDto(new Range(location, location)), newText: String(value == null ? '' : value) });
    }

    delete(location) {
      if (!(location instanceof Range)) throw new TypeError('TextEditorEdit.delete expects a Range');
      this._ops.push({ range: rangeDto(location), newText: '' });
    }

    setEndOfLine() {
      // Nova preserves the document's existing line ending.
    }
  }

  function createTextEditor(fsPath, state) {
    const document = liveDocs.get(docKey(fsPath)) || externalDocs.get(docKey(fsPath));
    if (!document) return undefined;
    const editor = {
      document,
      get selection() {
        const current = editorStates.get(docKey(fsPath));
        return selectionFromState(current);
      },
      set selection(selection) {
        setEditorSelections(fsPath, [selection]);
      },
      get selections() {
        const current = editorStates.get(docKey(fsPath));
        return selectionsFromState(current);
      },
      set selections(values) {
        if (!Array.isArray(values) || values.length === 0) return;
        setEditorSelections(fsPath, values);
      },
      get visibleRanges() {
        const current = editorStates.get(docKey(fsPath));
        if (current && Array.isArray(current.visibleRanges) && current.visibleRanges.length > 0) {
          return current.visibleRanges.map(rangeFromDto);
        }
        return [fullRange(document)];
      },
      get options() {
        const current = editorStates.get(docKey(fsPath));
        return {
          tabSize: current && current.tabSize ? current.tabSize : 4,
          insertSpaces: current && typeof current.insertSpaces === 'boolean' ? current.insertSpaces : true,
        };
      },
      set options(value) {
        if (!value || typeof value !== 'object') return;
        const key = docKey(fsPath);
        const current = editorStates.get(key) || { path: fsPath };
        if (typeof value.tabSize === 'number') current.tabSize = value.tabSize;
        if (typeof value.insertSpaces === 'boolean') current.insertSpaces = value.insertSpaces;
        editorStates.set(key, current);
        notify('editor/options', {
          path: fsPath,
          tabSize: current.tabSize || 4,
          insertSpaces: current.insertSpaces !== false,
        });
      },
      get viewColumn() {
        const current = editorStates.get(docKey(fsPath));
        return current && current.viewColumn ? current.viewColumn : 1;
      },
      async edit(callback) {
        if (typeof callback !== 'function') throw new TypeError('TextEditor.edit expects a callback');
        const edit = new TextEditorEdit(document);
        const result = callback(edit);
        if (result && typeof result.then === 'function') await result;
        if (edit._ops.length === 0) return true;
        const applied = await requestPending('editor.applyEdit', {
          edits: [{ path: fsPath, edits: edit._ops, version: document.version }],
        });
        return applied === true || (applied && applied.applied === true);
      },
      revealRange(range, revealType) {
        if (!(range instanceof Range)) return;
        notify('editor/reveal', {
          path: fsPath,
          range: rangeDto(range),
          revealType: typeof revealType === 'number' ? revealType : 0,
        });
      },
      setDecorations(typeOrKey, ranges) {
        const key = typeof typeOrKey === 'string' ? typeOrKey : typeOrKey && typeOrKey.key;
        if (!key) return;
        const items = Array.isArray(ranges) ? ranges : [];
        notify('editor.setDecorations', {
          key,
          path: fsPath,
          ranges: items.slice(0, 2000).map((item) => {
            if (item instanceof Range) return { range: rangeDto(item) };
            const range = item && item.range ? rangeFromDto(rangeDto(item.range)) : new Range(new Position(0, 0), new Position(0, 0));
            const hover = item && item.hoverMessage ? markdownText(item.hoverMessage) : '';
            return { range: rangeDto(range), hoverMessage: String(hover || '') };
          }),
        });
      },
      async insertSnippet() {
        return false;
      },
      show() {
        notify('editor.show', { path: fsPath });
      },
      hide() {},
    };
    return editor;
  }

  function editorForPath(fsPath) {
    const key = docKey(fsPath);
    if (!editorObjects.has(key)) {
      const state = editorStates.get(key);
      const editor = createTextEditor(fsPath, state);
      if (!editor) return undefined;
      editorObjects.set(key, editor);
    }
    return editorObjects.get(key);
  }

  function activeEditor() {
    if (!activePathKey) return undefined;
    const document = liveDocs.get(activePathKey);
    if (!document) return undefined;
    const state = editorStates.get(activePathKey);
    return editorForPath(state ? state.path : document.fileName);
  }

  function visibleEditors() {
    return visibleKeys
      .map((key) => {
        const state = editorStates.get(key);
        return state ? editorForPath(state.path) : undefined;
      })
      .filter(Boolean);
  }

  function setEditorSelections(fsPath, selections) {
    if (!Array.isArray(selections) || selections.length === 0) return;
    const key = docKey(fsPath);
    const current = editorStates.get(key) || { path: fsPath };
    current.selection = selectionDto(selections[0]);
    current.selections = selections.map(selectionDto);
    editorStates.set(key, current);
    notify('editor/setSelection', { path: fsPath, selections: current.selections });
  }

  function textDocuments() {
    const result = [];
    for (const doc of liveDocs.values()) {
      if (!doc.isClosed) result.push(doc);
    }
    for (const doc of externalDocs.values()) {
      if (!doc.isClosed && !liveDocs.has(docKey(doc.fileName))) result.push(doc);
    }
    return result;
  }

  function reset() {
    liveDocs.clear();
    externalDocs.clear();
    editorStates.clear();
    editorObjects.clear();
    for (const watcher of watchers.values()) {
      try {
        watcher.dispose();
      } catch (_) {
        // ignore
      }
    }
    watchers.clear();
    providers.clear();
    for (const collection of diagnosticCollections.values()) {
      try {
        collection.clear();
      } catch (_) {
        // ignore
      }
    }
    diagnosticCollections.clear();
    for (const cts of progressTokens.values()) {
      try {
        cts.cancel();
        cts.dispose();
      } catch (_) {
        // ignore
      }
    }
    progressTokens.clear();
    providerTokens.clear();
    activePathKey = null;
    visibleKeys = [];
  }

  function initialize(params) {
    reset();
    const docs = Array.isArray(params.documents) ? params.documents : [];
    for (const data of docs) {
      const fsPath = String((data && data.path) || '');
      if (!fsPath) continue;
      const uri = Uri.file(fsPath);
      const document = createDocument({
        uri,
        text: data.text || '',
        languageId: data.languageId || languageIdForPath(fsPath),
        version: typeof data.version === 'number' ? data.version : 1,
        isDirty: !!data.isDirty,
      });
      liveDocs.set(docKey(fsPath), document);
    }
    const editors = Array.isArray(params.editors) ? params.editors : [];
    for (const editor of editors) {
      const fsPath = String((editor && editor.path) || '');
      if (!fsPath) continue;
      const key = docKey(fsPath);
      editorStates.set(key, {
        path: fsPath,
        selection: editor.selection || { anchor: { line: 0, character: 0 }, active: { line: 0, character: 0 } },
        selections: Array.isArray(editor.selections) && editor.selections.length > 0
          ? editor.selections
          : [editor.selection || { anchor: { line: 0, character: 0 }, active: { line: 0, character: 0 } }],
        visibleRanges: Array.isArray(editor.visibleRanges) ? editor.visibleRanges : [],
        tabSize: typeof editor.tabSize === 'number' ? editor.tabSize : 4,
        insertSpaces: typeof editor.insertSpaces === 'boolean' ? editor.insertSpaces : true,
        viewColumn: typeof editor.viewColumn === 'number' ? editor.viewColumn : 1,
      });
    }
    const active = params.activePath ? String(params.activePath) : '';
    activePathKey = active && liveDocs.has(docKey(active)) ? docKey(active) : null;
    visibleKeys = editors
      .map((editor) => String((editor && editor.path) || ''))
      .filter((fsPath) => fsPath && liveDocs.has(docKey(fsPath)))
      .map(docKey);
    if (typeof params.focused === 'boolean' && windowState) windowState.focused = params.focused;
  }

  function handleDocumentNotification(method, params) {
    if (!params || typeof params !== 'object') return false;
    if (method === 'documents/open') {
      const fsPath = String(params.path || '');
      if (!fsPath) return true;
      const key = docKey(fsPath);
      const document = createDocument({
        uri: Uri.file(fsPath),
        text: params.text || '',
        languageId: params.languageId || languageIdForPath(fsPath),
        version: typeof params.version === 'number' ? params.version : 1,
        isDirty: !!params.isDirty,
      });
      liveDocs.set(key, document);
      externalDocs.delete(key);
      editorObjects.delete(key);
      onDidOpenTextDocumentEmitter.fire(document);
      return true;
    }
    if (method === 'documents/change') {
      const fsPath = String(params.path || '');
      const key = docKey(fsPath);
      const document = liveDocs.get(key);
      if (!document) return true;
      const text = typeof params.text === 'string' ? params.text : document.getText();
      document._setContent(text, params.version, typeof params.isDirty === 'boolean' ? params.isDirty : undefined);
      if (typeof params.languageId === 'string' && params.languageId) {
        // languageId is fixed on the TextDocument instance; keep the current one when unchanged.
      }
      const changes = Array.isArray(params.changes) && params.changes.length > 0
        ? params.changes.map((change) => ({
            range: change.range ? rangeFromDto(change.range) : fullRange(document),
            text: String(change.text == null ? '' : change.text),
          }))
        : [{ range: fullRange(document), text }];
      onDidChangeTextDocumentEmitter.fire({
        document,
        contentChanges: changes,
        reason: params.reason === undefined ? undefined : params.reason,
      });
      return true;
    }
    if (method === 'documents/save') {
      const fsPath = String(params.path || '');
      const document = liveDocs.get(docKey(fsPath));
      if (!document) return true;
      document._setDirty(false);
      if (typeof params.version === 'number') document._setVersion(params.version);
      onDidSaveTextDocumentEmitter.fire(document);
      return true;
    }
    if (method === 'documents/close') {
      const fsPath = String(params.path || '');
      const key = docKey(fsPath);
      const document = liveDocs.get(key);
      if (!document) return true;
      document._setClosed(true);
      liveDocs.delete(key);
      editorStates.delete(key);
      editorObjects.delete(key);
      if (activePathKey === key) activePathKey = null;
      visibleKeys = visibleKeys.filter((item) => item !== key);
      onDidCloseTextDocumentEmitter.fire(document);
      return true;
    }
    return false;
  }

  function handleEditorSync(params) {
    const editors = Array.isArray(params && params.editors) ? params.editors : [];
    const nextVisible = [];
    const seen = new Set();
    for (const data of editors) {
      const fsPath = String((data && data.path) || '');
      if (!fsPath) continue;
      const key = docKey(fsPath);
      if (seen.has(key)) continue;
      seen.add(key);
      if (!liveDocs.has(key)) continue;
      nextVisible.push(key);
      const previous = editorStates.get(key);
      const next = {
        path: fsPath,
        selection: data.selection || (previous && previous.selection) || { anchor: { line: 0, character: 0 }, active: { line: 0, character: 0 } },
        selections: Array.isArray(data.selections) && data.selections.length > 0
          ? data.selections
          : [data.selection || (previous && previous.selection) || { anchor: { line: 0, character: 0 }, active: { line: 0, character: 0 } }],
        visibleRanges: Array.isArray(data.visibleRanges) ? data.visibleRanges : (previous ? previous.visibleRanges : []),
        tabSize: typeof data.tabSize === 'number' ? data.tabSize : (previous && previous.tabSize) || 4,
        insertSpaces: typeof data.insertSpaces === 'boolean' ? data.insertSpaces : (previous ? previous.insertSpaces !== false : true),
        viewColumn: typeof data.viewColumn === 'number' ? data.viewColumn : (previous && previous.viewColumn) || 1,
      };
      editorStates.set(key, next);
      const editor = editorForPath(fsPath);
      if (!editor) continue;
      if (previous) {
        const previousSelection = selectionFromState(previous);
        const nextSelection = selectionFromState(next);
        if (!previousSelection.isEqual(nextSelection) || JSON.stringify(previous.selections) !== JSON.stringify(next.selections)) {
          onDidChangeTextEditorSelectionEmitter.fire({
            textEditor: editor,
            selections: selectionsFromState(next),
            kind: typeof params.selectionKind === 'number' ? params.selectionKind : undefined,
          });
        }
        if (JSON.stringify(previous.visibleRanges) !== JSON.stringify(next.visibleRanges)) {
          onDidChangeTextEditorVisibleRangesEmitter.fire({
            textEditor: editor,
            visibleRanges: editor.visibleRanges,
          });
        }
        if (previous.tabSize !== next.tabSize || previous.insertSpaces !== next.insertSpaces) {
          onDidChangeTextEditorOptionsEmitter.fire({ textEditor: editor, options: editor.options });
        }
        if (previous.viewColumn !== next.viewColumn) {
          onDidChangeTextEditorViewColumnEmitter.fire({ textEditor: editor, viewColumn: editor.viewColumn });
        }
      }
    }
    const active = params && params.activePath ? docKey(String(params.activePath)) : null;
    const nextActive = active && liveDocs.has(active) ? active : null;
    const previousVisible = visibleKeys;
    visibleKeys = nextVisible;
    if (nextActive !== activePathKey) {
      activePathKey = nextActive;
      onDidChangeActiveTextEditorEmitter.fire(activeEditor());
    }
    if (previousVisible.length !== nextVisible.length || previousVisible.some((key, index) => key !== nextVisible[index])) {
      onDidChangeVisibleTextEditorsEmitter.fire(visibleEditors());
    }
    if (typeof (params && params.focused) === 'boolean' && windowState) {
      const previousFocused = !!windowState.focused;
      windowState.focused = !!params.focused;
      if (previousFocused !== windowState.focused) {
        onDidChangeWindowStateEmitter.fire({ focused: windowState.focused });
      }
    }
  }

  function handleWorkspaceSync(params) {
    if (!params || typeof params !== 'object') return;
    const previousTrusted = host.state.workspaceTrusted !== false;
    if (typeof params.trusted === 'boolean') host.state.workspaceTrusted = params.trusted;
    if (Array.isArray(params.folders)) {
      const previous = JSON.stringify(host.state.workspaceFolders || []);
      const next = params.folders;
      if (previous !== JSON.stringify(next)) {
        host.state.workspaceFolders = next;
        onDidChangeWorkspaceFoldersEmitter.fire({
          added: next.filter((folder) => !JSON.parse(previous).some((old) => old.path === folder.path)),
          removed: JSON.parse(previous).filter((old) => !next.some((folder) => folder.path === old.path)),
        });
      }
    }
    if (params.configuration && typeof params.configuration === 'object') {
      const previous = JSON.stringify(host.state.configuration || {});
      if (previous !== JSON.stringify(params.configuration)) {
        host.state.configuration = { ...params.configuration };
        onDidChangeConfigurationEmitter.fire({ affectsConfiguration: () => true });
      }
    }
    if (!previousTrusted && host.state.workspaceTrusted === true) {
      onDidGrantWorkspaceTrustEmitter.fire();
    }
  }

  function handleNotification(method, params) {
    if (handleDocumentNotification(method, params)) return;
    switch (method) {
      case 'editors/sync':
        handleEditorSync(params);
        return;
      case 'workspace/sync':
        handleWorkspaceSync(params);
        return;
      case 'watcher/event': {
        const watcher = watchers.get(String((params && params.id) || ''));
        if (!watcher) return;
        const type = params && params.type;
        const fsPath = String((params && params.path) || '');
        if (!fsPath) return;
        if (type === 'create' && !watcher.ignoreCreate) watcher.create.fire(Uri.file(fsPath));
        else if (type === 'change' && !watcher.ignoreChange) watcher.change.fire(Uri.file(fsPath));
        else if (type === 'delete' && !watcher.ignoreDelete) watcher.delete.fire(Uri.file(fsPath));
        return;
      }
      case 'progress/cancel': {
        const cts = progressTokens.get(String((params && params.tokenId) || ''));
        if (cts) cts.cancel();
        return;
      }
      case 'language/cancel': {
        const cts = providerTokens.get(String((params && params.tokenId) || ''));
        if (cts) cts.cancel();
        return;
      }
      case 'config/changed': {
        if (params && typeof params.configuration === 'object') {
          host.state.configuration = { ...params.configuration };
          onDidChangeConfigurationEmitter.fire({ affectsConfiguration: () => true });
        }
        return;
      }
      default:
        return;
    }
  }

  function watcherPatterns(pattern) {
    const result = [];
    const visit = (item) => {
      if (item === null || item === undefined) return;
      if (Array.isArray(item)) {
        for (const child of item) visit(child);
        return;
      }
      if (typeof item === 'string') {
        if (item) result.push(item.replace(/\\/g, '/'));
        return;
      }
      if (typeof item === 'object' && typeof item.pattern === 'string') {
        let basePath = '';
        if (item.base instanceof Uri) basePath = item.base.fsPath;
        else if (item.base && item.base.uri instanceof Uri) basePath = item.base.uri.fsPath;
        else if (typeof item.base === 'string') basePath = item.base;
        const folders = workspaceFoldersData();
        for (const folderPath of folders) {
          const relative = path.relative(folderPath, basePath || folderPath);
          if (relative === '' || (!relative.startsWith('..') && !path.isAbsolute(relative))) {
            const prefix = relative ? relative.replace(/\\/g, '/') : '';
            const combined = prefix ? `${prefix}/${item.pattern.replace(/\\/g, '/')}` : item.pattern.replace(/\\/g, '/');
            result.push(combined);
            return;
          }
        }
        result.push(item.pattern.replace(/\\/g, '/'));
        return;
      }
      result.push(String(item));
    };
    visit(pattern);
    return result;
  }

  function workspaceFoldersData() {
    return (Array.isArray(host.state.workspaceFolders) ? host.state.workspaceFolders : [])
      .map((folder) => (typeof folder === 'string' ? folder : folder && folder.path ? String(folder.path) : ''))
      .map(normalizeFsPath)
      .filter(Boolean);
  }

  function createFileSystemWatcher(globPattern, ignoreCreateEvents, ignoreChangeEvents, ignoreDeleteEvents) {
    const id = `w${nextWatcher++}`;
    const create = new EventEmitter();
    const change = new EventEmitter();
    const deleteEmitter = new EventEmitter();
    const watcher = {
      id,
      ignoreCreate: !!ignoreCreateEvents,
      ignoreChange: !!ignoreChangeEvents,
      ignoreDelete: !!ignoreDeleteEvents,
      create,
      change,
      delete: deleteEmitter,
      dispose() {
        watchers.delete(id);
        create.dispose();
        change.dispose();
        deleteEmitter.dispose();
        notify('workspace/unwatchFiles', { id });
      },
    };
    watchers.set(id, watcher);
    notify('workspace/watchFiles', {
      id,
      patterns: watcherPatterns(globPattern),
      ignoreCreate: watcher.ignoreCreate,
      ignoreChange: watcher.ignoreChange,
      ignoreDelete: watcher.ignoreDelete,
    });
    return {
      ignoreCreateEvents: watcher.ignoreCreate,
      ignoreChangeEvents: watcher.ignoreChange,
      ignoreDeleteEvents: watcher.ignoreDelete,
      onDidCreate: create.event,
      onDidChange: change.event,
      onDidDelete: deleteEmitter.event,
      dispose: watcher.dispose,
    };
  }

  async function findFiles(include, exclude, maxResults, token) {
    if (token && token.isCancellationRequested) return [];
    const result = await request('workspace.findFiles', {
      include: watcherPatterns(include),
      exclude: watcherPatterns(exclude),
      maxResults: typeof maxResults === 'number' ? maxResults : null,
    });
    if (token && token.isCancellationRequested) return [];
    const files = result && Array.isArray(result.files) ? result.files : [];
    return files.map((file) => Uri.file(String(file)));
  }

  function serializeCommand(command) {
    if (!command) return null;
    if (typeof command === 'string') return { title: command, command, arguments: [] };
    return {
      title: String(command.title || ''),
      command: String(command.command || command.id || ''),
      arguments: Array.isArray(command.arguments) ? command.arguments : [],
      tooltip: command.tooltip === undefined ? undefined : String(command.tooltip),
    };
  }

  function serializeWorkspaceEdit(edit) {
    const changes = {};
    const fileOperations = [];
    const addChange = (fsPath, range, newText) => {
      if (!fsPath) return;
      if (!changes[fsPath]) changes[fsPath] = [];
      changes[fsPath].push({ range: rangeDto(range), newText: String(newText == null ? '' : newText) });
    };
    const entries = edit && typeof edit.entries === 'function'
      ? edit.entries()
      : Array.isArray(edit && edit._entries)
        ? edit._entries.map((entry) => [entry.uri || entry.oldUri, entry])
        : [];
    for (const pair of entries) {
      const uri = Array.isArray(pair) ? pair[0] : pair.uri || pair.oldUri;
      const entry = Array.isArray(pair) ? pair[1] : pair;
      const fsPath = uri instanceof Uri ? uri.fsPath : uri && uri.fsPath ? uri.fsPath : '';
      if (!entry || typeof entry !== 'object') continue;
      if (entry.type === 'replace') addChange(fsPath, entry.range, entry.newText);
      else if (entry.type === 'insert') {
        const position = entry.position || new Position(0, 0);
        addChange(fsPath, new Range(position, position), entry.newText);
      } else if (entry.type === 'delete') addChange(fsPath, entry.range, '');
      else if (entry.type === 'set' && Array.isArray(entry.edits)) {
        for (const textEdit of entry.edits) {
          if (textEdit && textEdit.range) addChange(fsPath, textEdit.range, textEdit.newText);
        }
      } else if (entry.type === 'createFile') {
        fileOperations.push({ kind: 'create', path: fsPath, overwrite: !!(entry.options && entry.options.overwrite), ignoreIfExists: !!(entry.options && entry.options.ignoreIfExists) });
      } else if (entry.type === 'deleteFile') {
        fileOperations.push({ kind: 'delete', path: fsPath, recursive: !!(entry.options && entry.options.recursive), ignoreIfNotExists: !!(entry.options && entry.options.ignoreIfNotExists) });
      } else if (entry.type === 'renameFile') {
        const oldPath = entry.oldUri instanceof Uri ? entry.oldUri.fsPath : '';
        const newPath = entry.newUri instanceof Uri ? entry.newUri.fsPath : '';
        fileOperations.push({ kind: 'rename', path: oldPath, newPath, overwrite: !!(entry.options && entry.options.overwrite), ignoreIfExists: !!(entry.options && entry.options.ignoreIfExists) });
      }
    }
    return { changes, fileOperations };
  }

  async function applyWorkspaceEdit(edit) {
    const payload = serializeWorkspaceEdit(edit);
    const hasChanges = Object.keys(payload.changes).length > 0;
    if (!hasChanges && payload.fileOperations.length === 0) return true;
    const result = await requestPending('editor.applyWorkspaceEdit', payload);
    return result === true || (result && result.applied === true);
  }

  async function saveAll() {
    const result = await requestPending('workspace.saveAll', {});
    return result === true || (result && result.applied === true);
  }

  function serializeDocumentEdit(edit) {
    if (edit && edit.range) return { range: rangeDto(edit.range), newText: String(edit.newText == null ? '' : edit.newText) };
    return null;
  }

  function markdownText(value) {
    if (value === undefined || value === null) return '';
    if (typeof value === 'string') return value;
    if (value && typeof value.value === 'string') {
      if (typeof value.language === 'string') {
        return `\`\`\`${value.language}\n${value.value}\n\`\`\``;
      }
      return value.value;
    }
    return String(value);
  }

  function markdownContents(contents) {
    if (contents === undefined || contents === null) return '';
    const list = Array.isArray(contents) ? contents : [contents];
    return list.map((item) => markdownText(item)).filter((item) => item).join('\n\n');
  }

  function documentForData(data) {
    return createTransientDocument(data || {});
  }

  function serializeLocation(location) {
    if (!location) return null;
    const uri = location.uri instanceof Uri ? location.uri : Uri.file(String(location.uri || ''));
    const range = location.range instanceof Range ? location.range : new Range(location.position || new Position(0, 0), location.position || new Position(0, 0));
    return { path: uri.fsPath, uri: uri.toString(), range: rangeDto(range), position: positionDto(range.start) };
  }

  function symbolKindName(kind) {
    const entry = Object.entries(SymbolKindMap).find((pair) => pair[1] === kind);
    return entry ? entry[0] : typeof kind === 'string' ? kind : 'Unknown';
  }

  const SymbolKindMap = {
    File: 0, Module: 1, Namespace: 2, Package: 3, Class: 4, Method: 5, Property: 6, Field: 7,
    Constructor: 8, Enum: 9, Interface: 10, Function: 11, Variable: 12, Constant: 13, String: 14,
    Number: 15, Boolean: 16, Array: 17, Object: 18, Key: 19, Null: 20, EnumMember: 21, Struct: 22,
    Event: 23, Operator: 24, TypeParameter: 25,
  };

  function serializeCompletionItem(item) {
    if (!item) return null;
    if (typeof item === 'string') return { label: item, insertText: item, filterText: null, range: null };
    const label = typeof item.label === 'string' ? item.label : item.label && item.label.label ? String(item.label.label) : String(item.label == null ? '' : item.label);
    const insertText = item.insertText && typeof item.insertText === 'object' && typeof item.insertText.value === 'string'
      ? item.insertText.value
      : item.insertText !== undefined ? String(item.insertText) : label;
    let range = null;
    if (item.range instanceof Range) range = rangeDto(item.range);
    else if (item.range && item.range.inserting && item.range.replacing) range = rangeDto(item.range.inserting);
    return {
      label,
      kind: typeof item.kind === 'number' ? item.kind : 0,
      detail: item.detail === undefined ? null : String(item.detail),
      documentation: item.documentation === undefined ? null : markdownText(item.documentation),
      insertText: typeof insertText === 'string' ? insertText : label,
      filterText: item.filterText === undefined ? null : String(item.filterText),
      sortText: item.sortText === undefined ? null : String(item.sortText),
      range,
    };
  }

  function serializeCompletionResult(result) {
    if (!result) return { items: [], isIncomplete: false };
    if (Array.isArray(result)) return { items: result.map(serializeCompletionItem).filter(Boolean), isIncomplete: false };
    const items = Array.isArray(result.items) ? result.items : [];
    return { items: items.map(serializeCompletionItem).filter(Boolean), isIncomplete: !!result.isIncomplete };
  }

  function serializeDocumentSymbol(symbol, depth, documentPath, container) {
    const result = [];
    if (!symbol || typeof symbol !== 'object') return result;
    const range = symbol.range instanceof Range ? symbol.range : symbol.location && symbol.location.range instanceof Range ? symbol.location.range : new Range(0, 0, 0, 0);
    result.push({
      name: String(symbol.name == null ? '' : symbol.name),
      detail: String(symbol.detail == null ? '' : symbol.detail),
      kind: symbolKindName(symbol.kind),
      container: String(symbol.containerName || container || ''),
      path: documentPath,
      range: rangeDto(range),
      depth,
    });
    const children = Array.isArray(symbol.children) ? symbol.children : [];
    for (const child of children) {
      result.push(...serializeDocumentSymbol(child, depth + 1, documentPath, symbol.name));
    }
    return result;
  }

  function serializeCodeActions(actions) {
    const list = Array.isArray(actions) ? actions : actions ? [actions] : [];
    return list
      .map((action) => {
        if (!action) return null;
        if (typeof action === 'string') return { title: action, kind: '', isPreferred: false, edit: null, command: null };
        if (action && typeof action === 'object') {
          const kind = typeof action.kind === 'string' ? action.kind : action.kind && action.kind.value ? action.kind.value : '';
          return {
            title: String(action.title || ''),
            kind,
            isPreferred: !!action.isPreferred,
            disabled: action.disabled ? String(action.disabled.reason || action.disabled) : null,
            edit: action.edit ? serializeWorkspaceEdit(action.edit) : null,
            command: action.command ? serializeCommand(action.command) : null,
          };
        }
        return null;
      })
      .filter(Boolean);
  }

  function serializeSignatureHelp(help) {
    if (!help) return null;
    const signatures = Array.isArray(help.signatures) ? help.signatures : [];
    const activeSignature = Math.max(0, Math.min(Number(help.activeSignature) || 0, Math.max(0, signatures.length - 1)));
    const signature = signatures[activeSignature];
    if (!signature) return null;
    const label = String(signature.label == null ? '' : signature.label);
    const activeParameter = Math.max(0, Number(help.activeParameter) || 0);
    const parameters = Array.isArray(signature.parameters) ? signature.parameters : [];
    let activeRange = null;
    let activeDocumentation = null;
    const param = parameters[activeParameter];
    if (param) {
      if (Array.isArray(param.label) && param.label.length === 2 && typeof param.label[0] === 'number') {
        activeRange = [Math.max(0, param.label[0]), Math.max(0, param.label[1])];
      } else {
        const paramLabel = String(param.label == null ? '' : param.label);
        const index = label.indexOf(paramLabel);
        if (paramLabel && index >= 0) activeRange = [index, index + paramLabel.length];
      }
      if (param.documentation !== undefined) activeDocumentation = markdownText(param.documentation);
    }
    return {
      label,
      activeRange,
      documentation: signature.documentation === undefined ? null : markdownText(signature.documentation),
      parameterDocumentation: activeDocumentation,
      activeSignature,
      signatureCount: signatures.length,
    };
  }

  function serializeCodeLens(lens) {
    if (!lens) return null;
    const range = lens.range instanceof Range ? lens.range : new Range(0, 0, 0, 0);
    const command = lens.command ? serializeCommand(lens.command) : null;
    return {
      range: rangeDto(range),
      title: command ? command.title : lens.title ? String(lens.title) : '',
      command,
    };
  }

  function serializeInlayHint(hint) {
    if (!hint) return null;
    const position = hint.position instanceof Position ? hint.position : new Position(0, 0);
    const labelValue = Array.isArray(hint.label)
      ? hint.label.map((part) => (part && typeof part === 'object' ? String(part.value || '') : String(part))).join('')
      : String(hint.label == null ? '' : hint.label);
    return {
      position: positionDto(position),
      label: labelValue,
      kind: typeof hint.kind === 'number' ? hint.kind : 0,
      paddingLeft: !!hint.paddingLeft,
      paddingRight: !!hint.paddingRight,
    };
  }

  function serializeSemanticTokens(result, legend) {
    if (!result) return { tokens: [] };
    const data = Array.isArray(result) ? result : Array.isArray(result.data) ? result.data : [];
    const tokenTypes = legend && Array.isArray(legend.tokenTypes) ? legend.tokenTypes : [];
    const tokenModifiers = legend && Array.isArray(legend.tokenModifiers) ? legend.tokenModifiers : [];
    const tokens = [];
    let line = 0;
    let start = 0;
    for (let i = 0; i + 4 < data.length; i += 5) {
      const deltaLine = Number(data[i]) || 0;
      const deltaStart = Number(data[i + 1]) || 0;
      const length = Number(data[i + 2]) || 0;
      const tokenTypeIndex = Number(data[i + 3]) || 0;
      const modifierMask = Number(data[i + 4]) || 0;
      if (deltaLine > 0) {
        line += deltaLine;
        start = deltaStart;
      } else {
        start += deltaStart;
      }
      const modifiers = [];
      for (let bit = 0; bit < tokenModifiers.length; bit++) {
        if (modifierMask & (1 << bit)) modifiers.push(String(tokenModifiers[bit]));
      }
      tokens.push({
        line,
        start,
        length,
        tokenType: String(tokenTypes[tokenTypeIndex] || tokenTypeIndex),
        modifiers,
      });
    }
    return { tokens };
  }

  function selectorLanguages(selector) {
    const languages = [];
    const visit = (item) => {
      if (!item) return;
      if (Array.isArray(item)) {
        for (const child of item) visit(child);
        return;
      }
      if (typeof item === 'string') {
        if (!languages.includes(item)) languages.push(item);
        return;
      }
      if (typeof item === 'object' && typeof item.language === 'string') {
        if (!languages.includes(item.language)) languages.push(item.language);
      }
    };
    visit(selector);
    return languages.length > 0 ? languages : ['*'];
  }

  function registerProvider(kind, selector, provider, options) {
    if (!provider || typeof provider !== 'object') {
      throw new TypeError(`languages.${kind} provider must be an object`);
    }
    if (providers.size >= 512) {
      warnOnce(`provider-limit:${kind}`, 'Language provider limit reached; additional providers are ignored');
      return noopDisposable();
    }
    const id = `p${nextProvider++}`;
    const extra = options && typeof options === 'object' ? options : {};
    const legend = provider.legend || extra.legend;
    const record = {
      id,
      kind,
      provider,
      languages: kind === 'workspaceSymbol' ? ['*'] : selectorLanguages(selector),
      triggerCharacters: Array.isArray(extra.triggerCharacters) ? extra.triggerCharacters.map(String) : [],
      legend: legend && typeof legend === 'object'
        ? {
            tokenTypes: Array.isArray(legend.tokenTypes) ? legend.tokenTypes.map(String) : [],
            tokenModifiers: Array.isArray(legend.tokenModifiers) ? legend.tokenModifiers.map(String) : [],
          }
        : null,
      options: extra,
    };
    providers.set(id, record);
    notify('languages/registerProvider', {
      id,
      kind,
      languages: record.languages,
      triggerCharacters: record.triggerCharacters,
      legend: record.legend,
      autoTrigger: extra.autoTriggerCharacters ? true : false,
    });
    return new Disposable(() => {
      if (!providers.has(id)) return;
      providers.delete(id);
      notify('languages/unregisterProvider', { id });
    });
  }

  async function invokeProvider(params) {
    const providerId = String((params && params.providerId) || '');
    const record = providers.get(providerId);
    if (!record) throw new Error(`Language provider '${providerId}' is not registered by this extension`);
    const document = documentForData(params.document || {});
    const kind = record.kind;
    const provider = record.provider;
    const position = positionFromDto(params.position || { line: 0, character: 0 });
    const range = params.range ? rangeFromDto(params.range) : new Range(position, position);
    const tokenId = `${providerId}:${nextProviderToken++}`;
    const cts = new Cancellation();
    providerTokens.set(tokenId, cts);
    const token = cts.token;
    const call = async (method, args) => {
      if (typeof provider[method] !== 'function') {
        throw new Error(`Language provider '${providerId}' does not implement ${method}`);
      }
      const result = provider[method].apply(provider, args);
      return await Promise.resolve(result);
    };
    try {
      let result = null;
      switch (kind) {
        case 'completion':
          result = serializeCompletionResult(await call('complete', [
            document,
            position,
            token,
            { triggerKind: params.triggerKind || 1, triggerCharacter: params.triggerCharacter || undefined },
          ]));
          break;
        case 'hover': {
          const value = await call('hover', [document, position, token]);
          result = value
            ? { contents: markdownContents(value.contents), range: value.range instanceof Range ? rangeDto(value.range) : null }
            : null;
          break;
        }
        case 'signatureHelp':
          result = serializeSignatureHelp(await call('signatureHelp', [
            document,
            position,
            token,
            { triggerKind: params.triggerKind || 1, triggerCharacter: params.triggerCharacter || undefined, isRetrigger: !!params.isRetrigger },
          ]));
          break;
        case 'definition':
        case 'declaration':
        case 'implementation':
        case 'typeDefinition': {
          const method = {
            definition: 'definition',
            declaration: 'declaration',
            implementation: 'implementation',
            typeDefinition: 'typeDefinition',
          }[kind];
          const value = await call(method, [document, position, token]);
          const list = Array.isArray(value) ? value : value ? [value] : [];
          result = { locations: list.map(serializeLocation).filter(Boolean) };
          break;
        }
        case 'references': {
          const value = await call('references', [
            document,
            position,
            { includeDeclaration: params.includeDeclaration !== false },
            token,
          ]);
          const list = Array.isArray(value) ? value : value ? [value] : [];
          result = { locations: list.map(serializeLocation).filter(Boolean) };
          break;
        }
        case 'documentHighlight': {
          const value = await call('highlights', [document, position, token]);
          const list = Array.isArray(value) ? value : [];
          result = {
            highlights: list
              .map((item) => {
                if (!item || !(item.range instanceof Range)) return null;
                const kind = typeof item.kind === 'number' ? item.kind : 0;
                return { range: rangeDto(item.range), kind: Math.max(1, Math.min(3, kind + 1)) };
              })
              .filter(Boolean),
          };
          break;
        }
        case 'documentSymbol': {
          const value = await call('documentSymbols', [document, token]);
          const list = Array.isArray(value) ? value : [];
          const pathValue = document.fileName;
          const symbols = [];
          for (const symbol of list) {
            if (symbol && symbol.location && symbol.location.uri && !Array.isArray(symbol.children)) {
              const location = symbol.location;
              symbols.push({
                name: String(symbol.name || ''),
                detail: '',
                kind: symbolKindName(symbol.kind),
                container: String(symbol.containerName || ''),
                path: location.uri instanceof Uri ? location.uri.fsPath : pathValue,
                range: location.range instanceof Range ? rangeDto(location.range) : rangeDto(new Range(0, 0, 0, 0)),
                depth: 0,
              });
            } else {
              symbols.push(...serializeDocumentSymbol(symbol, 0, pathValue, ''));
            }
          }
          result = { symbols };
          break;
        }
        case 'workspaceSymbol': {
          const value = await call('workspaceSymbols', [String(params.query || ''), token]);
          const list = Array.isArray(value) ? value : [];
          result = {
            symbols: list.map((symbol) => {
              const location = serializeLocation(symbol.location);
              return {
                name: String(symbol.name || ''),
                detail: '',
                kind: symbolKindName(symbol.kind),
                container: String(symbol.containerName || ''),
                path: location ? location.path : '',
                range: location ? location.range : null,
                depth: 0,
              };
            }),
          };
          break;
        }
        case 'codeAction': {
          const diagnostics = Array.isArray(params.diagnostics) ? params.diagnostics : [];
          const context = {
            diagnostics: diagnostics.map((item) => {
              const diagnostic = new Diagnostic(rangeFromDto(item.range), String(item.message || ''), typeof item.severity === 'number' ? item.severity : 0);
              diagnostic.source = item.source;
              diagnostic.code = item.code;
              if (Array.isArray(item.tags)) diagnostic.tags = item.tags;
              return diagnostic;
            }),
            only: params.only === undefined ? undefined : params.only,
            triggerKind: params.triggerKind || 1,
          };
          const value = await call('codeActions', [document, range, context, token]);
          result = { actions: serializeCodeActions(value) };
          break;
        }
        case 'codeLens': {
          const value = await call('codeLenses', [document, token]);
          const list = Array.isArray(value) ? value : [];
          result = { lenses: list.map(serializeCodeLens).filter(Boolean) };
          break;
        }
        case 'documentLink': {
          const value = await call('documentLinks', [document, token]);
          const list = Array.isArray(value) ? value : [];
          result = {
            links: list.map((link) => ({
              range: rangeDto(link.range instanceof Range ? link.range : new Range(0, 0, 0, 0)),
              target: link.target ? (link.target instanceof Uri ? link.target.fsPath : String(link.target)) : null,
              tooltip: link.tooltip === undefined ? null : String(link.tooltip),
            })),
          };
          break;
        }
        case 'formatting': {
          const value = await call('formatDocument', [
            document,
            { tabSize: typeof params.tabSize === 'number' ? params.tabSize : 4, insertSpaces: params.insertSpaces !== false },
            token,
          ]);
          result = { edits: (Array.isArray(value) ? value : []).map(serializeDocumentEdit).filter(Boolean) };
          break;
        }
        case 'rangeFormatting': {
          const value = await call('formatRange', [
            document,
            range,
            { tabSize: typeof params.tabSize === 'number' ? params.tabSize : 4, insertSpaces: params.insertSpaces !== false },
            token,
          ]);
          result = { edits: (Array.isArray(value) ? value : []).map(serializeDocumentEdit).filter(Boolean) };
          break;
        }
        case 'onTypeFormatting': {
          const value = await call('formatOnType', [
            document,
            position,
            String(params.ch || ''),
            { tabSize: typeof params.tabSize === 'number' ? params.tabSize : 4, insertSpaces: params.insertSpaces !== false },
            token,
          ]);
          result = { edits: (Array.isArray(value) ? value : []).map(serializeDocumentEdit).filter(Boolean) };
          break;
        }
        case 'rename': {
          const value = typeof provider.rename === 'function'
            ? await call('rename', [document, position, String(params.newName || ''), token])
            : null;
          result = value ? { edit: serializeWorkspaceEdit(value) } : null;
          break;
        }
        case 'prepareRename': {
          const value = typeof provider.prepareRename === 'function'
            ? await call('prepareRename', [document, position, token])
            : null;
          if (!value) result = null;
          else if (value instanceof Range) result = { range: rangeDto(value) };
          else if (value && value.range instanceof Range) result = { range: rangeDto(value.range), placeholder: value.placeholder === undefined ? null : String(value.placeholder) };
          else if (value && value.start && value.end) result = { range: rangeDto(value) };
          else result = { range: rangeDto(range), placeholder: typeof value === 'string' ? value : null };
          break;
        }
        case 'foldingRange': {
          const value = await call('foldingRanges', [document, { maxLines: typeof params.maxLines === 'number' ? params.maxLines : 5000 }, token]);
          const list = Array.isArray(value) ? value : [];
          result = {
            ranges: list.map((item) => ({
              start: Number(item.start) || 0,
              end: Number(item.end) || 0,
              kind: item.kind === undefined ? null : String(item.kind),
            })),
          };
          break;
        }
        case 'inlayHint': {
          const value = await call('inlayHints', [document, range, token]);
          const list = Array.isArray(value) ? value : [];
          result = { hints: list.map(serializeInlayHint).filter(Boolean) };
          break;
        }
        case 'semanticTokens': {
          const value = await call('semanticTokens', [document, token]);
          result = serializeSemanticTokens(value, record.legend);
          break;
        }
        case 'semanticTokensRange': {
          const value = await call('semanticTokensRange', [document, range, token]);
          result = serializeSemanticTokens(value, record.legend);
          break;
        }
        case 'selectionRange': {
          const value = await call('selectionRanges', [document, [position], token]);
          const list = Array.isArray(value) ? value : [];
          const ranges = list.map((entry) => (entry && entry.range instanceof Range ? rangeDto(entry.range) : rangeDto(new Range(0, 0, 0, 0))));
          result = { ranges };
          break;
        }
        default:
          throw new Error(`Unsupported language provider kind '${kind}'`);
      }
      return result;
    } finally {
      providerTokens.delete(tokenId);
      cts.dispose();
    }
  }

  function serializeDiagnostic(diagnostic) {
    const range = diagnostic && diagnostic.range instanceof Range ? diagnostic.range : new Range(0, 0, 0, 0);
    return {
      range: rangeDto(range),
      message: String(diagnostic && diagnostic.message != null ? diagnostic.message : ''),
      severity: typeof (diagnostic && diagnostic.severity) === 'number' ? diagnostic.severity : 0,
      source: diagnostic && diagnostic.source !== undefined ? String(diagnostic.source) : '',
      code: diagnostic && diagnostic.code !== undefined && diagnostic.code !== null
        ? typeof diagnostic.code === 'object'
          ? String(diagnostic.code.value === undefined ? diagnostic.code : diagnostic.code.value)
          : String(diagnostic.code)
        : '',
      tags: Array.isArray(diagnostic && diagnostic.tags) ? diagnostic.tags.filter((tag) => typeof tag === 'number') : [],
      relatedInformation: Array.isArray(diagnostic && diagnostic.relatedInformation)
        ? diagnostic.relatedInformation.slice(0, 100).map((related) => {
            const location = related && related.location ? related.location : {};
            const uri = location.uri instanceof Uri ? location.uri : Uri.file(String(location.uri || ''));
            return {
              path: uri.fsPath,
              uri: uri.toString(),
              range: location.range instanceof Range ? rangeDto(location.range) : rangeDto(new Range(0, 0, 0, 0)),
              message: String(related && related.message != null ? related.message : ''),
            };
          })
        : [],
    };
  }

  function createDiagnosticCollection(name) {
    const id = `dc${nextDiagnosticCollection++}`;
    const entries = new Map();
    const publish = () => {
      const serialized = [];
      for (const [uriKey, [uri, list]] of entries) {
        serialized.push({ path: uri.fsPath, uri: uri.toString(), diagnostics: list.map(serializeDiagnostic) });
      }
      notify('diagnostics/publish', { collection: id, name: String(name || ''), entries: serialized });
    };
    const changedUris = (uris) => {
      if (uris.length > 0) onDidChangeDiagnosticsEmitter.fire({ uris: uris.map((uri) => (uri instanceof Uri ? uri : Uri.parse(String(uri)))) });
    };
    const collection = {
      name: String(name || ''),
      set(uriOrEntries, values) {
        const changed = [];
        if (Array.isArray(uriOrEntries)) {
          for (const entry of uriOrEntries) {
            if (Array.isArray(entry) && entry[0] instanceof Uri) {
              entries.set(entry[0].toString(), [entry[0], Array.isArray(entry[1]) ? entry[1] : []]);
              changed.push(entry[0]);
            }
          }
        } else if (uriOrEntries instanceof Uri) {
          entries.set(uriOrEntries.toString(), [uriOrEntries, Array.isArray(values) ? values : []]);
          changed.push(uriOrEntries);
        }
        publish();
        changedUris(changed);
      },
      delete(uri) {
        if (!(uri instanceof Uri)) return;
        if (entries.delete(uri.toString())) {
          publish();
          changedUris([uri]);
        }
      },
      clear() {
        const changed = [...entries.values()].map((entry) => entry[0]);
        entries.clear();
        publish();
        changedUris(changed);
      },
      forEach(callback, thisArg) {
        for (const [uri, list] of entries.values()) callback.call(thisArg, uri, list, collection);
      },
      get(uri) {
        if (!(uri instanceof Uri)) return undefined;
        const entry = entries.get(uri.toString());
        return entry ? entry[1] : undefined;
      },
      has(uri) {
        return uri instanceof Uri && entries.has(uri.toString());
      },
      dispose() {
        if (!diagnosticCollections.has(id)) return;
        entries.clear();
        diagnosticCollections.delete(id);
        publish();
      },
      [Symbol.iterator]() {
        return [...entries.values()][Symbol.iterator]();
      },
      _id: id,
    };
    diagnosticCollections.set(id, collection);
    return collection;
  }

  function getDiagnostics(resource) {
    if (resource instanceof Uri) {
      const result = [];
      for (const collection of diagnosticCollections.values()) {
        const list = collection.get(resource);
        if (Array.isArray(list)) result.push(...list);
      }
      return result;
    }
    const combined = new Map();
    for (const collection of diagnosticCollections.values()) {
      for (const [uri, list] of collection) {
        const existing = combined.get(uri.toString());
        if (existing) existing[1].push(...list);
        else combined.set(uri.toString(), [uri, [...list]]);
      }
    }
    return [...combined.values()];
  }

  function serializeQuickPickItems(items) {
    const list = Array.isArray(items) ? items.slice(0, 500) : [];
    return list.map((item) => {
      if (typeof item === 'string') return { label: item };
      if (!item || typeof item !== 'object') return { label: String(item) };
      return {
        label: String(item.label == null ? '' : item.label),
        description: item.description === undefined ? undefined : String(item.description),
        detail: item.detail === undefined ? undefined : String(item.detail),
        kind: typeof item.kind === 'number' ? item.kind : 0,
        picked: !!item.picked,
      };
    });
  }

  async function showQuickPick(itemsOrThenable, options, token) {
    const items = await Promise.resolve(itemsOrThenable);
    const list = Array.isArray(items) ? items : [];
    if (token && token.isCancellationRequested) return undefined;
    const opts = options && typeof options === 'object' ? options : {};
    const serialized = serializeQuickPickItems(list);
    const requestPromise = requestPending('window.showQuickPick', {
      items: serialized,
      title: opts.title === undefined ? '' : String(opts.title),
      placeHolder: opts.placeHolder === undefined ? '' : String(opts.placeHolder),
      canPickMany: !!opts.canPickMany,
      ignoreFocusOut: !!opts.ignoreFocusOut,
      matchOnDescription: !!opts.matchOnDescription,
      matchOnDetail: !!opts.matchOnDetail,
    });
    let result;
    if (token) {
      result = await new Promise((resolve) => {
        let settled = false;
        const cancelListener = token.onCancellationRequested(() => {
          if (settled) return;
          settled = true;
          resolve(null);
        });
        requestPromise.then(
          (value) => {
            if (settled) return;
            settled = true;
            if (cancelListener && typeof cancelListener.dispose === 'function') cancelListener.dispose();
            resolve(value);
          },
          () => {
            if (settled) return;
            settled = true;
            resolve(null);
          },
        );
      });
    } else {
      result = await requestPromise;
    }
    if (result === null || result === undefined) return undefined;
    if (Array.isArray(result)) return result.map((index) => list[index]).filter((item) => item !== undefined);
    return typeof result === 'number' ? list[result] : undefined;
  }

  function createQuickPick() {
    const accept = new EventEmitter();
    const changeValue = new EventEmitter();
    const changeActive = new EventEmitter();
    const changeSelection = new EventEmitter();
    const hide = new EventEmitter();
    const state = {
      title: undefined,
      placeholder: undefined,
      value: '',
      items: [],
      selectedItems: [],
      activeItems: [],
      busy: false,
      ignoreFocusOut: false,
      canSelectMany: false,
      matchOnDescription: false,
      matchOnDetail: false,
      keepScrollPosition: false,
      disposed: false,
      showToken: 0,
    };
    const pick = {
      get title() { return state.title; },
      set title(value) { state.title = value; },
      get placeholder() { return state.placeholder; },
      set placeholder(value) { state.placeholder = value; },
      get value() { return state.value; },
      set value(value) {
        state.value = String(value == null ? '' : value);
        changeValue.fire(state.value);
      },
      get items() { return state.items; },
      set items(value) { state.items = Array.isArray(value) ? value : []; },
      get selectedItems() { return state.selectedItems; },
      set selectedItems(value) { state.selectedItems = Array.isArray(value) ? value : []; },
      get activeItems() { return state.activeItems; },
      set activeItems(value) { state.activeItems = Array.isArray(value) ? value : []; },
      get busy() { return state.busy; },
      set busy(value) { state.busy = !!value; },
      get ignoreFocusOut() { return state.ignoreFocusOut; },
      set ignoreFocusOut(value) { state.ignoreFocusOut = !!value; },
      get canSelectMany() { return state.canSelectMany; },
      set canSelectMany(value) { state.canSelectMany = !!value; },
      get matchOnDescription() { return state.matchOnDescription; },
      set matchOnDescription(value) { state.matchOnDescription = !!value; },
      get matchOnDetail() { return state.matchOnDetail; },
      set matchOnDetail(value) { state.matchOnDetail = !!value; },
      get keepScrollPosition() { return state.keepScrollPosition; },
      set keepScrollPosition(value) { state.keepScrollPosition = !!value; },
      onDidAccept: accept.event,
      onDidChangeValue: changeValue.event,
      onDidChangeActive: changeActive.event,
      onDidChangeSelection: changeSelection.event,
      onDidHide: hide.event,
      show() {
        if (state.disposed) return;
        const token = ++state.showToken;
        const sourceItems = state.items.slice(0, 500);
        requestPending('window.showQuickPick', {
          items: serializeQuickPickItems(sourceItems),
          title: state.title === undefined ? '' : String(state.title),
          placeHolder: state.placeholder === undefined ? '' : String(state.placeholder),
          canPickMany: !!state.canSelectMany,
          ignoreFocusOut: !!state.ignoreFocusOut,
          matchOnDescription: !!state.matchOnDescription,
          matchOnDetail: !!state.matchOnDetail,
        }).then((result) => {
          if (state.disposed || token !== state.showToken) return;
          if (result === null || result === undefined) {
            hide.fire();
            return;
          }
          const indices = Array.isArray(result) ? result : [result];
          const chosen = indices.map((index) => sourceItems[index]).filter((item) => item !== undefined);
          if (chosen.length > 0) {
            state.selectedItems = chosen;
            state.activeItems = [chosen[chosen.length - 1]];
            changeSelection.fire(state.selectedItems);
            changeActive.fire(state.activeItems);
            accept.fire();
          }
          hide.fire();
        });
      },
      hide() {
        if (state.showToken > 0) state.showToken++;
        hide.fire();
      },
      dispose() {
        if (state.disposed) return;
        state.disposed = true;
        accept.dispose();
        changeValue.dispose();
        changeActive.dispose();
        changeSelection.dispose();
        hide.dispose();
      },
    };
    return pick;
  }

  function serializeDialogFilters(filters) {
    const out = Object.create(null);
    if (!filters || typeof filters !== 'object') return out;
    let count = 0;
    for (const name of Object.keys(filters)) {
      if (count >= 16) break;
      const patterns = Array.isArray(filters[name]) ? filters[name] : [];
      const cleaned = patterns
        .map((pattern) => String(pattern == null ? '' : pattern).trim())
        .filter(Boolean)
        .slice(0, 32);
      if (cleaned.length > 0) {
        out[String(name).slice(0, 64)] = cleaned.map((pattern) => pattern.slice(0, 128));
        count++;
      }
    }
    return out;
  }

  async function showOpenDialog(options, token) {
    if (token && token.isCancellationRequested) return undefined;
    const opts = options && typeof options === 'object' ? options : {};
    const defaultPath =
      opts.defaultUri && typeof opts.defaultUri === 'object' && opts.defaultUri.fsPath
        ? String(opts.defaultUri.fsPath)
        : '';
    const result = await requestPending('window.showOpenDialog', {
      title: opts.title === undefined ? '' : String(opts.title),
      defaultPath,
      canSelectFiles: opts.canSelectFiles !== false,
      canSelectFolders: !!opts.canSelectFolders,
      canSelectMany: !!opts.canSelectMany,
      filters: serializeDialogFilters(opts.filters),
    });
    if (token && token.isCancellationRequested) return undefined;
    if (!result || !Array.isArray(result.paths)) return undefined;
    return result.paths
      .filter((value) => typeof value === 'string' && value.length > 0)
      .map((value) => Uri.file(value));
  }

  async function showSaveDialog(options, token) {
    if (token && token.isCancellationRequested) return undefined;
    const opts = options && typeof options === 'object' ? options : {};
    const defaultPath =
      opts.defaultUri && typeof opts.defaultUri === 'object' && opts.defaultUri.fsPath
        ? String(opts.defaultUri.fsPath)
        : '';
    const result = await requestPending('window.showSaveDialog', {
      title: opts.title === undefined ? '' : String(opts.title),
      defaultPath,
      filters: serializeDialogFilters(opts.filters),
    });
    if (token && token.isCancellationRequested) return undefined;
    if (!result || typeof result.path !== 'string' || !result.path) return undefined;
    return Uri.file(result.path);
  }

  async function showInputBox(options, token) {
    if (token && token.isCancellationRequested) return undefined;
    const opts = options && typeof options === 'object' ? options : {};
    const result = await requestPending('window.showInputBox', {
      title: opts.title === undefined ? '' : String(opts.title),
      prompt: opts.prompt === undefined ? '' : String(opts.prompt),
      placeHolder: opts.placeHolder === undefined ? '' : String(opts.placeHolder),
      password: !!opts.password,
      value: opts.value === undefined ? '' : String(opts.value),
      ignoreFocusOut: !!opts.ignoreFocusOut,
    });
    if (result === null || result === undefined) return undefined;
    return String(result);
  }

  function createInputBox() {
    const accept = new EventEmitter();
    const changeValue = new EventEmitter();
    const hide = new EventEmitter();
    const changeSelection = new EventEmitter();
    const state = {
      title: undefined,
      value: '',
      placeholder: undefined,
      password: false,
      prompt: undefined,
      validationMessage: undefined,
      ignoreFocusOut: false,
      disposed: false,
      showToken: 0,
    };
    return {
      get title() { return state.title; },
      set title(value) { state.title = value; },
      get value() { return state.value; },
      set value(value) {
        state.value = String(value == null ? '' : value);
        changeValue.fire(state.value);
      },
      get placeholder() { return state.placeholder; },
      set placeholder(value) { state.placeholder = value; },
      get password() { return state.password; },
      set password(value) { state.password = !!value; },
      get prompt() { return state.prompt; },
      set prompt(value) { state.prompt = value; },
      get validationMessage() { return state.validationMessage; },
      set validationMessage(value) { state.validationMessage = value; },
      get ignoreFocusOut() { return state.ignoreFocusOut; },
      set ignoreFocusOut(value) { state.ignoreFocusOut = !!value; },
      onDidChangeValue: changeValue.event,
      onDidChangeSelection: changeSelection.event,
      onDidAccept: accept.event,
      onDidHide: hide.event,
      show() {
        if (state.disposed) return;
        const token = ++state.showToken;
        requestPending('window.showInputBox', {
          title: state.title === undefined ? '' : String(state.title),
          prompt: state.prompt === undefined ? '' : String(state.prompt),
          placeHolder: state.placeholder === undefined ? '' : String(state.placeholder),
          password: !!state.password,
          value: state.value === undefined ? '' : String(state.value),
          ignoreFocusOut: !!state.ignoreFocusOut,
        }).then((result) => {
          if (state.disposed || token !== state.showToken) return;
          if (result !== null && result !== undefined) {
            state.value = String(result);
            changeValue.fire(state.value);
            accept.fire();
          }
          hide.fire();
        });
      },
      hide() {
        if (state.showToken > 0) state.showToken++;
        hide.fire();
      },
      dispose() {
        if (state.disposed) return;
        state.disposed = true;
        accept.dispose();
        changeValue.dispose();
        changeSelection.dispose();
        hide.dispose();
      },
    };
  }

  async function showMessage(severity, message, optionsOrFirstItem, restItems) {
    let options = {};
    let items = [];
    if (typeof optionsOrFirstItem === 'string') {
      items = [optionsOrFirstItem, ...(restItems || [])];
    } else if (Array.isArray(optionsOrFirstItem)) {
      items = optionsOrFirstItem;
    } else if (optionsOrFirstItem && typeof optionsOrFirstItem === 'object') {
      const looksLikeMessageOptions = 'modal' in optionsOrFirstItem || 'detail' in optionsOrFirstItem;
      const looksLikeItem = 'label' in optionsOrFirstItem || 'title' in optionsOrFirstItem;
      if (looksLikeMessageOptions && !looksLikeItem) {
        options = optionsOrFirstItem;
        items = restItems || [];
      } else {
        items = [optionsOrFirstItem, ...(restItems || [])];
      }
    }
    const labels = items.map((item) => {
      if (typeof item === 'string') return item;
      if (item && item.title !== undefined) return String(item.title);
      if (item && item.label !== undefined) return String(item.label);
      return String(item);
    });
    const result = await requestPending('window.showMessage', {
      severity,
      message: String(message == null ? '' : message),
      options: { modal: !!(options && options.modal), detail: options && options.detail ? String(options.detail) : '' },
      items: labels,
    });
    if (result === null || result === undefined) return undefined;
    if (typeof result === 'number' && result >= 0 && result < items.length) return items[result];
    return undefined;
  }

  async function withProgress(options, task) {
    if (typeof task !== 'function') throw new TypeError('window.withProgress expects a task function');
    const opts = options && typeof options === 'object' ? options : {};
    const tokenId = `${host.state.extensionId || 'ext'}.${nextProgress++}`;
    const cts = new Cancellation();
    cts.token._tokenId = tokenId;
    progressTokens.set(tokenId, cts);
    notify('progress/start', {
      tokenId,
      title: opts.title === undefined ? '' : String(opts.title),
      location: typeof opts.location === 'number' ? opts.location : 10,
      cancellable: opts.cancellable !== false,
    });
    const progress = {
      report(value) {
        if (!value || typeof value !== 'object') return;
        notify('progress/report', {
          tokenId,
          message: value.message === undefined ? '' : String(value.message),
          increment: typeof value.increment === 'number' ? value.increment : 0,
        });
      },
    };
    try {
      return await Promise.resolve(task(progress, cts.token));
    } finally {
      progressTokens.delete(tokenId);
      notify('progress/end', { tokenId });
      cts.dispose();
    }
  }

  async function openTextDocument(uriOrPath) {
    let uri;
    let language;
    if (uriOrPath instanceof Uri) {
      uri = uriOrPath;
    } else if (typeof uriOrPath === 'string') {
      uri = Uri.file(path.resolve(String(uriOrPath)));
    } else if (uriOrPath && typeof uriOrPath === 'object' && typeof uriOrPath.language === 'string') {
      const untitled = Uri.parse(`untitled:Untitled-${externalDocs.size + 1}`);
      const doc = createDocument({ uri: untitled, text: '', languageId: uriOrPath.language, isUntitled: true });
      externalDocs.set(docKey(`untitled-${externalDocs.size}-${untitled.toString()}`), doc);
      onDidOpenTextDocumentEmitter.fire(doc);
      return doc;
    } else if (uriOrPath && typeof uriOrPath === 'object' && typeof uriOrPath.fsPath === 'string') {
      uri = uriOrPath;
    } else {
      throw new Error('Unsupported openTextDocument argument');
    }
    if (uri.scheme !== 'file') {
      if (uri.scheme === 'untitled') {
        const existing = [...externalDocs.values()].find((doc) => doc.uri.toString() === uri.toString());
        if (existing) return existing;
        const doc = createDocument({ uri, text: '', languageId: languageIdForPath(uri.fsPath), isUntitled: true });
        externalDocs.set(docKey(`${uri.toString()}-${Math.random()}`), doc);
        onDidOpenTextDocumentEmitter.fire(doc);
        return doc;
      }
      throw new Error(`Unsupported URI scheme '${uri.scheme}'`);
    }
    const key = docKey(uri.fsPath);
    if (liveDocs.has(key)) return liveDocs.get(key);
    if (externalDocs.has(key)) return externalDocs.get(key);
    const result = await request('workspace.readFile', { path: uri.fsPath });
    const bytes = result && Array.isArray(result.data) ? result.data : [];
    const text = Buffer.from(bytes).toString('utf8');
    const document = createDocument({
      uri,
      text,
      languageId: languageIdForPath(uri.fsPath),
      version: 1,
      isDirty: false,
    });
    externalDocs.set(key, document);
    onDidOpenTextDocumentEmitter.fire(document);
    return document;
  }

  async function showTextDocument(documentOrUri, options) {
    let document;
    let uri;
    if (documentOrUri && documentOrUri.uri instanceof Uri) {
      document = documentOrUri;
      uri = documentOrUri.uri;
    } else if (documentOrUri instanceof Uri) {
      uri = documentOrUri;
      document = await openTextDocument(uri);
    } else if (typeof documentOrUri === 'string') {
      uri = Uri.file(path.resolve(documentOrUri));
      document = await openTextDocument(uri);
    } else {
      throw new Error('window.showTextDocument expects a TextDocument or Uri');
    }
    if (uri.scheme !== 'file') return undefined;
    const opts = options && typeof options === 'object' ? options : {};
    const result = await requestPending('window.showTextDocument', {
      path: uri.fsPath,
      preserveFocus: !!opts.preserveFocus,
      preview: opts.preview !== false,
      selection: opts.selection instanceof Range ? rangeDto(opts.selection) : null,
    });
    if (result === false) return undefined;
    return editorForPath(uri.fsPath) || createTextEditor(uri.fsPath, editorStates.get(docKey(uri.fsPath)));
  }

  function createTextEditorDecorationType(options) {
    const key = `dec${Math.random().toString(36).slice(2)}`;
    const opts = options && typeof options === 'object' ? options : {};
    notify('editor.createDecoration', {
      key,
      backgroundColor: opts.backgroundColor === undefined ? '' : String(opts.backgroundColor),
      border: opts.border === undefined ? '' : String(opts.border),
      borderColor: opts.borderColor === undefined ? '' : String(opts.borderColor),
      borderStyle: opts.borderStyle === undefined ? '' : String(opts.borderStyle),
      borderWidth: opts.borderWidth === undefined ? '' : String(opts.borderWidth),
      overviewRulerColor: opts.overviewRulerColor === undefined ? '' : String(opts.overviewRulerColor),
      after: opts.after && opts.after.contentText ? String(opts.after.contentText) : '',
      before: opts.before && opts.before.contentText ? String(opts.before.contentText) : '',
      isWholeLine: !!opts.isWholeLine,
    });
    return {
      key,
      dispose() {
        notify('editor.disposeDecoration', { key });
      },
    };
  }

  function setDecorations(typeOrKey, ranges) {
    const key = typeof typeOrKey === 'string' ? typeOrKey : typeOrKey && typeOrKey.key;
    const editor = activeEditor();
    if (key) editorForKeyDecorations(key, editor, ranges);
  }

  function editorForKeyDecorations(key, editor, ranges) {
    if (!host.transport) return;
    notify('editor.setDecorations', {
      key,
      path: editor && editor.document ? editor.document.fileName : '',
      ranges: (Array.isArray(ranges) ? ranges : []).slice(0, 2000).map((item) => {
        const range = item instanceof Range ? item : item && item.range instanceof Range ? item.range : new Range(0, 0, 0, 0);
        const hover = item && item.hoverMessage ? markdownContents(item.hoverMessage) : '';
        return { range: rangeDto(range), hoverMessage: hover };
      }),
    });
  }

  return {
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
    },
    reset,
    initialize,
    handleNotification,
    activeEditor,
    visibleEditors,
    textDocuments,
    openTextDocument,
    showTextDocument,
    createFileSystemWatcher,
    findFiles,
    applyWorkspaceEdit,
    saveAll,
    serializeWorkspaceEdit,
    createDiagnosticCollection,
    getDiagnostics,
    registerProvider,
    invokeProvider,
    showQuickPick,
    createQuickPick,
    showInputBox,
    showOpenDialog,
    showSaveDialog,
    createInputBox,
    showMessage,
    withProgress,
    createTextEditorDecorationType,
    setDecorations,
    cancelProgressToken(tokenId) {
      const cts = progressTokens.get(String(tokenId || ''));
      if (cts) cts.cancel();
      return !!cts;
    },
    openTextDocumentFromLive,
  };

  function openTextDocumentFromLive(fsPath) {
    return liveDocs.get(docKey(fsPath));
  }
}

module.exports = { createEditorHost };
