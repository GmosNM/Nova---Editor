'use strict';

const path = require('node:path');
const fs = require('node:fs');
const Module = require('node:module');
const { pathToFileURL } = require('node:url');
const { Transport, setTransport, describeError } = require('./transport.js');
const host = require('./host_context.js');

const transport = setTransport(new Transport());
host.transport = transport;
transport.onClose = () => process.exit(0);

const originalResolveFilename = Module._resolveFilename;
Module._resolveFilename = function novaResolveFilename(request, parent, isMain, options) {
  if (request === '@nova/api') return path.join(__dirname, 'nova.js');
  return originalResolveFilename.call(this, request, parent, isMain, options);
};

if (typeof Module.registerHooks === 'function') {
  const novaEsmUrl = pathToFileURL(path.join(__dirname, 'nova.mjs')).href;
  Module.registerHooks({
    resolve(specifier, context, nextResolve) {
      if (specifier === '@nova/api') {
        return { url: novaEsmUrl, shortCircuit: true };
      }
      return nextResolve(specifier, context);
    },
  });
}

let runtimeModule = null;
let apiModule = null;
const extension = {
  active: false,
  activate: null,
  activateThis: undefined,
  deactivate: null,
  deactivateThis: undefined,
  moduleExports: undefined,
  context: null,
};

function getRuntime() {
  if (!runtimeModule) runtimeModule = require('./runtime.js');
  return runtimeModule;
}

function getApi() {
  if (!apiModule) apiModule = require('./nova.js');
  return apiModule;
}

function resolveMainPath(extensionPath, mainRelative) {
  if (!mainRelative || typeof mainRelative !== 'string') {
    throw new Error('Extension manifest does not declare a main entry point');
  }
  const root = fs.realpathSync(extensionPath);
  const candidate = path.resolve(root, mainRelative);
  const relative = path.relative(root, candidate);
  if (!relative || relative === '..' || relative.startsWith(`..${path.sep}`) || path.isAbsolute(relative)) {
    throw new Error(`Entry point '${mainRelative}' escapes the extension package`);
  }
  const candidates = [candidate];
  if (!path.extname(candidate)) {
    for (const extension of ['.js', '.cjs', '.mjs']) candidates.push(candidate + extension);
  }
  for (const current of candidates) {
    let stat;
    try {
      stat = fs.statSync(current);
    } catch (_) {
      continue;
    }
    if (stat.isFile()) return current;
    throw new Error(`Entry point '${mainRelative}' is not a file`);
  }
  throw new Error(`Entry point '${mainRelative}' was not found`);
}

function createMemento(store, scope) {
  return {
    keys() {
      return Object.keys(store);
    },
    get(key, defaultValue) {
      return Object.prototype.hasOwnProperty.call(store, key) ? store[key] : defaultValue;
    },
    async update(key, value) {
      const keyText = String(key);
      if (!keyText) throw new Error('Memento key must be a non-empty string');
      if (value === undefined) {
        await transport.request('state.update', { scope, key: keyText, delete: true });
        delete store[keyText];
      } else {
        await transport.request('state.update', { scope, key: keyText, value });
        store[keyText] = value;
      }
    },
  };
}

function createEnvironmentVariables() {
  const entries = new Map();
  const collection = {
    replace(variable, value) {
      entries.set(variable, { value: String(value), type: 'replace' });
    },
    append(variable, value) {
      entries.set(variable, { value: String(value), type: 'append' });
    },
    prepend(variable, value) {
      entries.set(variable, { value: String(value), type: 'prepend' });
    },
    get(variable) {
      return entries.get(variable);
    },
    forEach(callback, thisArg) {
      for (const [key, value] of entries) callback.call(thisArg, key, value, collection);
    },
    delete(variable) {
      entries.delete(variable);
    },
    clear() {
      entries.clear();
    },
    [Symbol.iterator]() {
      return entries.entries();
    },
  };
  return collection;
}

