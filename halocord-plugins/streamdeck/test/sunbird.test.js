'use strict';
// HaloCord's hc-deck plugin, run against a pretend Discord client and the real
// bridge. The pretend client sends a voice state (gateway op 4) through the
// plugin's hook every time its own state changes, the way Phoenix does, so the
// test sees exactly what other people would see.

const test = require('node:test');
const assert = require('node:assert');
const http = require('node:http');
const vm = require('node:vm');
const fs = require('node:fs');
const path = require('node:path');
const { Bridge } = require('../com.davidhifi.halocord.sdPlugin/code/bridge.js');
const { DEFAULTS } = require('../com.davidhifi.halocord.sdPlugin/code/config.js');

const SOURCE = fs.readFileSync(path.join(__dirname, '..', '..', 'plugins', 'hc-deck', 'hc-deck.js'), 'utf8');
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

const COMMANDS = [
  'toggle_self_mute', 'toggle_self_deaf', 'set_self_mute_deaf', 'voice_state', 'voice_input_mode',
  'set_voice_input_mode', 'set_ptt_active', 'leave_voice', 'start_stream', 'stop_stream', 'voice_screens',
  'start_camera', 'stop_camera',
];

function fetchLike(url, init = {}) {
  return new Promise((resolve, reject) => {
    const target = new URL(url);
    let body = init.body;
    if (body !== undefined && typeof body !== 'string') body = JSON.stringify(body);
    const req = http.request({
      host: target.hostname, port: target.port, path: target.pathname + target.search,
      method: init.method || 'GET', headers: init.headers || {}, agent: false,
    }, (res) => {
      let text = '';
      res.setEncoding('utf8');
      res.on('data', (part) => { text += part; });
      res.on('end', () => resolve({
        status: res.statusCode, ok: res.statusCode >= 200 && res.statusCode < 300,
        text: () => text, json: () => JSON.parse(text),
      }));
    });
    req.on('error', reject);
    if (body !== undefined) req.write(body);
    req.end();
  });
}

