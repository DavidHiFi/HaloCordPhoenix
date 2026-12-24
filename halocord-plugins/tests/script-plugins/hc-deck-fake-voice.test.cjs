"use strict";
const assert = require("node:assert");
const fs = require("node:fs");
const path = require("node:path");
const t = require("node:test");
const vm = require("node:vm");

const FILE = path.join(__dirname, "../../plugins/hc-deck/hc-deck.js");
const copy = (value) => JSON.parse(JSON.stringify(value));

// A separate profile-local settings store. Its changes are independent of
// voice delivery and no outgoing frame may contain a control field.
function fakeVoice(fake) {
  return {
    fake,
    send(d) {
      const out = Object.assign({}, d);
      assert.deepStrictEqual(deckKeys(d), []);
      if (d.channel_id == null) return out;
      if (fake.mute || (fake.deaf && fake.autoMute)) out.self_mute = true;
      if (fake.deaf) out.self_deaf = true;
      return out;
    },
    stamp: () => ({ mute: fake.mute, deafen: fake.deaf }),
  };
}

// A Discord update passes through the checked-in Deck hook and the Fake Voice
// stand-in, then comes back as an own voice event.
function run(jobs, opts = {}) {
  const stored = copy(opts.stored || {});
  const real = { channel: "8", mute: false, deaf: false, ...opts.real };
  const wire = [];
  const calls = [];
  const results = [];
  const queue = [...jobs];
  const sent = {};
  let listener = null;
  let unload;
  let asks = 0;
  let done;
  const finished = new Promise((r) => { done = r; });
  let fv = opts.fakeVoice || null;
  let epoch = 1;
  let revision = 1;
  let unavailable = false;
  const deckVoice = {
    read() {
      if (unavailable) throw new Error("plugin reloading");
      return {
        status: fv ? "ready" : "off",
        mute: !!fv?.fake.mute, deafen: !!fv?.fake.deaf, cutMic: !!fv?.fake.cutMic,
        guard: String(epoch), revision: String(revision),
      };
    },
    set(kind, value, expected) {
      if (!fv || unavailable || opts.rejectWrite || expected !== String(revision)) return false;
      assert.ok(kind === "mute" || kind === "deafen");
      fv.fake[kind === "mute" ? "mute" : "deaf"] = value;
      revision++;
      return true;
    },
  };

  const echo = (frame) => {
    const d = Object.assign({ user_id: "42" }, frame);
    if (fv && d.user_id === "42") d.hc_fake_voice = fv.stamp();
    if (listener) listener(d);
  };
  const send = () => {
    const frame = { guild_id: "7", channel_id: real.channel, self_mute: real.mute, self_deaf: real.deaf, self_video: false };
    const fromDeck = sent[4] ? sent[4](frame) : frame;
    const out = fv ? fv.send(fromDeck) : fromDeck;
    wire.push(out);
    if (!opts.withholdEcho) echo(out);
    return fromDeck;
  };
  const h = {
    send, echo, wire, stored, real,
    unlink() { fv = null; epoch++; revision++; },
    reload() { epoch++; revision++; },
    cut(on) { fv.fake.cutMic = on; epoch++; revision++; },
    suspend() { unavailable = true; },
  };

  const phoenix = {
    deckVoice: opts.legacy ? undefined : deckVoice,
    log: { info: () => {}, warn: () => {} },
    onUnload: (fn) => { unload = fn; },
    settings: {
      define(schema) {
        const values = {};
        for (const [k, v] of Object.entries(schema)) if ("default" in v) values[k] = v.default;
        Object.assign(values, opts.settings || {});
        return new Proxy({}, { get: (_, k) => values[k] });
      },
    },
    storage: { get: (k) => stored[k], set: (k, v) => { stored[k] = copy(v); } },
    gateway: { voiceStateUpdate: "VOICE_STATE_UPDATE", onSend: (op, fn) => { sent[op] = fn; } },
    on: (sig, fn) => { if (sig === "VOICE_STATE_UPDATE") listener = fn; },
    sleep: async () => { await new Promise((r) => setImmediate(r)); },
    discord: {
      me: async () => ({ id: "42" }),
      async command(name, args) {
        if (name === "hello") return { commands: ["toggle_self_mute", "set_self_mute_deaf", "voice_state"] };
        if (name === "voice_state") return opts.readVoice
          ? opts.readVoice(real, h)
          : { guild_id: "7", channel_id: real.channel, self_mute: real.mute, self_deaf: real.deaf };
        if (name === "voice_screens" || name === "voice_go_live_sources" || name === "voice_input_mode") return null;
        calls.push([name, copy(args)]);
        if (name !== "set_self_mute_deaf") throw new Error(`Unexpected voice command ${name}`);
        if (opts.noMuteCommand) throw new Error("unknown command");
        if ("mute" in args) real.mute = args.mute;
        if ("deaf" in args) real.deaf = args.deaf;
        send();
        return null;
      },
    },
    async fetch(url, init) {
      if (url.includes("/sunbird/result")) {
        results.push(typeof init.body === "string" ? JSON.parse(init.body) : copy(init.body));
        if (opts.after) opts.after(h, results.length);
        if (!queue.length) { unload(); done(); }
        return { status: 200, text: async () => "" };
      }
      if (url.includes("/sunbird/next")) {
        await new Promise((r) => setImmediate(r));
        asks += 1;
        if (asks === 15 && opts.before) opts.before(h);
        if (asks < 20 || !queue.length) return { status: 204 };
        const job = queue.shift();
        if (job === "drop") throw new Error("connection lost");
        if (job === "other-profile") return { status: 409 };
        return { status: 200, json: () => typeof job === "object" ? job : ({ id: job, action: job }) };
      }
      return { status: 204 };
    },
  };
  vm.runInNewContext(fs.readFileSync(FILE, "utf8"), { phoenix }, { filename: FILE });
  return finished.then(() => ({ results, wire, stored, real, calls }));
}

