'use strict';
// HaloCord's Stream Deck keys for HaloCord. Stream Deck starts this with its
// own Node and talks to it over a websocket. HaloCord's hc-deck plugin talks
// to the bridge this file starts on 127.0.0.1 (see bridge.js).

const fs = require('node:fs');
const path = require('node:path');
const { ACTIONS, offline, unavailable } = require('./actions.js');
const { key, dataUri } = require('./icons.js');
const { Bridge } = require('./bridge.js');
const { DEFAULTS, DESCRIBE, clean } = require('./config.js');

const PREFIX = 'com.davidhifi.halocord.';
const VERSION = require('../manifest.json').Version.split('.').slice(0, 3).join('.');
const DATA = path.join(process.env.APPDATA || path.join(process.env.USERPROFILE || '.', 'AppData', 'Roaming'), 'HaloCord-Deck');
const LOG_FILE = path.join(DATA, 'deck.log');
const LOG_CAP = 256 * 1024;

const byId = new Map(ACTIONS.map((action) => [action.id, action]));

/** Stream Deck's arguments: -port, -pluginUUID, -registerEvent, -info. */
const args = {};
for (let i = 2; i + 1 < process.argv.length; i += 2) {
  args[process.argv[i].replace(/^-+/, '')] = process.argv[i + 1];
}

/** context -> { action, settings, state, picture, repeat } */
const keys = new Map();
let socket = null;
let config = { ...DEFAULTS, profile: 0 };
let settingsArrived = false;
let settingsTimer = null;
let holdSerial = 0;
const holds = new Map();
let listenError = '';
let clientError = 'Waiting for Stream Deck to load your client number.';
let listenTimer = null;
let redrawTimer = null;
let inspector = null;

const bridge = new Bridge({ config: () => config, dataDir: DATA });
bridge.on('log', (message) => log(message));
bridge.on('change', () => {
  drawAll();
  status();
});

function log(message) {
  const line = `${new Date().toISOString()} ${message}`;
  console.log(line);
  send({ event: 'logMessage', payload: { message: `HaloCord deck: ${message}` } });
  try {
    fs.mkdirSync(DATA, { recursive: true });
    if (fs.existsSync(LOG_FILE) && fs.statSync(LOG_FILE).size > LOG_CAP) {
      fs.renameSync(LOG_FILE, `${LOG_FILE}.1`);
    }
    fs.appendFileSync(LOG_FILE, `${line}\n`, 'utf8');
  } catch {
    // The Stream Deck log still has the line.
  }
}

function send(message) {
  if (socket && socket.readyState === WebSocket.OPEN) socket.send(JSON.stringify(message));
}

// ---- drawing ----------------------------------------------------------------

const usesPictures = (entry) => entry.action.picture && entry.settings.ownPictures !== false;

/** What a key should show now, and whether that is a stand-in for the real thing. */
function lookFor(action) {
  const state = bridge.view();
  if (!state) return { look: offline(action, config.offlineLabel), stand: true };
  const why = action.support && state.support ? state.support[action.support] : undefined;
  if (typeof why === 'string') return { look: unavailable(action, config.naLabel), stand: true, why };
  const look = action.look(state);
  if (!state.ready && look.tone !== 'faint') look.tone = 'dim';
  return { look, stand: false };
}

function setState(context, entry, state) {
  if (state === entry.state) return;
  entry.state = state;
  send({ event: 'setState', context, payload: { state } });
}

function draw(context, entry) {
  const { look, stand } = lookFor(entry.action);
  if (usesPictures(entry)) {
    if (stand) {
      setState(context, entry, 0);
      const picture = key(look);
      if (picture !== entry.picture) {
        entry.picture = picture;
        send({ event: 'setImage', context, payload: { image: dataUri(picture), target: 0 } });
      }
    } else {
      if (entry.picture !== '') {
        // No image puts the owner's own pictures back on both states.
        entry.picture = '';
        send({ event: 'setImage', context, payload: { target: 0 } });
      }
      setState(context, entry, look.state);
    }
    return;
  }
  setState(context, entry, look.state);
  const picture = key(look);
  if (picture !== entry.picture) {
    entry.picture = picture;
    send({ event: 'setImage', context, payload: { image: dataUri(picture), target: 0 } });
  }
}