/** A pretend Phoenix with one voice call's worth of state. */
function pretendClient({ port, commands = COMMANDS, overrides = {}, extraScreens = [], profileNumber }) {
  const hooks = {};
  const sent = { 3: [], 4: [], 18: [], 19: [] };
  const calls = [];
  const unload = [];
  const stored = {};
  const logs = [];
  const voice = { guild_id: 'g1', channel_id: null, self_mute: false, self_deaf: false, self_video: false };
  const send = (op, d) => {
    // A hook that returns nothing leaves the message as it was.
    const out = (hooks[op] && hooks[op](JSON.parse(JSON.stringify(d)))) || d;
    sent[op].push(out);
    return out;
  };
  const sendVoice = () => send(4, voice);
  const screens = [
    { id: 'screen:main', name: 'Main', bounds: { x: 0, y: 0, width: 2560, height: 1440 } },
    { id: 'screen:left', name: 'Left', bounds: { x: -1920, y: 0, width: 1920, height: 1080 } },
    { id: 'screen:right', name: 'Right', bounds: { x: 2560, y: 0, width: 1920, height: 1080 } },
    ...extraScreens,
  ];
  // What HaloCord's loader does: the set source steers the next start only.
  let nextSource = null;
  const run = {
    hello: () => ({ commands }),
    voice_state: () => ({ ...voice }),
    voice_input_mode: () => ({ mode: 'voice_activity' }),
    voice_screens: () => screens,
    toggle_self_mute: () => { voice.self_mute = !voice.self_mute; if (!voice.self_mute) voice.self_deaf = false; sendVoice(); return null; },
    toggle_self_deaf: () => { voice.self_deaf = !voice.self_deaf; sendVoice(); return null; },
    set_self_mute_deaf: (args) => {
      if ('mute' in args) voice.self_mute = args.mute;
      if ('self_mute' in args) voice.self_mute = args.self_mute;
      if ('deaf' in args) voice.self_deaf = args.deaf;
      if ('self_deaf' in args) voice.self_deaf = args.self_deaf;
      sendVoice();
      return null;
    },
    set_voice_input_mode: () => null,
    set_ptt_active: () => null,
    start_camera: () => { voice.self_video = true; sendVoice(); return null; },
    stop_camera: () => { voice.self_video = false; sendVoice(); return null; },
    leave_voice: () => { voice.channel_id = null; sendVoice(); return null; },
    set_video_source: (args) => { nextSource = args.id; return {}; },
    start_stream: () => {
      send(18, { type: 'guild', guild_id: voice.guild_id, channel_id: voice.channel_id, source: nextSource || 'screen:main' });
      nextSource = null;
      return null;
    },
    stop_stream: () => { send(19, { stream_key: 'x' }); return null; },
    ...overrides,
  };
  const values = {};
  const phoenix = {
    profileNumber,
    deckVoice: { read: () => ({ status: 'off', mute: false, deafen: false, cutMic: false, guard: '0', revision: '0' }) },
    settings: {
      define(schema) {
        for (const [name, entry] of Object.entries(schema)) values[name] = entry.default;
        Object.assign(values, { port, wait: 1000, retry: 100, push: 100 });
        return values;
      },
    },
    storage: { get: (k) => stored[k], set: (k, v) => { stored[k] = JSON.parse(JSON.stringify(v)); } },
    log: { info: (m) => logs.push(m), warn: (m) => logs.push(m), error: (m) => logs.push(m), debug: () => {} },
    onUnload: (fn) => unload.push(fn),
    sleep,
    fetch: fetchLike,
    gateway: { onSend(op, handler) { hooks[op] = handler; return () => { delete hooks[op]; }; } },
    discord: {
      me: async () => ({ id: '42' }),
      async command(name, args) {
        calls.push([name, args]);
        // set_video_source is HaloCord's own, so Discord's list never has it.
        if (!commands.includes(name) && name !== 'hello' && name !== 'set_video_source') throw new Error(`unknown variant \`${name}\``);
        const fn = run[name];
        if (!fn) throw new Error(`unknown variant \`${name}\``);
        return fn(args || {});
      },
    },
  };
  return { phoenix, hooks, sent, calls, voice, sendVoice, send, values, stored, logs, stop: () => unload.forEach((fn) => fn()) };
}

async function setup(t, options = {}) {
  const config = { ...DEFAULTS, jobTimeout: 3000 };
  const bridge = new Bridge({ config: () => config });
  const port = await bridge.listen(0);
  const client = pretendClient({ port, ...options });
  vm.runInNewContext(SOURCE, { phoenix: client.phoenix }, { filename: 'hc-deck.js' });
  t.after(async () => {
    client.stop();
    await sleep(1200);
    await bridge.close();
  });
  for (let i = 0; i < 50 && !bridge.view(); i += 1) await sleep(50);
  assert.ok(bridge.view(), 'hc-deck never reached the bridge');
  // Join a call.
  client.voice.channel_id = 'c1';
  client.sendVoice();
  return { bridge, client };
}

const lastVoice = (client) => client.sent[4][client.sent[4].length - 1];
// Objects made inside the sandbox have its own prototypes; compare plain copies.
const plain = (value) => JSON.parse(JSON.stringify(value));

test('a failed Push to Talk release retries only the stop command', async (t) => {
  const pressed = [];
  const { bridge } = await setup(t, { overrides: { set_ptt_active(args) {
    const active = args.active ?? args.value;
    pressed.push(active);
    if (!active && pressed.length <= 3) throw new Error('Device busy');
    return null;
  } } });
  assert.equal((await bridge.press('talk-down', 78)).ok, true);
  assert.equal((await bridge.press('talk-up', 78)).ok, false);
  for (let i = 0; i < 30 && bridge.view().talking; i++) await sleep(100);
  assert.equal(bridge.view().talking, false);
  assert.deepEqual(pressed, [true, false, false, false]);
});

