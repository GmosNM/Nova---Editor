'use strict';

const context = {
  state: {
    extensionId: '',
    extensionName: '',
    publisher: '',
    version: '',
    extensionPath: '',
    extensionUri: null,
    manifest: {},
    workspaceFolders: [],
    workspaceTrusted: false,
    remoteName: '',
    remoteAuthority: '',
    remoteMappings: [],
    configuration: {},
    globalStoragePath: '',
    storagePath: '',
    extensionExports: undefined,
    isActive: false,
  },
  transport: null,
  commands: new Map(),
  outputChannels: new Set(),
  statusItems: new Map(),
  nextStatusItem: 1,
  warned: new Set(),
};

module.exports = context;