const deckKeys = (frame) => Object.keys(frame).filter((k) => k.startsWith("hc_deck"));

t("a local Deck key updates the panel immediately and waits for its own voice echo", async () => {
  const fv = fakeVoice({ mute: false, deaf: false, autoMute: true });
  const { results, wire, real, calls } = await run(["fake-mute", "refresh"], {
    fakeVoice: fv,
    before(h) { h.send(); },
    after(h, count) { if (count === 1) h.send(); },
  });
  assert.ok(results[0].ok);
  assert.match(results[0].state.support["fake-mute"], /next voice update/);
  assert.strictEqual(results[1].state.support["fake-mute"], true);
  assert.strictEqual(fv.fake.mute, true);
  assert.strictEqual(wire.length, 2);
  assert.strictEqual(wire[0].self_mute, false);
  assert.strictEqual(wire.at(-1).self_mute, true);
  assert.deepStrictEqual(wire.flatMap(deckKeys), []);
  assert.deepStrictEqual(calls, []);
  assert.strictEqual(real.mute, false, "the real mic stays open");
  assert.strictEqual(results[0].state.fakeMute, true);
  assert.strictEqual(results[0].state.fakeLinked, true);
});

t("Fake Voice auto-mute advertises mute without enabling its independent mute switch", async () => {
  const fv = fakeVoice({ mute: false, deaf: false, autoMute: true });
  const { results, wire, calls } = await run(["fake-deafen", "refresh"], {
    fakeVoice: fv,
    before(h) { h.send(); },
    after(h, count) { if (count === 1) h.send(); },
  });
  assert.ok(results[0].ok);
  assert.deepStrictEqual(fv.fake, { mute: false, deaf: true, autoMute: true });
  assert.strictEqual(wire.at(-1).self_mute, true);
  assert.strictEqual(wire.at(-1).self_deaf, true);
  assert.strictEqual(results[1].state.fakeMute, false);
  assert.strictEqual(results[1].state.fakeDeafen, true);
  assert.deepStrictEqual(calls, []);
});

t("a switch flipped in the Fake Voice panel shows on the deck keys", async () => {
  const fv = fakeVoice({ mute: false, deaf: false, autoMute: true });
  const { results } = await run(["refresh"], {
    fakeVoice: fv,
    before(h) { fv.fake.mute = true; fv.fake.deaf = true; h.echo({ self_mute: true, self_deaf: true }); },
  });
  assert.strictEqual(results[0].state.fakeLinked, true);
  assert.strictEqual(results[0].state.fakeMute, true);
  assert.strictEqual(results[0].state.fakeDeafen, true);
});

t("pressing a deck key twice turns Fake Voice's switch back off", async () => {
  const fv = fakeVoice({ mute: false, deaf: false, autoMute: true });
  const { results, wire, calls } = await run(["fake-mute", "fake-mute"], {
    fakeVoice: fv, before(h) { h.send(); }, after(h) { h.send(); },
  });
  assert.deepStrictEqual(results.map((r) => r.state.fakeMute), [true, false]);
  assert.strictEqual(fv.fake.mute, false);
  assert.strictEqual(wire.at(-1).self_mute, false);
  assert.deepStrictEqual(calls, []);
});