test('a stuck Push to Talk release never blocks Leave or admits another down', async (t) => {
  const pressed = [];
  const { bridge } = await setup(t, { overrides: { set_ptt_active(args) {
    const active = args.active ?? args.value;
    pressed.push(active);
    if (!active) throw new Error('Device busy');
    return null;
  } } });
  assert.equal((await bridge.press('talk-down', 78)).ok, true);
  assert.equal((await bridge.press('talk-up', 78)).ok, false);
  const duplicate = await bridge.press('talk-down', 79);
  assert.equal(duplicate.ok, false);
  assert.match(duplicate.error, /releasing/);
  assert.equal((await bridge.press('leave')).ok, true);
  assert.equal(pressed.filter(Boolean).length, 1);
});

test('real keys use the client\'s own commands', async (t) => {
  const { bridge, client } = await setup(t);

  const mute = await bridge.press('mute');
  assert.deepStrictEqual([mute.ok, mute.via], [true, 'toggle_self_mute']);
  assert.strictEqual(bridge.view().mute, true);
  assert.strictEqual(lastVoice(client).self_mute, true);
  await bridge.press('mute');

  assert.strictEqual((await bridge.press('deafen')).via, 'toggle_self_deaf');
  assert.strictEqual(bridge.view().deafen, true);
  await bridge.press('deafen');

  assert.strictEqual((await bridge.press('camera')).via, 'start_camera');
  assert.strictEqual(bridge.view().camera, true);
  assert.strictEqual((await bridge.press('camera')).via, 'stop_camera');
  assert.strictEqual(bridge.view().camera, false);

  const mode = await bridge.press('voice-mode');
  assert.ok(mode.ok);
  assert.strictEqual(bridge.view().pttMode, true);

  assert.ok((await bridge.press('talk-down')).ok);
  assert.strictEqual(bridge.view().talking, true);
  assert.ok((await bridge.press('talk-up')).ok);
  assert.strictEqual(bridge.view().talking, false);

  assert.ok((await bridge.press('mute-hold-down')).ok);
  assert.strictEqual(bridge.view().mute, true);
  assert.ok((await bridge.press('mute-hold-up')).ok);
  assert.strictEqual(bridge.view().mute, true);
  assert.strictEqual(bridge.view().muteHeld, false);
  assert.ok((await bridge.press('mute')).ok);
  assert.strictEqual(bridge.view().mute, false);

  // Screens: slot 1 is left of the main screen, 2 the main one, 3 the right, 4 none.
  const left = await bridge.press('screen-1');
  assert.ok(left.ok, left.error);
  assert.strictEqual(client.sent[18].at(-1).source, 'screen:left');
  let view = bridge.view();
  assert.deepStrictEqual(view.screens.map((s) => [s.present, s.active]), [[true, true], [true, false], [true, false], [false, false]]);
  // Another screen key jumps to that screen.
  assert.ok((await bridge.press('screen-3')).ok);
  assert.strictEqual(client.sent[18].at(-1).source, 'screen:right');
  // The same key again stops sharing.
  assert.ok((await bridge.press('screen-3')).ok);
  view = bridge.view();
  assert.strictEqual(view.sharing, false);
  assert.strictEqual((await bridge.press('screen-4')).ok, false);

  assert.strictEqual((await bridge.press('leave')).via, 'leave_voice');
  assert.strictEqual(bridge.view().inCall, false);
  // Leaving never closes the gateway connection itself.
  assert.ok(!client.calls.some(([n]) => /^disconnect$|logout|close/i.test(n)));
  const again = await bridge.press('leave');
  assert.ok(again.ok);
});

const TOP = { id: 'screen:top', name: 'Top', bounds: { x: 321, y: -1080, width: 1920, height: 1080 } };
const SLOTS = ['screen:left', 'screen:main', 'screen:right', 'screen:top'];