function createContext(nova) {
  const extensionPath = host.state.extensionPath;
  const storagePath = host.state.storagePath || '';
  const globalStoragePath = host.state.globalStoragePath || '';
  const logDirectory = path.join(globalStoragePath || extensionPath, 'logs');
  try {
    if (storagePath) fs.mkdirSync(storagePath, { recursive: true });
    if (globalStoragePath) fs.mkdirSync(globalStoragePath, { recursive: true });
    fs.mkdirSync(logDirectory, { recursive: true });
  } catch (error) {
    transport.log('warn', `Could not prepare extension storage directories: ${describeError(error)}`);
  }
  const workspaceStateStore =
    host.state.workspaceState && typeof host.state.workspaceState === 'object' ? { ...host.state.workspaceState } : {};
  const globalStateStore =
    host.state.globalState && typeof host.state.globalState === 'object' ? { ...host.state.globalState } : {};
  const secretsEmitter = new nova.EventEmitter();
  const extensionUri = host.state.extensionUri || nova.Uri.file(extensionPath);
  const manifest = host.state.manifest && typeof host.state.manifest === 'object' ? host.state.manifest : {};
  const extensionDescriptor = {
    id: host.state.extensionId,
    extensionPath,
    extensionUri,
    manifest,
    get isActive() {
      return host.state.isActive === true;
    },
    get exports() {
      return host.state.extensionExports;
    },
    async activate() {
      return host.state.extensionExports;
    },
  };
  return {
    subscriptions: [],
    extensionPath,
    extensionUri,
    manifest,
    asAbsolutePath(relativePath) {
      return path.resolve(extensionPath, String(relativePath == null ? '' : relativePath));
    },
    globalStoragePath,
    globalStorageUri: nova.Uri.file(globalStoragePath || extensionPath),
    logPath: logDirectory,
    logUri: nova.Uri.file(logDirectory),
    storagePath: storagePath || undefined,
    storageUri: storagePath ? nova.Uri.file(storagePath) : undefined,
    extensionMode: nova.ExtensionMode ? nova.ExtensionMode.Production : 1,
    extension: extensionDescriptor,
    workspaceState: createMemento(workspaceStateStore, 'workspace'),
    globalState: createMemento(globalStateStore, 'global'),
    secrets: {
      async get(key) {
        const result = await transport.request('secrets.get', { key: String(key) });
        return result && typeof result.value === 'string' ? result.value : undefined;
      },
      async store(key, value) {
        const keyText = String(key);
        await transport.request('secrets.store', { key: keyText, value: String(value) });
        secretsEmitter.fire({ key: keyText });
      },
      async delete(key) {
        const keyText = String(key);
        await transport.request('secrets.delete', { key: keyText });
        secretsEmitter.fire({ key: keyText });
      },
      onDidChange: secretsEmitter.event,
    },
    environmentVariables: createEnvironmentVariables(),
  };
}

function pickExport(loaded, name, allowDefaultFunction) {
  if (!loaded) return null;
  if (allowDefaultFunction && typeof loaded === 'function' && name === 'activate') {
    return { fn: loaded, owner: undefined };
  }
  if (typeof loaded[name] === 'function') {
    return { fn: loaded[name], owner: typeof loaded === 'object' ? loaded : undefined };
  }
  const fallback = loaded.default;
  if (allowDefaultFunction && typeof fallback === 'function' && name === 'activate') {
    return { fn: fallback, owner: undefined };
  }
  if (fallback && typeof fallback === 'object' && typeof fallback[name] === 'function') {
    return { fn: fallback[name], owner: fallback };
  }
  return null;
}

