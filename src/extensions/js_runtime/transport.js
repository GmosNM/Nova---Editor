'use strict';

const readline = require('node:readline');

const rawStdoutWrite = process.stdout.write.bind(process.stdout);

// stdout carries NDJSON protocol frames. Extension console output is redirected
// to stderr so it can never corrupt the host transport.
process.stdout.write = function novaRedirectStdout(chunk, encoding, callback) {
  return process.stderr.write(chunk, encoding, callback);
};

class Transport {
  constructor() {
    this.nextId = 1;
    this.pending = new Map();
    this.requestHandler = null;
    this.notificationHandler = null;
    this.closed = false;
    this.onClose = null;
    const rl = readline.createInterface({ input: process.stdin, crlfDelay: Infinity });
    rl.on('line', (line) => this.handleLine(line));
    rl.on('close', () => {
      this.close();
      if (typeof this.onClose === 'function') {
        try {
          this.onClose();
        } catch (_) {
          // ignore close callback failures
        }
      }
    });
  }

  setRequestHandler(handler) {
    this.requestHandler = handler;
  }

  setNotificationHandler(handler) {
    this.notificationHandler = handler;
  }

  send(message) {
    if (this.closed) return;
    try {
      rawStdoutWrite(`${JSON.stringify(message)}\n`);
    } catch (error) {
      process.stderr.write(`[nova-js-host] failed to encode protocol message: ${describeError(error)}\n`);
    }
  }

  notify(method, params) {
    this.send({ method, params: params === undefined ? null : params });
  }

  request(method, params) {
    if (this.closed) {
      return Promise.reject(new Error('Nova extension host connection is closed'));
    }
    const id = this.nextId++;
    return new Promise((resolve, reject) => {
      this.pending.set(id, { resolve, reject, method });
      this.send({ id, method, params: params === undefined ? null : params });
    });
  }

  log(level, message) {
    this.notify('log', { level, message: String(message) });
  }

  handleLine(line) {
    if (!line || !line.trim()) return;
    let message;
    try {
      message = JSON.parse(line);
    } catch (_) {
      process.stderr.write(`[nova-js-host] invalid protocol frame from Nova: ${String(line).slice(0, 200)}\n`);
      return;
    }
    if (!message || typeof message !== 'object') return;
    const hasId = Object.prototype.hasOwnProperty.call(message, 'id');
    const hasMethod = typeof message.method === 'string';
    if (hasId && !hasMethod && (Object.prototype.hasOwnProperty.call(message, 'result') || Object.prototype.hasOwnProperty.call(message, 'error'))) {
      const entry = this.pending.get(message.id);
      if (!entry) return;
      this.pending.delete(message.id);
      if (message.error) {
        const error = new Error(message.error.message || `Nova request '${entry.method}' failed`);
        if (message.error.stack) error.stack = message.error.stack;
        if (message.error.code !== undefined) error.code = message.error.code;
        entry.reject(error);
      } else {
        entry.resolve(message.result === undefined ? null : message.result);
      }
      return;
    }
    if (hasId && hasMethod) {
      this.handleRequest(message);
      return;
    }
    if (hasMethod && this.notificationHandler) {
      try {
        this.notificationHandler(message.method, message.params);
      } catch (error) {
        process.stderr.write(`[nova-js-host] notification handler failed: ${describeError(error)}\n`);
      }
    }
  }

  async handleRequest(message) {
    const respond = (payload) => this.send({ id: message.id, ...payload });
    if (!this.requestHandler) {
      respond({ error: { message: `No request handler registered for '${message.method}'` } });
      return;
    }
    try {
      const result = await this.requestHandler(message.method, message.params || {});
      respond({ result: result === undefined ? null : result });
    } catch (error) {
      respond({
        error: {
          message: error && error.message ? String(error.message) : String(error),
          stack: error && error.stack ? String(error.stack) : undefined,
        },
      });
    }
  }

  close() {
    if (this.closed) return;
    this.closed = true;
    for (const entry of this.pending.values()) {
      entry.reject(new Error('Nova extension host connection closed'));
    }
    this.pending.clear();
  }
}

function describeError(error) {
  if (error && typeof error === 'object') {
    if (error.stack) return String(error.stack);
    if (error.message) return String(error.message);
  }
  return String(error);
}

let activeTransport = null;

function setTransport(transport) {
  activeTransport = transport;
  return transport;
}

function getTransport() {
  if (!activeTransport) activeTransport = new Transport();
  return activeTransport;
}

module.exports = {
  Transport,
  setTransport,
  getTransport,
  describeError,
};