test('each screen key shares its own screen and stops it again', async (t) => {
  const { bridge, client } = await setup(t, { extraScreens: [TOP] });
  for (const [index, source] of SLOTS.entries()) {
    const key = `screen-${index + 1}`;
    const started = await bridge.press(key);
    assert.ok(started.ok, started.error);
    assert.strictEqual(client.sent[18].at(-1).source, source);
    assert.deepStrictEqual(plain(bridge.view().screens.map((s) => s.active)), SLOTS.map((each) => each === source));
    assert.ok((await bridge.press(key)).ok);
    assert.strictEqual(bridge.view().sharing, false);
  }
  assert.deepStrictEqual([client.sent[18].length, client.sent[19].length], [4, 4]);
});

test('a screen key waits for a slow stop before it jumps', async (t) => {
  let client;
  const made = await setup(t, {
    extraScreens: [TOP],
    overrides: { stop_stream: () => { setTimeout(() => client.send(19, { stream_key: 'x' }), 300); return null; } },
  });
  client = made.client;
  assert.ok((await made.bridge.press('screen-1')).ok);
  assert.ok((await made.bridge.press('screen-4')).ok);
  await sleep(500);
  assert.strictEqual(client.sent[18].at(-1).source, 'screen:top');
  await made.bridge.press('refresh');
  assert.deepStrictEqual(plain(made.bridge.view().screens.map((s) => s.active)), [false, false, false, true]);
});

test('a loader that cannot choose a screen shares nothing from a screen key', async (t) => {
  const { bridge, client } = await setup(t, {
    overrides: { set_video_source: () => { throw new Error('unknown variant `set_video_source`'); } },
  });
  const pressed = await bridge.press('screen-1');
  assert.strictEqual(pressed.ok, false);
  assert.match(pressed.error, /cannot choose a screen/);
  assert.strictEqual(client.sent[18].length, 0);
  assert.ok((await bridge.press('share')).ok, 'the plain share key still works');
});

test('fake mute, deafen and camera change only what others see', async (t) => {
  const { bridge, client } = await setup(t);
  const initialFrames = client.sent[4].length;

  assert.ok((await bridge.press('fake-mute')).ok);
  assert.strictEqual(client.sent[4].length, initialFrames);
  assert.match(bridge.view().support['fake-mute'], /next voice update/);
  let out = client.sendVoice();
  assert.strictEqual(out.self_mute, true, 'others should see muted');
  assert.strictEqual(client.voice.self_mute, false, 'the mic itself stays open');
  assert.strictEqual(bridge.view().mute, false);
  assert.strictEqual(bridge.view().fakeMute, true);

  assert.ok((await bridge.press('fake-deafen')).ok);
  out = client.sendVoice();
  assert.deepStrictEqual([out.self_mute, out.self_deaf], [true, true]);
  assert.strictEqual(client.voice.self_deaf, false);

  assert.ok((await bridge.press('fake-camera')).ok);
  assert.strictEqual(client.sendVoice().self_video, true);
  assert.strictEqual(client.voice.self_video, false);

  // Fake Voice off restores the real display on Discord's next update.
  assert.ok((await bridge.press('fake-enabled')).ok);
  out = client.sendVoice();
  assert.deepStrictEqual([out.self_mute, out.self_deaf, out.self_video], [false, false, false]);
  assert.strictEqual(bridge.view().fakeMute, true);
  assert.strictEqual(client.stored.fake, undefined);
  assert.deepStrictEqual(client.calls.filter(([n]) => n.startsWith('set_') || n.startsWith('toggle_')), []);
});

test('Cut Mic preserves mute when disarmed and leaves deafen alone', async (t) => {
  const { bridge, client } = await setup(t);
  client.voice.self_deaf = true;
  client.sendVoice();
  assert.ok((await bridge.press('fake-cutmic')).ok);
  assert.strictEqual(client.voice.self_mute, true);
  assert.strictEqual(lastVoice(client).self_mute, true);
  assert.ok((await bridge.press('fake-cutmic')).ok);
  assert.strictEqual(client.voice.self_mute, true);
  assert.strictEqual(client.voice.self_deaf, true);
  assert.deepStrictEqual(plain(client.calls.filter(([n]) => n.startsWith('set_') || n.startsWith('toggle_'))),
    [['set_self_mute_deaf', { mute: true }]]);
});