function drawAll() {
  for (const [context, entry] of keys) draw(context, entry);
}

// ---- presses ------------------------------------------------------------------

async function run(context, action, holdId) {
  const result = await bridge.press(action, holdId);
  if (!result.ok) {
    if (config.alertOnFail) send({ event: 'showAlert', context });
    log(`${action}: ${result.error}`);
  }
  drawAll();
  return result;
}

function beginHold(context, entry) {
  const action = entry.action.hold;
  const existing = holds.get(action);
  if (existing) {
    existing.keys.add(context);
    return;
  }
  const hold = { id: ++holdSerial, keys: new Set([context]), cancelled: false, repeat: null };
  holds.set(action, hold);
  const down = `${action}-down`;
  run(context, down, hold.id).then((result) => {
    if (holds.get(action) !== hold) return;
    if (!result.ok) {
      holds.delete(action);
      return;
    }
    if (config.holdRepeat <= 0) return;
    hold.repeat = setInterval(() => {
      if (!bridge.hasAction(down)) bridge.press(down, hold.id);
    }, Math.max(100, config.holdRepeat));
  });
}

function letGo(context, entry, cancelled = false) {
  const action = entry.action.hold;
  const hold = holds.get(action);
  if (!hold || !hold.keys.delete(context)) return;
  hold.cancelled ||= cancelled;
  if (hold.keys.size) return;
  holds.delete(action);
  clearInterval(hold.repeat);
  // A page change is not a physical release. Stop talking, but never
  // restore a mic merely because its key left the hardware display.
  run(context, hold.cancelled && action === 'mute-hold' ? 'mute-hold-cancel' : `${action}-up`, hold.id);
}

bridge.on('disconnected', () => {
  for (const hold of holds.values()) clearInterval(hold.repeat);
  holds.clear();
});

// ---- settings -----------------------------------------------------------------

function status() {
  if (!inspector) return;
  const state = bridge.view();
  const entry = keys.get(inspector.context);
  const action = entry ? entry.action : byId.get(String(inspector.action || '').slice(PREFIX.length));
  const why = action && action.support && state && state.support ? state.support[action.support] : undefined;
  send({
    event: 'sendToPropertyInspector',
    action: inspector.action,
    context: inspector.context,
    payload: {
      type: 'status',
      version: VERSION,
      config,
      defaults: DEFAULTS,
      describe: DESCRIBE,
      listening: bridge.port || 0,
      listenError,
      clientError,
      connected: !!state,
      lastContact: bridge.lastContact,
      sunbirdVersion: state ? state.version || '' : '',
      key: action ? { id: action.id, name: action.name, picture: !!action.picture, why: typeof why === 'string' ? why : '' } : null,
      stats: bridge.stats,
      dataDir: DATA,
    },
  });
}

async function listen() {
  clearTimeout(listenTimer);
  if (bridge.server && bridge.port === config.port) return;
  await bridge.close();
  try {
    const port = await bridge.listen(config.port);
    listenError = '';
    log(`bridge listening on 127.0.0.1:${port}`);
  } catch (error) {
    listenError = `port ${config.port}: ${error.code || error.message}`;
    log(`bridge could not start (${listenError}), trying again in 10 s`);
    listenTimer = setTimeout(listen, 10000);
  }
  status();
}

function applySettings(raw, save) {
  if (!settingsArrived) {
    status();
    return Promise.resolve();
  }
  const next = clean(raw);
  const changing = next.profile !== config.profile || next.port !== config.port || next.header !== config.header;
  if (changing && (holds.size || bridge.queue.some((job) => /-(up|down|cancel)$/.test(job.action)))) {
    clientError = 'Release the held key and wait for the client to answer before switching.';
    status();
    return Promise.resolve();
  }
  if (changing && bridge.pending.size) {
    clientError = 'The current client is still handling a key. Save again after it finishes.';
    status();
    return Promise.resolve();
  }
  clientError = next.profile ? '' : 'Enter a client number from HaloCord’s Clients panel.';
  const missing = !raw || Object.keys(DEFAULTS).some((name) => raw[name] === undefined);
  const changed = JSON.stringify(next) !== JSON.stringify(config);
  config = next;
  bridge.selectProfile(config.profile);
  if (save || missing) send({ event: 'setGlobalSettings', context: args.pluginUUID, payload: config });
  if (changed) {
    clearInterval(redrawTimer);
    redrawTimer = setInterval(() => bridge.tick(), config.redrawEvery);
    for (const entry of keys.values()) entry.picture = entry.picture === '' ? '' : 'stale';
    drawAll();
  }
  return listen();
}