t("without Fake Voice the deck keys keep their own switches", async () => {
  const { results, wire, calls } = await run(["fake-mute"], { after(h) { h.send(); } });
  assert.ok(results[0].ok);
  assert.strictEqual(wire.at(-1).self_mute, true);
  assert.deepStrictEqual(wire.flatMap(deckKeys), []);
  assert.strictEqual(results[0].state.fakeLinked, false);
  assert.deepStrictEqual(calls, []);
});

t("unloading Fake Voice clears linked indicators before the next outgoing event", async () => {
  const fv = fakeVoice({ mute: true, deaf: false, autoMute: true });
  const { results, wire, calls } = await run(["fake-deafen", "refresh"], {
    fakeVoice: fv,
    stored: { fakeLinked: true, fake: { enabled: true, mute: true, deafen: true } },
    before(h) { h.send(); },
    after(h, count) {
      if (count === 1) { h.unlink(); h.echo({}); h.send(); }
    },
  });
  assert.strictEqual(results[0].state.fakeLinked, true);
  assert.strictEqual(results[1].state.fakeLinked, false);
  assert.strictEqual(results[1].state.fakeMute, false);
  assert.strictEqual(results[1].state.fakeDeafen, false);
  assert.strictEqual(wire.length, 2);
  assert.strictEqual(wire.at(-1).self_mute, false);
  assert.strictEqual(wire.at(-1).self_deaf, false);
  assert.deepStrictEqual(wire.flatMap(deckKeys), []);
  assert.deepStrictEqual(calls, []);
});

t("someone else's voice state cannot link or unlink the Deck", async () => {
  const fv = fakeVoice({ mute: true, deaf: false, autoMute: true });
  const { results } = await run(["refresh", "refresh"], {
    fakeVoice: fv,
    before(h) { h.echo({ user_id: "99", hc_fake_voice: { mute: true, deafen: true } }); },
    after(h, count) { if (count === 1) { h.send(); h.echo({ user_id: "99" }); } },
  });
  assert.strictEqual(results[0].state.fakeLinked, true);
  assert.strictEqual(results[1].state.fakeLinked, true);
  assert.strictEqual(results[1].state.fakeMute, true);
});

t("nothing from the old storage is armed on a fresh load", async () => {
  const stored = { fakeLinked: true, fake: { enabled: true, mute: true, deafen: true, camera: true, game: true, cutmic: true } };
  const { results, wire, calls, stored: after } = await run(["refresh"], {
    stored, before(h) { h.send(); },
  });
  const state = results[0].state;
  assert.strictEqual(state.fakeEnabled, false);
  assert.deepStrictEqual([state.fakeMute, state.fakeDeafen, state.fakeCamera, state.fakeGame, state.fakeCutmic, state.fakeLinked],
    [false, false, false, false, false, false]);
  assert.deepStrictEqual([wire[0].self_mute, wire[0].self_deaf, wire[0].self_video], [false, false, false]);
  assert.deepStrictEqual(calls, []);
  assert.deepStrictEqual(after, stored);
});

t("Cut Mic only requests mute and never clears a real or advertised mute", async () => {
  const fv = fakeVoice({ mute: true, deaf: true, autoMute: true });
  const { results, wire, real, calls } = await run(["fake-cutmic", "fake-enabled", "fake-enabled", "fake-cutmic"], {
    fakeVoice: fv,
    real: { deaf: true },
    before(h) { h.send(); },
    after(h) { h.send(); },
  });
  assert.deepStrictEqual(results.map((r) => r.ok), [true, true, true, true]);
  assert.deepStrictEqual(results.map((r) => r.state.fakeCutmic), [true, true, true, false]);
  assert.deepStrictEqual(calls, [["set_self_mute_deaf", { mute: true }]]);
  assert.ok(wire.every((frame) => frame.self_mute && frame.self_deaf));
  assert.strictEqual(real.mute, true);
  assert.strictEqual(real.deaf, true);
});

t("an already muted mic is untouched if Cut Mic is armed and disarmed", async () => {
  const { results, calls, wire } = await run(["fake-cutmic", "fake-cutmic"], {
    real: { mute: true, deaf: true },
    before(h) { h.send(); },
    after(h) { h.send(); },
  });
  assert.ok(results.every((r) => r.ok && r.state.mute));
  assert.ok(wire.every((frame) => frame.self_mute && frame.self_deaf));
  assert.deepStrictEqual(calls, []);
});