test('fake stream says why it cannot work; fake game rides on presence', async (t) => {
  const { bridge, client } = await setup(t);
  const stream = await bridge.press('fake-stream');
  assert.strictEqual(stream.ok, false);
  assert.match(bridge.view().support['fake-stream'], /no way to announce a stream/);

  assert.ok((await bridge.press('fake-game')).ok);
  assert.match(bridge.view().support['fake-game'], /next presence update/);
  const presence = client.send(3, { status: 'online', since: 0, afk: false, activities: [{ name: 'Spotify', type: 2 }] });
  assert.deepStrictEqual(plain(presence.activities.map((a) => a.name)), ['Minecraft', 'Spotify']);
  client.values.gameName = 'Halo Infinite';
  assert.strictEqual(client.send(3, { activities: [] }).activities[0].name, 'Halo Infinite');
  assert.ok((await bridge.press('fake-game')).ok);
  assert.deepStrictEqual(plain(client.send(3, { activities: [] }).activities), []);
});

test('saved resend-toggle setting cannot trigger any real voice command', async (t) => {
  const commands = COMMANDS.filter((name) => name !== 'set_self_mute_deaf');
  const { bridge, client } = await setup(t, { commands });
  Object.assign(client.values, { resendToggle: true, resendWait: 0 });
  assert.ok((await bridge.press('fake-mute')).ok);
  assert.match(bridge.view().support['fake-mute'], /next voice update/);
  assert.strictEqual(client.sent[4].length, 1);
  assert.strictEqual(lastVoice(client).self_mute, false);
  assert.strictEqual(client.voice.self_mute, false);
  assert.strictEqual(client.calls.filter(([n]) => n === 'toggle_self_mute').length, 0);
  assert.strictEqual(client.sendVoice().self_mute, true);
});

test('a key Discord has no command for shows as not available', async (t) => {
  const commands = COMMANDS.filter((name) => name !== 'set_ptt_active');
  const { bridge } = await setup(t, { commands });
  const talk = await bridge.press('talk-down');
  assert.strictEqual(talk.ok, false);
  assert.strictEqual(typeof bridge.view().support.talk, 'string');
  // A failure that is not a missing command does not mark the key.
  assert.ok((await bridge.press('mute')).ok);
  assert.strictEqual(bridge.view().support.mute, true);
});

test('one Deck drives only the selected native client', async (t) => {
  const { bridge, client } = await setup(t, { profileNumber: 1 });
  const peer = pretendClient({ port: bridge.port, profileNumber: 2 });
  t.after(() => peer.stop());
  vm.runInNewContext(SOURCE, { phoenix: peer.phoenix }, { filename: 'hc-deck.js' });
  peer.voice.channel_id = 'peer-channel';
  peer.sendVoice();
  await sleep(150);
  assert.equal(bridge.view().profile, 1);
  assert.ok((await bridge.press('mute')).ok);
  assert.equal(client.voice.self_mute, true);
  assert.equal(peer.voice.self_mute, false);
  bridge.selectProfile(2);
  assert.equal(bridge.view(), null);
  for (let i = 0; i < 70 && !bridge.view(); i += 1) await sleep(50);
  assert.equal(bridge.view()?.profile, 2);
  assert.ok((await bridge.press('camera')).ok);
  assert.equal(peer.voice.self_video, true);
  assert.equal(client.voice.self_video, false);
  assert.ok((await bridge.press('fake-cutmic')).ok);
  assert.equal(peer.voice.self_mute, true);
  assert.equal(client.calls.filter(([key]) => key === 'set_self_mute_deaf').length, 0);
  assert.equal(peer.calls.filter(([key]) => key === 'set_self_mute_deaf').length, 1);
  peer.stop();
});