async function loadExtensionModule(mainPath, mainRelative) {
  try {
    const resolved = require.resolve(mainPath);
    delete require.cache[resolved];
    return require(mainPath);
  } catch (error) {
    const code = error && error.code;
    const message = String(error && error.message ? error.message : error);
    const isEsm = code === 'ERR_REQUIRE_ESM' || /is an ES module|require\(\) of ES Module/i.test(message);
    if (!isEsm) {
      throw new Error(`Failed to load '${mainRelative}': ${describeError(error)}`);
    }
    if (typeof Module.registerHooks !== 'function') {
      throw new Error(
        `Failed to load ES module '${mainRelative}': this Node.js version cannot map '@nova/api' for ES modules (use Node.js 22.15+ or a CommonJS entry point)`,
      );
    }
    try {
      const url = `${pathToFileURL(mainPath).href}?nova=${Date.now()}-${Math.random().toString(36).slice(2)}`;
      return await import(url);
    } catch (importError) {
      throw new Error(`Failed to load '${mainRelative}': ${describeError(importError)}`);
    }
  }
}

async function handleActivate(params) {
  if (extension.active) {
    return {
      activated: true,
      alreadyActive: true,
      extensionId: host.state.extensionId,
    };
  }
  const extensionPath = String(params.extensionPath || '');
  const mainRelative = String(params.main || '');
  const mainPath = resolveMainPath(extensionPath, mainRelative);
  const nova = getApi();
  const manifest = params.manifest && typeof params.manifest === 'object' ? params.manifest : {};

  Object.assign(host.state, {
    extensionId: String(params.extensionId || ''),
    extensionName: String(params.extensionName || params.displayName || params.extensionId || ''),
    publisher: String(params.publisher || ''),
    version: String(params.version || '0.0.0'),
    extensionPath: fs.realpathSync(extensionPath),
    extensionUri: nova.Uri.file(fs.realpathSync(extensionPath)),
    manifest,
    workspaceFolders: Array.isArray(params.workspaceFolders) ? params.workspaceFolders : [],
    workspaceTrusted: params.workspaceTrusted !== false,
    remoteName: typeof params.remoteName === 'string' ? params.remoteName : '',
    remoteAuthority: typeof params.remoteAuthority === 'string' ? params.remoteAuthority : '',
    remoteMappings: Array.isArray(params.remoteMappings) ? params.remoteMappings : [],
    languages: Array.isArray(params.languages) ? params.languages : [],
    configuration: params.configuration && typeof params.configuration === 'object' ? { ...params.configuration } : {},
    workspaceState: params.workspaceState && typeof params.workspaceState === 'object' ? { ...params.workspaceState } : {},
    globalState: params.globalState && typeof params.globalState === 'object' ? { ...params.globalState } : {},
    globalStoragePath: String(params.globalStoragePath || ''),
    storagePath: String(params.storagePath || ''),
    extensionExports: undefined,
    isActive: false,
  });
  const runtime = getRuntime();
  if (typeof runtime.__novaInitialize === 'function') {
    runtime.__novaInitialize(params);
  }

  extension.context = createContext(nova);
  extension.moduleExports = undefined;
  extension.activate = null;
  extension.activateThis = undefined;
  extension.deactivate = null;
  extension.deactivateThis = undefined;

  const loaded = await loadExtensionModule(mainPath, mainRelative);
  extension.moduleExports = loaded;
  host.state.extensionExports = loaded;

  const activateEntry = pickExport(loaded, 'activate', true);
  const deactivateEntry = pickExport(loaded, 'deactivate', false);
  extension.activate = activateEntry ? activateEntry.fn : null;
  extension.activateThis = activateEntry ? activateEntry.owner : undefined;
  extension.deactivate = deactivateEntry ? deactivateEntry.fn : null;
  extension.deactivateThis = deactivateEntry ? deactivateEntry.owner : undefined;

  host.state.isActive = true;
  try {
    if (extension.activate) {
      const result = extension.activate.call(extension.activateThis, extension.context);
      if (result && typeof result.then === 'function') await result;
      host.state.extensionExports = result === undefined ? loaded : result;
    }
  } catch (error) {
    host.state.isActive = false;
    disposeSubscriptions(extension.context);
    transport.log('error', `Activation failed: ${describeError(error)}`);
    throw error;
  }
  extension.active = true;
  transport.log('info', `Activated ${host.state.extensionId} v${host.state.version}`);
  return {
    activated: true,
    extensionId: host.state.extensionId,
    main: mainRelative,
  };
}