t("Cut Mic fails closed when Discord cannot read the mic or only has a toggle", async () => {
  const unreadable = await run(["fake-cutmic"], { readVoice: () => ({ channel_id: "8" }) });
  assert.strictEqual(unreadable.results[0].ok, false);
  assert.match(unreadable.results[0].error, /could not read/);
  assert.deepStrictEqual(unreadable.calls, []);
  const unavailable = await run(["fake-cutmic"], { noMuteCommand: true, real: { deaf: true } });
  assert.strictEqual(unavailable.results[0].ok, false);
  assert.deepStrictEqual(unavailable.calls, [["set_self_mute_deaf", { mute: true }]]);
  assert.deepStrictEqual(unavailable.real, { channel: "8", mute: false, deaf: true });
  assert.deepStrictEqual(unavailable.wire, []);
});

t("Cut Mic waits outside a call and only mutes after Discord joins on its own", async () => {
  const { results, wire, calls } = await run(["fake-cutmic", "refresh"], {
    real: { channel: null },
    after(h, count) { if (count === 1) { h.real.channel = "8"; h.send(); } },
  });
  assert.match(results[0].state.support["fake-cutmic"], /armed for the next call/);
  assert.deepStrictEqual(wire.map((frame) => frame.self_mute), [false, true]);
  assert.deepStrictEqual(calls, [["set_self_mute_deaf", { mute: true }]]);
});

t("a rejected key never rides a disconnect or an explicit channel move", async () => {
  for (const next of [null, "9"]) {
    const fv = fakeVoice({ mute: false, deaf: false });
    const { results, wire, calls } = await run(["fake-mute", "refresh"], {
      fakeVoice: fv, rejectWrite: true,
      before(h) { h.send(); },
      after(h, count) {
        if (count === 1) {
          h.real.channel = next;
          h.send();
          h.real.channel = "9";
          h.send();
        }
      },
    });
    assert.strictEqual(results[0].ok, false);
    assert.strictEqual(results[0].state.fakeMute, false);
    assert.ok(wire.every((frame) => !frame.self_mute));
    assert.deepStrictEqual(wire.flatMap(deckKeys), []);
    assert.deepStrictEqual(calls, []);
    assert.strictEqual(fv.fake.mute, false);
  }
});

t("a local choice cannot restart stale Camera and Game keys", async () => {
  const fv = fakeVoice({});
  const { results, wire } = await run(["fake-camera", "fake-game", "fake-enabled", "fake-mute", "fake-deafen"], {
    fakeVoice: fv,
    after(h, count) { if (count >= 4) h.send(); },
  });
  assert.ok(results.slice(3).every((result) => result.ok && !result.state.fakeEnabled));
  assert.ok(wire.every((frame) => !frame.self_video && frame.self_mute));
  assert.ok(results.at(-1).state.fakeDeafen);
});

t("a missing echo, a different account and a different call leave the key waiting", async () => {
  const fv = fakeVoice({});
  const { results, wire } = await run(["fake-mute", "refresh", "refresh", "refresh"], {
    fakeVoice: fv, withholdEcho: true,
    before(h) { h.send(); },
    after(h, count) {
      if (count === 1) {
        h.send();
        h.echo({ ...h.wire.at(-1), user_id: "93" });
        h.echo({ ...h.wire.at(-1), channel_id: "93" });
      }
      if (count === 2) h.echo({ ...h.wire.at(-1), self_mute: false });
      if (count === 3) h.echo(h.wire.at(-1));
    },
  });
  assert.deepStrictEqual(wire.flatMap(deckKeys), []);
  for (const result of results.slice(0, 3)) assert.match(result.state.support["fake-mute"], /next voice update/);
  assert.strictEqual(results.at(-1).state.support["fake-mute"], true);
});

t("the native Cut Mic control, a reload or lost bridge cancels restoration", async () => {
  for (const change of ["cut", "cut-and-reset", "reload", "suspend", "unload", "legacy"]) {
    const fv = fakeVoice({});
    const { results, calls, real } = await run(["mute-hold-down", "mute-hold-up"], {
      fakeVoice: fv,
      legacy: change === "legacy",
      before(h) { h.send(); },
      after(h, count) {
        if (count !== 1) return;
        if (change.startsWith("cut")) h.cut(true);
        if (change === "cut-and-reset") h.cut(false);
        if (change === "reload") h.reload();
        if (change === "suspend") h.suspend();
        if (change === "unload") h.unlink();
      },
    });
    assert.strictEqual(real.mute, true, change);
    assert.strictEqual(results.at(-1).state.muteHeld, false, change);
    assert.deepStrictEqual(calls, [["set_self_mute_deaf", { mute: true }]], change);
  }
});

