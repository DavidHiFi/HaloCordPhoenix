"use strict";
const assert = require("node:assert");
const path = require("node:path");
const t = require("node:test");
const { load, fire, respond } = require("./phoenix-stub.cjs");

const FILE = path.join(__dirname, "../../plugins/hc-sticker-blocker/hc-sticker-blocker.js");

const cat = { id: "111", name: "cat", format_type: 1 };
const lottie = { id: "222", name: "wumpus", format_type: 3 };
const msg = (id, items, extra = {}) => ({ id, channel_id: "9", content: "", sticker_items: items, ...extra });
const ctx = (message) => ({ messageId: message.id, message, channelId: "9" });
const visibleRows = (rec, m) => rec.actions.filter((a) => a.visible(ctx(m)));

t("nothing is blocked at first, so messages pass unchanged", () => {
  const rec = load(FILE);
  const m = msg("1", [cat]);
  assert.strictEqual(fire(rec, "messageCreate", m), m);
  assert.deepStrictEqual(visibleRows(rec, m).map((a) => a.label), ["Block Sticker"]);
});

t("Lottie stickers cannot be blocked, as in Equicord", () => {
  const rec = load(FILE);
  assert.strictEqual(visibleRows(rec, msg("1", [lottie])).length, 0);
});

t("blocking hides the sticker here and in new and old messages", () => {
  const rec = load(FILE);
  const m = msg("1", [cat]);
  visibleRows(rec, m)[0].onPress(ctx(m));
  assert.deepStrictEqual(rec.updates[0].sticker_items, []);
  const live = fire(rec, "messageCreate", msg("2", [cat, lottie]));
  assert.deepStrictEqual(live.sticker_items, [lottie]);
  const old = respond(rec, "GET", "/channels/9/messages", [msg("3", [cat]), msg("4", [])]);
  assert.deepStrictEqual(old[0].sticker_items, []);
  assert.deepStrictEqual(old[1].sticker_items, []);
  const edited = fire(rec, "messageUpdate", msg("5", [cat]));
  assert.deepStrictEqual(edited.sticker_items, []);
});

t("a reply's quoted message loses the sticker too", () => {
  const rec = load(FILE);
  rec.stored.set("blocked", JSON.stringify([{ id: "111", name: "cat" }]));
  const out = fire(rec, "messageCreate", msg("6", [], { referenced_message: msg("5", [cat]) }));
  assert.deepStrictEqual(out.referenced_message.sticker_items, []);
});

t("the placeholder line follows the settings", () => {
  const rec = load(FILE);
  rec.stored.set("blocked", JSON.stringify([{ id: "111", name: "cat" }]));
  fire(rec, "messageCreate", msg("7", [cat]));
  const render = rec.accessories[0].render;
  assert.strictEqual(render({ messageId: "7" }), "Blocked sticker");
  rec.values.showMessage = true;
  assert.strictEqual(render({ messageId: "7" }), "Blocked sticker\nBlocked Sticker. ID: 111, NAME: cat");
  rec.values.showPlaceholder = false;
  assert.strictEqual(render({ messageId: "7" }), "Blocked Sticker. ID: 111, NAME: cat");
  rec.values.showMessage = false;
  assert.strictEqual(render({ messageId: "7" }), null);
  assert.strictEqual(render({ messageId: "unknown" }), null);
});

t("unblocking from the message menu puts the sticker back", () => {
  const rec = load(FILE);
  rec.stored.set("blocked", JSON.stringify([{ id: "111", name: "cat" }]));
  const m = fire(rec, "messageCreate", msg("8", [cat]));
  const rows = visibleRows(rec, m);
  assert.deepStrictEqual(rows.map((a) => a.label), ["Unblock Sticker"]);
  rows[0].onPress(ctx(m));
  assert.deepStrictEqual(rec.updates.at(-1).sticker_items, [cat]);
  assert.strictEqual(rec.accessories[0].render({ messageId: "8" }), null);
  assert.strictEqual(JSON.parse(rec.stored.get("blocked")).length, 0);
});

t("the Unblock row hides when its switch is off", () => {
  const rec = load(FILE);
  rec.stored.set("blocked", JSON.stringify([{ id: "111", name: "cat" }]));
  const m = fire(rec, "messageCreate", msg("8", [cat]));
  rec.values.showButton = false;
  assert.strictEqual(visibleRows(rec, m).length, 0);
});

t("renamed rows and the clear button work", () => {
  const rec = load(FILE);
  rec.values.blockLabel = "Hide this sticker";
  rec.specs.blockLabel.onChange("Hide this sticker");
  assert.ok(rec.actions.some((a) => a.label === "Hide this sticker"));
  assert.strictEqual(rec.actions.length, 6);
  rec.stored.set("blocked", JSON.stringify([{ id: "111", name: "cat" }]));
  rec.specs.clear.onPress();
  assert.deepStrictEqual(JSON.parse(rec.stored.get("blocked")), []);
  assert.strictEqual(rec.toasts.length, 1);
});

t("the remembered messages are capped at 1000", () => {
  const rec = load(FILE);
  rec.stored.set("blocked", JSON.stringify([{ id: "111", name: "cat" }]));
  for (let i = 0; i < 1200; i++) fire(rec, "messageCreate", msg(String(i), [cat]));
  assert.strictEqual(rec.accessories[0].render({ messageId: "0" }), null);
  assert.strictEqual(rec.accessories[0].render({ messageId: "1199" }), "Blocked sticker");
});

t("unload removes every row", () => {
  const rec = load(FILE);
  rec.unload.forEach((f) => f());
  assert.strictEqual(rec.actions.length, 0);
});
