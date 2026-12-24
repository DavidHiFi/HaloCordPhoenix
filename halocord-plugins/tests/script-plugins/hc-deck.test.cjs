"use strict";
const assert = require("node:assert");
const fs = require("node:fs");
const path = require("node:path");
const t = require("node:test");

const FILE = path.join(__dirname, "../../plugins/hc-deck/hc-deck.js");
const SCREENS = [1, 2, 3, 4].map((n) => ({ id: `screen-handle:${n}`, name: `Screen ${n}` }));

// Runs hc-deck against a fake Discord: `jobs` are Stream Deck presses served
// one per bridge request, and every command and sleep is recorded in order.
function run(jobs, opts = {}) {
  const log = [];
  const state = { streaming: !!opts.streaming, killNext: !!opts.killNext };
  const results = [];
  const queue = [...jobs];
  let unload;
  let asks = 0;
  const sent = {};
  let done;
  const finished = new Promise((r) => { done = r; });
  const values = {};
  globalThis.phoenix = {
    log: { info: () => {}, warn: () => {} },
    onUnload: (fn) => { unload = fn; },
    settings: {
      define(schema) {
        for (const [k, v] of Object.entries(schema)) if ("default" in v) values[k] = v.default;
        Object.assign(values, opts.settings || {});
        return new Proxy({}, { get: (_, k) => values[k] });
      },
    },
    storage: { get: () => undefined, set: () => {} },
    gateway: { onSend: (op, fn) => { sent[op] = fn; } },
    sleep: async (ms) => { if (ms >= 500) log.push(`sleep ${ms}`); await new Promise((r) => setImmediate(r)); },
    discord: {
      me: async () => ({ id: "42" }),
      async command(name, args) {
        if (name === "hello") return { commands: ["toggle_self_mute", "start_stream", "stop_stream", "voice_state", "voice_screens", "set_video_source"] };
        if (name === "voice_screens") return { screens: SCREENS };
        if (name === "voice_input_mode") return null;
        if (name === "voice_state") return { guild_id: "7", channel_id: "8", streaming: state.streaming };
        log.push(`${name} ${JSON.stringify(args)}`);
        if (name === "stop_stream") {
          if (!args.stream_key) throw new Error("stop_stream: missing field `stream_key`");
          state.streaming = false;
          if (sent[19] && !opts.silent) sent[19]({ stream_key: args.stream_key });
        }
        if (name === "start_stream") {
          // A late server stop for the old share ends the first new start.
          state.streaming = !state.killNext;
          state.killNext = false;
          if (sent[18] && !opts.silent) sent[18]({ type: "guild", guild_id: "7", channel_id: "8" });
        }
        return {};
      },
    },
    async fetch(url, init) {
      if (url.includes("/sunbird/result")) {
        results.push(typeof init.body === "string" ? JSON.parse(init.body) : init.body);
        if (!queue.length) { unload(); done(); }
        return { status: 200, text: async () => "" };
      }
      if (url.includes("/sunbird/next")) {
        await new Promise((r) => setImmediate(r));
        // Let the start-up reads finish before the first press.
        if (++asks < 20 || !queue.length) return { status: 204 };
        const job = queue.shift();
        return { status: 200, json: () => ({ id: job, action: job }) };
      }
      return { status: 204 };
    },
  };
  new Function(fs.readFileSync(FILE, "utf8"))();
  return finished.then(() => ({ log, results, state }));
}

t("jumping screens swaps the live share to the new screen without stopping it", async () => {
  const { log, results, state } = await run(["screen-1", "screen-2"]);
  assert.deepStrictEqual(results.map((r) => r.ok), [true, true]);
  assert.deepStrictEqual(log.filter((l) => !l.startsWith("sleep")), [
    'set_video_source {"id":"screen-handle:1","kind":"screen"}',
    "start_stream {}",
    'set_video_source {"id":"screen-handle:2","kind":"screen"}',
    "start_stream {}",
  ]);
  assert.strictEqual(state.streaming, true);
});

