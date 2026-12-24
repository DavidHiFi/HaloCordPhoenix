"use strict";
const assert = require("node:assert");
const fs = require("node:fs");
const path = require("node:path");
const t = require("node:test");
const vm = require("node:vm");
const { load, fire, respond } = require("./phoenix-stub.cjs");

const FILE = path.join(__dirname, "../../plugins/hc-reveal-all-spoilers/hc-reveal-all-spoilers.js");
const hidden = { id: "1", channel_id: "9", content: "it was ||the butler||", attachments: [{ filename: "SPOILER_a.png", flags: 8 }] };
const plain = { id: "2", channel_id: "9", content: "hello", attachments: [] };

t("the message row uncovers text and pictures on that message only", () => {
  const rec = load(FILE);
  const row = rec.actions.find((a) => a.label === "Reveal Spoilers");
  assert.strictEqual(row.visible({ message: plain }), false);
  row.onPress({ message: { ...hidden, pinned: false, embeds: [] } });
  assert.deepStrictEqual(Object.keys(rec.updates[0]).sort(), ["attachments", "channel_id", "content", "id"]);
  assert.strictEqual(rec.updates[0].content, "it was the butler");
  assert.deepStrictEqual(rec.updates[0].attachments[0], { filename: "a.png", flags: 0, spoiler: false });
});

t("an attachment-only reveal leaves message content alone and keeps other flags", () => {
  const rec = load(FILE);
  const row = rec.actions.find((a) => a.label === "Reveal Spoilers");
  const message = { ...plain, attachments: [{ filename: "clip.png", flags: 24 }] };
  row.onPress({ message });
  assert.deepStrictEqual(rec.updates[0], {
    id: "2",
    channel_id: "9",
    attachments: [{ filename: "clip.png", flags: 16, spoiler: false }],
  });
  assert.strictEqual(message.attachments[0].flags, 24);
});

t("the chat row uncovers every cached message of that chat", async () => {
  const asked = [];
  const otherChat = { ...hidden, id: "3", channel_id: "8" };
  const rec = load(FILE, { sql: async (q, ...keys) => { asked.push(keys); return [hidden, plain, otherChat].map((m) => ({ v: JSON.stringify(m) })); } });
  const row = rec.actions.find((a) => a.label === "Reveal Spoilers in Chat");
  assert.strictEqual(row.visible({ message: plain }), true);
  assert.strictEqual(row.visible({ channelId: null, message: null }), false);
  await row.onPress({ channelId: null, message: plain });
  assert.deepStrictEqual(asked, [["00000000000000000009:", "00000000000000000009;"]]);
  assert.deepStrictEqual(rec.updates.map((m) => m.id), ["1"]);
  assert.deepStrictEqual(rec.toasts, ["Revealed spoilers in 1 message"]);
});

t("the chat row reports a redraw failure when spoiler messages were found", async () => {
  const rec = load(FILE, {
    sql: async () => [{ v: JSON.stringify(hidden) }],
    updateLocal: false,
  });
  const row = rec.actions.find((a) => a.label === "Reveal Spoilers in Chat");
  await row.onPress({ channelId: "9" });
  assert.deepStrictEqual(rec.toasts, ["Reveal All Spoilers: this Discord build cannot redraw messages"]);
});

t("the automatic switch covers fetched, new and edited messages, and is off at first", () => {
  const rec = load(FILE);
  const page = () => [structuredClone(hidden), structuredClone(plain)];
  assert.strictEqual(respond(rec, "GET", "/channels/9/messages", page())[0].content, hidden.content);
  assert.strictEqual(fire(rec, "messageCreate", structuredClone(hidden)).content, hidden.content);
  const edit = { id: hidden.id, channel_id: hidden.channel_id, content: "||edited||" };
  assert.strictEqual(fire(rec, "messageUpdate", edit), edit);
  rec.values.revealNew = true;
  const after = respond(rec, "GET", "/channels/9/messages", page());
  assert.strictEqual(after[0].content, "it was the butler");
  assert.strictEqual(after[1].content, "hello");
  assert.strictEqual(respond(rec, "GET", "/channels/9/pinned/messages", page())[0].content, hidden.content);
  assert.strictEqual(fire(rec, "messageCreate", structuredClone(hidden)).content, "it was the butler");
  assert.deepStrictEqual(fire(rec, "messageUpdate", edit), { ...edit, content: "edited" });
  const unrelatedEdit = { id: hidden.id, channel_id: hidden.channel_id, pinned: true };
  assert.strictEqual(fire(rec, "messageUpdate", unrelatedEdit), unrelatedEdit);
});