function normalizeCommandResult(value) {
  if (value === undefined) return null;
  if (typeof value === 'bigint') return value.toString();
  if (typeof value === 'function' || typeof value === 'symbol') return null;
  try {
    JSON.stringify(value);
    return value;
  } catch (_) {
    return String(value);
  }
}

async function handleExecuteCommand(params) {
  if (!extension.active) {
    throw new Error(`Extension '${host.state.extensionId}' is not activated`);
  }
  const command = String(params && params.command ? params.command : '');
  const entry = host.commands.get(command);
  if (!entry) {
    throw new Error(`Command '${command}' is not registered by extension '${host.state.extensionId}'`);
  }
  const args = Array.isArray(params.args) ? params.args : [];
  const result = await Promise.resolve(entry.callback.apply(entry.thisArg, args));
  return normalizeCommandResult(result);
}

function disposeSubscriptions(context) {
  if (!context || !Array.isArray(context.subscriptions)) return;
  const subscriptions = context.subscriptions.splice(0).reverse();
  for (const disposable of subscriptions) {
    try {
      if (disposable && typeof disposable.dispose === 'function') disposable.dispose();
    } catch (error) {
      transport.log('warn', `Dispose failed: ${describeError(error)}`);
    }
  }
}

async function handleDeactivate() {
  if (!extension.active) {
    return { deactivated: false, extensionId: host.state.extensionId };
  }
  let failure = null;
  if (extension.deactivate) {
    try {
      const result = extension.deactivate.call(extension.deactivateThis, extension.context);
      if (result && typeof result.then === 'function') await result;
    } catch (error) {
      failure = error;
      transport.log('error', `Deactivate failed: ${describeError(error)}`);
    }
  }
  disposeSubscriptions(extension.context);
  for (const item of host.statusItems.values()) {
    try {
      item.dispose();
    } catch (_) {
      // best effort cleanup
    }
  }
  host.statusItems.clear();
  for (const channel of host.outputChannels) {
    try {
      channel.dispose();
    } catch (_) {
      // best effort cleanup
    }
  }
  host.outputChannels.clear();
  host.commands.clear();
  extension.active = false;
  host.state.isActive = false;
  if (failure) throw failure;
  transport.log('info', `Deactivated ${host.state.extensionId}`);
  return { deactivated: true, extensionId: host.state.extensionId };
}

transport.setRequestHandler(async (method, params) => {
  const runtime = getRuntime();
  switch (method) {
    case 'activate':
      return handleActivate(params);
    case 'executeCommand':
      return handleExecuteCommand(params);
    case 'deactivate':
      return handleDeactivate();
    case 'language/invoke':
      return runtime.__novaInvokeProvider(params || {});
    case 'tree/getChildren':
      return runtime.__novaTreeChildren(params || {});
    case 'webviewView/resolve':
      return runtime.__novaResolveWebviewView(params || {});
    case 'tasks/provideTasks':
      return runtime.__novaProvideTasks(params || {});
    case 'debug/resolveConfiguration':
      return runtime.__novaResolveDebugConfiguration(params || {});
    case 'debug/resolveAdapter':
      return runtime.__novaResolveDebugAdapter(params || {});
    case 'uri/handle':
      return runtime.__novaHandleUri(params || {});
    default:
      throw new Error(`Unknown host request '${method}'`);
  }
});

process.on('uncaughtException', (error) => {
  const text = describeError(error);
  transport.log('error', `Uncaught exception: ${text}`);
  process.stderr.write(`[nova-js-host] uncaught exception: ${text}\n`);
  process.exit(1);
});

process.on('unhandledRejection', (reason) => {
  transport.log('error', `Unhandled promise rejection: ${describeError(reason)}`);
});
