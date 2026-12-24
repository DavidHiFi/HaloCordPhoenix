"use strict";
const assert = require("node:assert");
const path = require("node:path");
const t = require("node:test");
const { load, fire, respond } = require("./phoenix-stub.cjs");

const FILE = path.join(__dirname, "../../plugins/hc-show-badges-in-chat/hc-show-badges-in-chat.js");

const STAFF = 1 << 0;
const BRAVERY = 1 << 6;
const EARLY = 1 << 9;
const msg = (id, author) => ({ id, channel_id: "9", content: "hi", author });
const render = (rec, userId) => rec.headers[0].render({ userId });
const names = (out) => out && out.text;
const tick = () => new Promise((r) => setImmediate(r));

t("a message author's public flags become badges, in Equicord's order", () => {
  const rec = load(FILE);
  fire(rec, "messageCreate", msg("1", { id: "5", public_flags: EARLY | BRAVERY | STAFF }));
  const out = render(rec, "5");
  assert.strictEqual(names(out), "Discord Staff, HypeSquad Bravery, Early Supporter");
  assert.strictEqual(out.icons.length, 3);
  assert.match(out.icons[0].uri, /badge-icons\/5e74e9b61934fc1f67c65515d1f7e60d\.png$/);
  assert.strictEqual(out.icons[0].color, 0xff5865f2);
  assert.deepStrictEqual(rec.redraws, ["5"]);
});

t("someone with no badges draws nothing", () => {
  const rec = load(FILE);
  fire(rec, "messageCreate", msg("1", { id: "5", public_flags: 0 }));
  assert.strictEqual(render(rec, "5"), null);
});

t("history pages teach badges too", () => {
  const rec = load(FILE);
  respond(rec, "GET", "/channels/9/messages", [msg("1", { id: "6", public_flags: BRAVERY })]);
  assert.strictEqual(names(render(rec, "6")), "HypeSquad Bravery");
});

t("Nitro shows once a profile says so, and the order setting moves it", () => {
  const rec = load(FILE);
  fire(rec, "messageCreate", msg("1", { id: "7", public_flags: STAFF }));
  respond(rec, "GET", "/users/7/profile", { user: { id: "7", public_flags: STAFF }, premium_type: 2 });
  assert.strictEqual(names(render(rec, "7")), "Discord Staff, Discord Nitro");
  rec.values.DiscordNitroPosition = 1;
  assert.strictEqual(names(render(rec, "7")), "Discord Nitro, Discord Staff");
  respond(rec, "GET", "/users/7/profile", { user: { id: "7", public_flags: 0 }, premium_type: 3 });
  assert.strictEqual(names(render(rec, "7")), "Discord Nitro Basic");
});

t("the switches hide each kind and turn colour off", () => {
  const rec = load(FILE);
  fire(rec, "messageCreate", msg("1", { id: "8", public_flags: STAFF, premium_type: 1 }));
  rec.values.showDiscordNitro = false;
  assert.strictEqual(names(render(rec, "8")), "Discord Staff");
  rec.values.showDiscordNitro = true;
  rec.values.showDiscordProfile = false;
  assert.strictEqual(names(render(rec, "8")), "Discord Nitro Classic");
  rec.values.colourful = false;
  rec.values.roundness = 4;
  const icon = render(rec, "8").icons[0];
  assert.strictEqual(icon.color, undefined);
  assert.strictEqual(icon.radius, 4);
});

t("an unknown author is looked up once in the cache by padded id", async () => {
  const asked = [];
  const rec = load(FILE, {
    sql: async (q, k) => { asked.push(k); return [{ f: EARLY }]; },
  });
  assert.strictEqual(render(rec, "42"), null);
  render(rec, "42");
  await tick();
  assert.deepStrictEqual(asked, ["00000000000000000042"]);
  assert.deepStrictEqual(rec.redraws, ["42"]);
  assert.strictEqual(names(render(rec, "42")), "Early Supporter");
});

t("a broken cache read is ignored", async () => {
  const rec = load(FILE, { sql: async () => { throw new Error("no table"); } });
  assert.strictEqual(render(rec, "43"), null);
  await tick();
  assert.strictEqual(render(rec, "43"), null);
});

t("memory is capped at 5000 people", () => {
  const rec = load(FILE);
  for (let i = 0; i < 5005; i++) fire(rec, "messageCreate", msg(String(i), { id: `u${i}`, public_flags: STAFF }));
  rec.sql = async () => [];
  assert.strictEqual(render(rec, "u0"), null);
  assert.strictEqual(names(render(rec, "u5004")), "Discord Staff");
});

t("unloading clears what it learned", () => {
  const rec = load(FILE);
  fire(rec, "messageCreate", msg("1", { id: "9", public_flags: STAFF }));
  rec.unload.forEach((fn) => fn());
  rec.sql = async () => [];
  assert.strictEqual(render(rec, "9"), null);
});

const lists = {
  "https://badges.vencord.dev/badges.json": { 5: [{ tooltip: "a donor", badge: "https://badges.vencord.dev/a.png" }] },
  "https://badge.equicord.org/badges.json": { 5: [{ tooltip: "kind soul", badge: "https://badge.equicord.org/b.webp" }, { tooltip: "odd", badge: "http://x/y.png" }] },
  "https://badges.equicord.org/users": {
    users: {
      5: [
        { mod: "vencord", tooltip: "Vencord Contributor", badge: "https://x/v.png" },
        { mod: "equicord", tooltip: "Equicord Contributor", badge: "https://x/e.png" },
      ],
      6: [{ mod: "aliucord", tooltip: "donor", badge: "https://x/z.png" }],
    },
  },
};

t("donor and contributor badges come first, in Equicord's order, with their own pictures", async () => {
  const asked = [];
  const rec = load(FILE, { fetch: async (url) => { asked.push(url); return { ok: true, status: 200, json: () => lists[url] }; } });
  fire(rec, "messageCreate", msg("1", { id: "5", public_flags: STAFF }));
  render(rec, "5");
  await tick();
  const out = render(rec, "5");
  assert.strictEqual(names(out), "kind soul, Equicord Contributor, a donor, Vencord Contributor, Discord Staff");
  assert.strictEqual(out.icons[0].uri, "https://badge.equicord.org/b.webp");
  assert.strictEqual(render(rec, "6"), null);
  assert.strictEqual(asked.length, 3, "each list is read once");
  rec.values.showVencordDonor = false;
  rec.values.showEquicordContributor = false;
  rec.values.DiscordProfilePosition = -1;
  assert.strictEqual(names(render(rec, "5")), "Discord Staff, kind soul, Vencord Contributor");
});

t("a list that cannot be read is left alone for a while", async () => {
  let asked = 0;
  const rec = load(FILE, { fetch: async () => { asked++; throw new Error("offline"); } });
  fire(rec, "messageCreate", msg("1", { id: "5", public_flags: STAFF }));
  render(rec, "5");
  await tick();
  assert.strictEqual(names(render(rec, "5")), "Discord Staff");
  await tick();
  assert.strictEqual(asked, 3);
});
