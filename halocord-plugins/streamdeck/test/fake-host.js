'use strict';
// A stand-in Stream Deck: a tiny websocket server that starts the plugin the
// way Stream Deck does, records every message it sends, and lets a test send
// it Stream Deck events. Text frames only, which is all the SDK uses.

const http = require('node:http');
const crypto = require('node:crypto');
const { spawn } = require('node:child_process');
const path = require('node:path');

function frame(text) {
  const data = Buffer.from(text, 'utf8');
  let head;
  if (data.length < 126) head = Buffer.from([0x81, data.length]);
  else if (data.length < 65536) {
    head = Buffer.alloc(4);
    head[0] = 0x81; head[1] = 126; head.writeUInt16BE(data.length, 2);
  } else {
    head = Buffer.alloc(10);
    head[0] = 0x81; head[1] = 127; head.writeBigUInt64BE(BigInt(data.length), 2);
  }
  return Buffer.concat([head, data]);
}

/** Pulls whole frames out of `buffer`; returns [messages, rest]. */
function unframe(buffer) {
  const out = [];
  for (;;) {
    if (buffer.length < 2) break;
    const op = buffer[0] & 0x0f;
    let length = buffer[1] & 0x7f;
    let at = 2;
    if (length === 126) { if (buffer.length < 4) break; length = buffer.readUInt16BE(2); at = 4; }
    else if (length === 127) { if (buffer.length < 10) break; length = Number(buffer.readBigUInt64BE(2)); at = 10; }
    const masked = (buffer[1] & 0x80) !== 0;
    const maskAt = at;
    if (masked) at += 4;
    if (buffer.length < at + length) break;
    const payload = Buffer.from(buffer.subarray(at, at + length));
    if (masked) for (let i = 0; i < payload.length; i += 1) payload[i] ^= buffer[maskAt + (i % 4)];
    if (op === 1) out.push(payload.toString('utf8'));
    if (op === 8) out.push(null);
    buffer = buffer.subarray(at + length);
  }
  return [out, buffer];
}

class FakeHost {
  constructor() {
    this.messages = [];
    this.waiters = [];
    this.socket = null;
    this.child = null;
    this.stderr = '';
  }

  async start(pluginDir, env) {
    this.server = http.createServer();
    this.server.on('upgrade', (req, socket) => {
      const accept = crypto.createHash('sha1')
        .update(req.headers['sec-websocket-key'] + '258EAFA5-E914-47DA-95CA-C5AB0DC85B11').digest('base64');
      socket.write(`HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: ${accept}\r\n\r\n`);
      this.socket = socket;
      let rest = Buffer.alloc(0);
      socket.on('data', (chunk) => {
        const [messages, left] = unframe(Buffer.concat([rest, chunk]));
        rest = left;
        for (const text of messages) {
          if (text === null) { socket.end(); continue; }
          const message = JSON.parse(text);
          this.messages.push(message);
          this.waiters = this.waiters.filter((w) => !(w.test(message) && (w.resolve(message), true)));
        }
      });
      socket.on('error', () => {});
    });
    await new Promise((resolve) => this.server.listen(0, '127.0.0.1', resolve));
    const port = this.server.address().port;
    this.child = spawn(process.execPath, [
      path.join(pluginDir, 'code', 'plugin.js'),
      '-port', String(port), '-pluginUUID', 'TESTPLUGINUUID', '-registerEvent', 'registerPlugin', '-info', '{}',
    ], { env: { ...process.env, ...env }, stdio: ['ignore', 'pipe', 'pipe'], windowsHide: true });
    this.child.stdout.on('data', (d) => { this.stdout = (this.stdout || '') + d; });
    this.child.stderr.on('data', (d) => { this.stderr += d; });
    return this.waitFor((m) => m.event === 'registerPlugin', 5000);
  }

  send(message) {
    this.socket.write(frame(JSON.stringify(message)));
  }

  waitFor(test, ms = 3000) {
    const found = this.messages.find(test);
    if (found) return Promise.resolve(found);
    return new Promise((resolve, reject) => {
      const waiter = { test, resolve };
      this.waiters.push(waiter);
      setTimeout(() => {
        this.waiters = this.waiters.filter((w) => w !== waiter);
        reject(new Error(`timed out waiting; stderr: ${this.stderr.slice(-400)}`));
      }, ms);
    });
  }

  /** Messages for one key since `from`. */
  for(context, from = 0) {
    return this.messages.slice(from).filter((m) => m.context === context);
  }

  async stop() {
    if (this.socket) {
      this.socket.write(Buffer.from([0x88, 0x00]));
      this.socket.end();
    }
    if (this.child && this.child.exitCode === null) {
      await new Promise((resolve) => {
        const timer = setTimeout(() => { this.child.kill(); resolve(); }, 3000);
        this.child.once('exit', () => { clearTimeout(timer); resolve(); });
      });
    }
    await new Promise((resolve) => this.server.close(resolve));
  }
}

module.exports = { FakeHost };