// ---- Stream Deck events -------------------------------------------------------

function received(message) {
  const { event, action: uuid, context, payload } = message;
  const id = typeof uuid === 'string' && uuid.startsWith(PREFIX) ? uuid.slice(PREFIX.length) : null;
  const action = id ? byId.get(id) : null;
  switch (event) {
    case 'didReceiveGlobalSettings':
      if (!payload || !payload.settings || typeof payload.settings !== 'object' || Array.isArray(payload.settings)) return;
      clearInterval(settingsTimer);
      settingsArrived = true;
      applySettings(payload.settings, false);
      return;
    case 'willAppear': {
      if (!action) return;
      const previous = keys.get(context);
      if (previous) letGo(context, previous, true);
      // 'unknown' makes the first draw of a picture key put the owner's pictures back.
      const entry = { action, settings: (payload && payload.settings) || {}, state: -1, picture: action.picture ? 'unknown' : '' };
      keys.set(context, entry);
      draw(context, entry);
      return;
    }
    case 'willDisappear': {
      const entry = keys.get(context);
      if (entry) letGo(context, entry, true);
      keys.delete(context);
      return;
    }
    case 'didReceiveSettings': {
      const entry = keys.get(context);
      if (!entry) return;
      entry.settings = (payload && payload.settings) || {};
      entry.picture = 'stale';
      entry.state = -1;
      draw(context, entry);
      return;
    }
    case 'keyDown': {
      const entry = keys.get(context);
      if (!entry) return;
      if (!settingsArrived || !config.profile || !bridge.view()) {
        if (config.alertOnFail) send({ event: 'showAlert', context });
        return;
      }
      if (entry.action.hold) {
        beginHold(context, entry);
      } else {
        run(context, entry.action.press);
      }
      return;
    }
    case 'keyUp': {
      const entry = keys.get(context);
      if (!entry) return;
      if (entry.action.hold) letGo(context, entry);
      else {
        // Stream Deck flips a key's state by itself on release; put ours back.
        entry.state = -1;
        draw(context, entry);
      }
      return;
    }
    case 'propertyInspectorDidAppear':
      inspector = { action: uuid, context };
      status();
      return;
    case 'propertyInspectorDidDisappear':
      if (inspector && inspector.context === context) inspector = null;
      return;
    case 'sendToPlugin': {
      const type = payload && payload.type;
      if (type === 'reset') applySettings({ ...DEFAULTS }, true).then(status);
      else if (type === 'save') applySettings({ ...config, ...(payload.settings || {}) }, true).then(status);
      else if (type === 'refresh') run(context, 'refresh').then(status);
      else status();
      return;
    }
    case 'systemDidWakeUp':
      drawAll();
      return;
    default:
  }
}

function connect() {
  socket = new WebSocket(`ws://127.0.0.1:${args.port}`);
  socket.addEventListener('open', () => {
    socket.send(JSON.stringify({ event: args.registerEvent, uuid: args.pluginUUID }));
    log(`connected to Stream Deck, started ${VERSION}`);
    const request = () => send({ event: 'getGlobalSettings', context: args.pluginUUID });
    request();
    // The saved client might be a different account. Never guess while waiting.
    settingsTimer = setInterval(request, 3000);
  });
  socket.addEventListener('message', (event) => {
    try {
      received(JSON.parse(event.data));
    } catch (error) {
      log(`bad message from Stream Deck: ${error.message}`);
    }
  });
  socket.addEventListener('close', async () => {
    clearInterval(settingsTimer);
    await bridge.close();
    process.exit(0);
  });
}

if (args.port && args.pluginUUID && args.registerEvent) {
  redrawTimer = setInterval(() => bridge.tick(), config.redrawEvery);
  connect();
} else {
  module.exports = { ACTIONS, received, lookFor, bridge };
}
