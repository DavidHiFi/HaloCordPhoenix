"use strict";
const assert = require("node:assert");
const path = require("node:path");
const t = require("node:test");
const { load, fire } = require("./phoenix-stub.cjs");

const FILE = path.join(__dirname, "../../plugins/hc-show-roles-in-chat/hc-show-roles-in-chat.js");

const G = "100";
const ROLES = [
  { id: "1", name: "Member", position: 1, color: 0 },
  { id: "2", name: "Mod", position: 5, color: 0x3498db },
  { id: "3", name: "Admin", position: 9, color: 0xe74c3c, colors: { primary_color: 0xe91e63 } },
];
const pad = (id) => String(id).padStart(20, "0");

/// A cache with one server, one channel in it and one member holding roles 1 and 2.
function cache(extra = {}) {
  const asked = [];
  const sql = async (q, k) => {
    asked.push(q.split(" from ")[1].split(" ")[0]);
    if (q.includes("from channels")) return k === `%:${pad(9)}` ? [{ k: `${pad(G)}:${pad(9)}` }] : [];
    if (q.includes("from guilds")) return k === pad(G) ? [{ r: JSON.stringify(extra.roles || ROLES) }] : [];
    if (q.includes("from members")) return k === `${pad(G)}:${pad(5)}` ? [{ r: JSON.stringify(["1", "2"]) }] : [];
    return [];
  };
  return { sql, asked };
}
const msg = (id, author, extra = {}) => ({ id, channel_id: "9", content: "hi", author, ...extra });
const ctx = (m) => ({ messageId: m.id, message: m, channelId: m.channel_id });
const person = { id: "5", username: "a" };

t("the highest role shows in its colour", async () => {
  const c = cache();
  const rec = load(FILE, { sql: c.sql });
  const out = await rec.accessories[0].render(ctx(msg("1", person)));
  assert.deepStrictEqual(out, { text: "Mod", color: 0xff3498db });
  assert.strictEqual(rec.accessories[0].placement, "header");
});

t("the member data sent with a message wins, and gradient roles use their first colour", async () => {
  const c = cache();
  const rec = load(FILE, { sql: c.sql });
  const m = msg("1", person, { guild_id: G, member: { roles: ["1", "3"] } });
  assert.deepStrictEqual(await rec.accessories[0].render(ctx(m)), { text: "Admin", color: 0xffe91e63 });
  assert.ok(!c.asked.includes("members") && !c.asked.includes("channels"));
});

t("a role with no colour, or colour off, uses the text colour; the prefix goes first", async () => {
  const rec = load(FILE, { sql: cache().sql });
  const m = msg("1", person, { member: { roles: ["1"] } });
  assert.deepStrictEqual(await rec.accessories[0].render(ctx(m)), { text: "Member" });
  rec.values.useRoleColor = false;
  rec.values.prefix = "@ ";
  assert.deepStrictEqual(await rec.accessories[0].render(ctx(msg("2", person))), { text: "@ Member" });
});

t("bots are skipped unless switched on", async () => {
  const rec = load(FILE, { sql: cache().sql });
  const bot = msg("1", { id: "5", bot: true });
  assert.strictEqual(await rec.accessories[0].render(ctx(bot)), null);
  rec.values.showBots = true;
  assert.strictEqual((await rec.accessories[0].render(ctx(bot))).text, "Mod");
});

t("DMs and people with no roles show nothing", async () => {
  const rec = load(FILE, { sql: cache().sql });
  assert.strictEqual(await rec.accessories[0].render(ctx(msg("1", person, { channel_id: "77" }))), null);
  assert.strictEqual(await rec.accessories[0].render(ctx(msg("2", { id: "6" }))), null);
  assert.strictEqual(await rec.accessories[0].render({ messageId: "3" }), null);
});

t("lookups are cached per channel, server and member", async () => {
  const c = cache();
  const rec = load(FILE, { sql: c.sql });
  await rec.accessories[0].render(ctx(msg("1", person)));
  await rec.accessories[0].render(ctx(msg("2", person)));
  assert.deepStrictEqual(c.asked, ["channels", "members", "guilds"]);
});

t("hiding from the menu shows the next role, and unhiding brings it back", async () => {
  const rec = load(FILE, { sql: cache().sql });
  const m = msg("1", person);
  await rec.accessories[0].render(ctx(m));
  const [hide, unhide] = rec.actions;
  assert.strictEqual(hide.label, "Hide Role in Chat");
  assert.ok(hide.visible(ctx(m)));
  assert.ok(!unhide.visible(ctx(m)));
  hide.onPress(ctx(m));
  assert.deepStrictEqual(rec.stored.get("excludedRoles"), JSON.stringify(["2"]));
  assert.ok(rec.redraws.length > 0);
  assert.deepStrictEqual(await rec.accessories[0].render(ctx(m)), { text: "Member" });
  assert.ok(unhide.visible(ctx(m)));
  unhide.onPress(ctx(m));
  assert.strictEqual(rec.stored.has("excludedRoles"), false);
  assert.strictEqual((await rec.accessories[0].render(ctx(m))).text, "Mod");
});

t("the clear button shows every role again, and the rows can be renamed", async () => {
  const rec = load(FILE, { sql: cache().sql });
  rec.stored.set("excludedRoles", JSON.stringify(["2", "1"]));
  assert.strictEqual(await rec.accessories[0].render(ctx(msg("1", person))), null);
  rec.specs.showAll.onPress();
  assert.strictEqual(rec.stored.has("excludedRoles"), false);
  assert.strictEqual(rec.toasts.length, 1);
  rec.values.hideLabel = "Hide";
  rec.specs.hideLabel.onChange("Hide");
  assert.deepStrictEqual(rec.actions.map((a) => a.label), ["Hide", "Unhide Roles in Chat"]);
});

t("role changes reload the server's roles, member changes swap the member's", async () => {
  const c = cache();
  const rec = load(FILE, { sql: c.sql });
  const m = msg("1", person);
  await rec.accessories[0].render(ctx(m));
  fire(rec, "guildRoleUpdate", { guild_id: G, role: ROLES[1] });
  await rec.accessories[0].render(ctx(m));
  assert.strictEqual(c.asked.filter((x) => x === "guilds").length, 2);
  const before = rec.redraws.length;
  fire(rec, "guildMemberUpdate", { guild_id: G, user: person, roles: ["1", "2"] });
  assert.strictEqual(rec.redraws.length, before);
  fire(rec, "guildMemberUpdate", { guild_id: G, user: person, roles: ["3"] });
  assert.strictEqual(rec.redraws.length, before + 1);
  assert.strictEqual((await rec.accessories[0].render(ctx(m))).text, "Admin");
});

t("a broken cache read shows nothing instead of failing", async () => {
  const rec = load(FILE, { sql: async () => { throw new Error("no table"); } });
  assert.strictEqual(await rec.accessories[0].render(ctx(msg("1", person))), null);
});

t("unload removes both rows", () => {
  const rec = load(FILE, { sql: cache().sql });
  rec.unload.forEach((fn) => fn());
  assert.strictEqual(rec.actions.length, 0);
});