t("a swap then the same key again stops the share", async () => {
  const { log, results, state } = await run(["screen-1", "screen-4", "screen-4"], { silent: true });
  assert.deepStrictEqual(results.map((r) => r.ok), [true, true, true]);
  assert.strictEqual(log.filter((l) => l.startsWith("stop_stream")).length, 1);
  assert.ok(log.at(-1).startsWith("stop_stream"));
  assert.strictEqual(state.streaming, false);
});

t("with swapping off, jumping stops the old share, waits out its late stop, then starts the new one", async () => {
  const { log, results } = await run(["screen-1", "screen-2"], { settings: { swapInPlace: false } });
  assert.deepStrictEqual(results.map((r) => r.ok), [true, true]);
  const jump = log.slice(log.indexOf('set_video_source {"id":"screen-handle:1","kind":"screen"}'));
  assert.deepStrictEqual(jump, [
    'set_video_source {"id":"screen-handle:1","kind":"screen"}',
    "start_stream {}",
    'stop_stream {"stream_key":"guild:7:8:42"}',
    "sleep 900",
    'set_video_source {"id":"screen-handle:2","kind":"screen"}',
    "start_stream {}",
    "sleep 1500",
  ]);
});

t("pressing the screen already shared stops it", async () => {
  const { log, results } = await run(["screen-3", "screen-3"]);
  assert.deepStrictEqual(results.map((r) => r.ok), [true, true]);
  assert.strictEqual(log.filter((l) => l.startsWith("start_stream")).length, 1);
  assert.strictEqual(log.at(-1), 'stop_stream {"stream_key":"guild:7:8:42"}');
});

t("a jump the old stop ended is started again", async () => {
  const { log, results } = await run(["screen-1", "screen-2"], { settings: {} });
  assert.ok(results.every((r) => r.ok));
  const second = await run(["screen-4"], { streaming: true, killNext: true, settings: { swapInPlace: false } });
  assert.ok(second.results[0].ok);
  assert.strictEqual(second.log.filter((l) => l.startsWith("start_stream")).length, 2);
  assert.ok(log.length > 0);
});

t("a share started before the plugin loaded can still be stopped", async () => {
  const { log, results } = await run(["share"], { streaming: true });
  assert.ok(results[0].ok);
  assert.strictEqual(log.find((l) => !l.startsWith("sleep")), 'stop_stream {"stream_key":"guild:7:8:42"}');
});

t("a screen key during a share started before the plugin loaded moves it, and a second press stops it", async () => {
  const { log, results, state } = await run(["screen-2", "screen-2"], { streaming: true });
  assert.ok(results.every((r) => r.ok));
  assert.deepStrictEqual(log.filter((l) => !l.startsWith("sleep")), [
    'set_video_source {"id":"screen-handle:2","kind":"screen"}',
    "start_stream {}",
    'stop_stream {"stream_key":"guild:7:8:42"}',
  ]);
  assert.strictEqual(state.streaming, false);
});

t("when Discord's start and stop messages are not seen, a second press still stops", async () => {
  const { log, results, state } = await run(["screen-3", "screen-3"], { silent: true });
  assert.deepStrictEqual(results.map((r) => r.ok), [true, true]);
  assert.strictEqual(log.filter((l) => l.startsWith("start_stream")).length, 1);
  assert.ok(log.at(-1).startsWith("stop_stream"));
  assert.strictEqual(state.streaming, false);
});

t("when Discord's start and stop messages are not seen, a jump still moves the share", async () => {
  const { log, results, state } = await run(["screen-1", "screen-2"], { silent: true, settings: { swapInPlace: false } });
  assert.deepStrictEqual(results.map((r) => r.ok), [true, true]);
  assert.strictEqual(log.filter((l) => l.startsWith("start_stream")).length, 2);
  assert.strictEqual(log.filter((l) => l.startsWith("stop_stream")).length, 1);
  assert.strictEqual(state.streaming, true);
});