t("double-click is opt-in, targets only its row, respects the attachment setting and can be turned off", () => {
  const updates = [];
  const taps = new Set();
  let schema;
  let values;
  const phoenix = {
    gateway: {},
    settings: { define(spec) {
      schema = spec;
      values = Object.fromEntries(Object.entries(spec).map(([key, entry]) => [key, entry.default]));
      return values;
    } },
    ui: {
      addMessageAction: () => () => {},
      onEvent(name, handler) {
        if (name === "spoilerCtrlClick") return () => {};
        assert.strictEqual(name, "rowDoubleTap");
        taps.add(handler);
        return () => taps.delete(handler);
      },
    },
    messages: { updateLocal: (message) => { updates.push(message); return true; } },
    discord: { onResponse: () => {} },
  };
  vm.runInNewContext(fs.readFileSync(FILE, "utf8"), { phoenix });
  assert.strictEqual(taps.size, 0);
  values.doubleClick = true;
  values.attachments = false;
  schema.doubleClick.onChange();
  schema.doubleClick.onChange();
  assert.strictEqual(taps.size, 1);
  const [tap] = taps;
  tap({ message: null });
  tap({ message: plain });
  tap({ message: hidden });
  assert.strictEqual(updates.length, 1);
  assert.strictEqual(updates[0].id, hidden.id);
  assert.strictEqual(updates[0].content, "it was the butler");
  assert.strictEqual(Object.hasOwn(updates[0], "attachments"), false);
  values.doubleClick = false;
  schema.doubleClick.onChange();
  assert.strictEqual(taps.size, 0);
});


t("Ctrl-click starts on spoiler elements only and the broader row action is optional", async () => {
  const handlers = new Map();
  const updates = [];
  const queried = [];
  let schema;
  let values;
  const phoenix = {
    gateway: {},
    settings: { define(spec) {
      schema = spec;
      values = Object.fromEntries(Object.entries(spec).map(([key, entry]) => [key, entry.default]));
      return values;
    } },
    ui: {
      addMessageAction: () => () => {},
      toast: () => {},
      onEvent(name, handler) {
        assert.strictEqual(handlers.has(name), false);
        handlers.set(name, handler);
        return () => handlers.delete(name);
      },
    },
    messages: { updateLocal: (patch) => { updates.push(patch); return true; } },
    discord: { onResponse: () => {} },
    stores: { sql: async (_, ...keys) => {
      queried.push(keys);
      return [{ v: JSON.stringify(hidden) }, { v: JSON.stringify({ ...hidden, id: "4", channel_id: "8" }) }];
    } },
  };
  vm.runInNewContext(fs.readFileSync(FILE, "utf8"), { phoenix });
  assert.deepStrictEqual([...handlers.keys()], ["spoilerCtrlClick"]);
  values.ctrlClickSpoiler = true;
  schema.ctrlClickSpoiler.onChange();
  schema.ctrlClickSpoiler.onChange();
  assert.deepStrictEqual([...handlers.keys()], ["spoilerCtrlClick"]);

  const exact = handlers.get("spoilerCtrlClick");
  assert.strictEqual(exact({ message: plain, shiftKey: true }), false);
  assert.strictEqual(exact({ message: hidden, shiftKey: false }), true);
  assert.deepStrictEqual(updates.map(({ id }) => id), ["1"]);
  assert.deepStrictEqual(queried, []);

  values.ctrlClickRow = true;
  schema.ctrlClickRow.onChange();
  values.ctrlClickSpoiler = false;
  schema.ctrlClickSpoiler.onChange();
  assert.deepStrictEqual([...handlers.keys()], ["rowCtrlClick"]);
  const row = handlers.get("rowCtrlClick");
  assert.strictEqual(row({ message: null }), false);
  assert.strictEqual(row({ message: hidden, shiftKey: true }), true);
  await new Promise(setImmediate);
  assert.deepStrictEqual(queried, [["00000000000000000009:", "00000000000000000009;"]]);
  assert.deepStrictEqual(updates.map(({ id }) => id), ["1", "1"]);
  values.ctrlClickRow = false;
  schema.ctrlClickRow.onChange();
  assert.strictEqual(handlers.size, 0);
});

t("repeated reveal requests share a pending scan and recover after failure", async () => {
  let count = 0;
  let release;
  const rec = load(FILE, { sql: () => {
    if (++count === 1) return new Promise((_, reject) => { release = reject; });
    return [{ v: "bad json" }, { v: JSON.stringify({ ...hidden, deleted: true }) }, { v: JSON.stringify(hidden) }];
  } });
  const row = rec.actions.find((a) => a.label === "Reveal Spoilers in Chat");
  const first = row.onPress({ channelId: "9" });
  await row.onPress({ message: hidden });
  assert.strictEqual(count, 1);
  release(new Error("busy"));
  await first;
  await row.onPress({ message: hidden });
  assert.strictEqual(count, 2);
  assert.deepStrictEqual(rec.updates.map((m) => m.id), ["1"]);
});