t("the key release makes no command even if a final mic check would race Cut Mic", async () => {
  let lateReads = 0;
  const { calls, real } = await run(["mute-hold-down", "mute-hold-up"], {
    fakeVoice: fakeVoice({}),
    before(h) { h.send(); },
    readVoice(state, h) {
      if (state.mute) { lateReads += 1; h.cut(true); }
      return { channel_id: state.channel, self_mute: state.mute, self_deaf: false };
    },
  });
  assert.equal(lateReads, 0);
  assert.strictEqual(real.mute, true);
  assert.deepStrictEqual(calls, [["set_self_mute_deaf", { mute: true }]]);
});

t("a Deck press cannot disarm a panel-owned Cut Mic or start talking over it", async () => {
  const { results, calls } = await run(["fake-cutmic", "talk-down", "mute", "deafen"], {
    fakeVoice: fakeVoice({ cutMic: true }),
    before(h) { h.send(); },
  });
  assert.ok(results.every((r) => !r.ok && r.state.fakeCutmic && r.state.panelCutMic && /panel/.test(r.error)));
  assert.deepStrictEqual(calls, []);
});

t("Cut Mic disarms a held release even if switched back off before key up", async () => {
  for (const disarm of [false, true]) {
    const { results, real, calls } = await run([
      "mute-hold-down", "mute-hold-down", "fake-cutmic",
      ...(disarm ? ["fake-cutmic"] : ["mute"]), "mute-hold-up", "mute-hold-up",
    ], { before(h) { h.send(); } });
    assert.equal(real.mute, true);
    assert.equal(results.at(-1).state.muteHeld, false);
    assert.deepEqual(calls, [["set_self_mute_deaf", { mute: true }]]);
  }
});

t("Push to Mute never opens the mic on release, even within the original call", async () => {
  const hold = ["mute-hold-down", "mute-hold-up"];
  for (const change of ["none", "other call", "deafened", "left and rejoined", "old mute"]) {
    const { calls, real } = await run(hold, {
      real: { mute: change === "old mute" },
      before(h) { h.send(); },
      after(h, n) {
        if (n !== 1) return;
        if (change === "other call") h.real.channel = "9";
        if (change === "deafened") h.real.deaf = true;
        if (change === "left and rejoined") {
          h.real.channel = null;
          h.send();
          h.real.channel = "8";
        }
        h.send();
      },
    });
    assert.equal(real.mute, true, change);
    assert.deepEqual(calls, change === "old mute" ? [] : [["set_self_mute_deaf", { mute: true }]], change);
  }
});

t("Hold Mute refuses missing controls and never falls back to toggling", async () => {
  const hold = ["mute-hold-down", "mute-hold-up"];
  for (const options of [{ noMuteCommand: true }, { readVoice: () => null }, { real: { channel: null } }]) {
    const { results, calls } = await run(hold, { ...options, before(h) { h.send(); } });
    assert.equal(results[0].ok, false);
    assert.ok(calls.every(([op, args]) => op === "set_self_mute_deaf" && args.mute === true));
    assert.equal(results[1].state.muteHeld, false);
  }
});

t("losing the hold, hardware page or client never unmutes the mic", async () => {
  const key = (action, holdId) => ({ action: "mute-hold-" + action, id: holdId, holdId });
  for (const change of ["drop", "other-profile", key("cancel", 1), key("down", 2)]) {
    const { real, calls, results } = await run([key("down", 1), change, key("up", 1), key("up", 2)], {
      before(h) { h.send(); },
    });
    assert.equal(real.mute, true);
    assert.equal(results.at(-1).state.muteHeld, false);
    assert.deepEqual(calls, [["set_self_mute_deaf", { mute: true }]]);
  }
});

t("a late release cannot end a different key hold", async () => {
  const key = (action, holdId) => ({ action: "mute-hold-" + action, id: holdId, holdId });
  const { results, real } = await run([key("down", 2), key("up", 1), key("up", 2)], {
    before(h) { h.send(); },
  });
  assert.equal(results[1].state.muteHeld, true);
  assert.equal(results[2].state.muteHeld, false);
  assert.equal(real.mute, true);
});
