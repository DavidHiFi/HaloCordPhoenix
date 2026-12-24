// @description Gives every person their own colour, worked out from their id like an IRC client does. Shows as a dot after their name, or colours their messages. Only this device changes.
// @version 0.1.1
// @author DavidHiFi
// @permissions gateway

// Ported from Vencord's IrcColors. Vencord swapped the name colour Discord draws
// for one made from the person's id (xxHash64 of the id, modulo 360, as the hue).
// Phoenix gives plugins no way to recolour only the name, so the colour shows as
// a dot after the name, or as a tint that colours the name and the message text
// together. The hue is the same as Vencord's, so people keep their colour.

(() => {
  "use strict";

  const MASK = (1n << 64n) - 1n;
  const P1 = 11400714785074694791n;
  const P2 = 14029467366897019727n;
  const P3 = 1609587929392839161n;
  const P4 = 9650029242287828579n;
  const P5 = 2870177450012600261n;

  const rotl = (x, r) => ((x << BigInt(r)) | (x >> BigInt(64 - r))) & MASK;
  const mul = (a, b) => (a * b) & MASK;

  function round(acc, lane) {
    acc = (acc + mul(lane, P2)) & MASK;
    return mul(rotl(acc, 31), P1);
  }

  function merge(acc, val) {
    acc ^= round(0n, val);
    return (mul(acc, P1) + P4) & MASK;
  }

  function lane64(b, i) {
    let v = 0n;
    for (let k = 7; k >= 0; k--) v = (v << 8n) | BigInt(b[i + k]);
    return v;
  }

  function lane32(b, i) {
    return BigInt(b[i] | (b[i + 1] << 8) | (b[i + 2] << 16)) | (BigInt(b[i + 3]) << 24n);
  }

  /// XXH64 of the text's UTF-8 bytes with seed 0, as @intrnl/xxhash64 computes it.
  function xxh64(text) {
    const b = new TextEncoder().encode(text);
    const len = b.length;
    let i = 0;
    let h;
    if (len >= 32) {
      let v1 = (P1 + P2) & MASK;
      let v2 = P2;
      let v3 = 0n;
      let v4 = (0n - P1) & MASK;
      for (; i + 32 <= len; i += 32) {
        v1 = round(v1, lane64(b, i));
        v2 = round(v2, lane64(b, i + 8));
        v3 = round(v3, lane64(b, i + 16));
        v4 = round(v4, lane64(b, i + 24));
      }
      h = (rotl(v1, 1) + rotl(v2, 7) + rotl(v3, 12) + rotl(v4, 18)) & MASK;
      h = merge(merge(merge(merge(h, v1), v2), v3), v4);
    } else {
      h = P5;
    }
    h = (h + BigInt(len)) & MASK;
    for (; i + 8 <= len; i += 8) h = (mul(rotl(h ^ round(0n, lane64(b, i)), 27), P1) + P4) & MASK;
    if (i + 4 <= len) {
      h = (mul(rotl(h ^ mul(lane32(b, i), P1), 23), P2) + P3) & MASK;
      i += 4;
    }
    for (; i < len; i++) h = mul(rotl(h ^ mul(BigInt(b[i]), P5), 11), P1);
    h = mul(h ^ (h >> 33n), P2);
    h = mul(h ^ (h >> 29n), P3);
    return h ^ (h >> 32n);
  }

  const hues = new Map();
  function hueOf(id) {
    let hue = hues.get(id);
    if (hue === undefined) {
      hue = Number(xxh64(id) % 360n);
      if (hues.size > 4096) hues.clear();
      hues.set(id, hue);
    }
    return hue;
  }

  /// 32-bit ARGB from a hue (degrees) and saturation and lightness (0 to 100).
  function argb(hue, sat, light) {
    const s = Math.min(100, Math.max(0, sat)) / 100;
    const l = Math.min(100, Math.max(0, light)) / 100;
    const k = (n) => (n + hue / 30) % 12;
    const a = s * Math.min(l, 1 - l);
    const f = (n) => Math.round(255 * (l - a * Math.max(-1, Math.min(k(n) - 3, 9 - k(n), 1))));
    return ((0xff << 24) | (f(0) << 16) | (f(8) << 8) | f(4)) >>> 0;
  }

  const redraw = () => {
    for (const remover of removers) if (remover && typeof remover.update === "function") remover.update();
  };

  const settings = phoenix.settings.define({
    mode: {
      type: "select",
      title: "How the colour shows",
      description: "A dot after each name, or the name and message text in the person's colour. HaloCord cannot colour only the name.",
      options: [
        { value: "dot", label: "Dot after the name" },
        { value: "tint", label: "Name and message text" },
        { value: "both", label: "Both" },
      ],
      default: "dot",
      onChange: () => setup(),
    },
    lightness: { type: "number", title: "Lightness", description: "Lightness, in %. Change if the colours are too light or too dark.", default: 70, onChange: redraw },
    saturation: { type: "number", title: "Saturation", description: "0 to 100.", default: 100, onChange: redraw },
    applyColorOnlyInDms: { type: "switch", title: "Apply colour only in DMs", description: "Apply colours only in direct messages; do not apply colours in servers. The dot after names still shows everywhere.", default: false, onChange: redraw },
    dmContrast: { type: "switch", title: "Keep DM colours apart", description: "In a DM, flip the other person's colour when it sits too close to yours.", default: true, onChange: redraw },
    memberListColors: { type: "switch", title: "Member list colours", description: "Replace role colours in the member list with a dot in each person's colour, after their name in the member list and DM list.", default: true, onChange: () => setup() },
    skipSelf: { type: "switch", title: "Leave my own messages alone", description: "Your own name and messages keep Discord's colours.", default: false, onChange: redraw },
  });

  const DOT = '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><circle cx="8" cy="8" r="4.5" fill="currentColor"/></svg>';

  function colourFor(id, privateChat, me) {
    let hue = hueOf(id);
    if (privateChat && settings.dmContrast && me && me !== id) {
      const mine = hueOf(me);
      const diff = Math.min(Math.abs(mine - hue), 360 - Math.abs(mine - hue));
      if (diff < 70) hue = (hue + 180) % 360;
    }
    return argb(hue, Number(settings.saturation), Number(settings.lightness));
  }

  function dot(id) {
    const color = colourFor(id, false, null);
    return { text: "●", color, icons: [{ svg: DOT, color }] };
  }

  const kinds = new Map();
  /// Whether a channel is a DM or group DM, from Phoenix's cache. Unknown is null.
  async function isPrivate(channelId) {
    if (!channelId) return null;
    if (kinds.has(channelId)) return kinds.get(channelId);
    let kind = null;
    try {
      const rows = await phoenix.stores.sql(
        "SELECT json_extract(CAST(v AS TEXT), '$.type') AS t FROM channels WHERE k = ? OR k LIKE ? LIMIT 1",
        channelId.padStart(20, "0"),
        `%:${channelId.padStart(20, "0")}`,
      );
      if (rows.length && rows[0].t !== null && rows[0].t !== undefined) kind = Number(rows[0].t) === 1 || Number(rows[0].t) === 3;
    } catch (_) {
      kind = null;
    }
    if (kind !== null) {
      if (kinds.size > 2048) kinds.clear();
      kinds.set(channelId, kind);
    }
    return kind;
  }

  async function tint(ctx) {
    const message = ctx.message;
    const id = message && message.author && message.author.id;
    if (!id) return undefined;
    if (settings.skipSelf && ctx.currentUserId && id === ctx.currentUserId) return undefined;
    const channelId = (message && message.channel_id) || ctx.channelId;
    const privateChat = message.guild_id ? false : await isPrivate(channelId);
    if (settings.applyColorOnlyInDms && privateChat !== true) return undefined;
    return { tint: colourFor(id, privateChat === true, ctx.currentUserId) };
  }

  const removers = [];

  function setup() {
    while (removers.length) {
      const remove = removers.pop();
      if (typeof remove === "function") remove();
    }
    const mode = settings.mode;
    if (mode === "tint" || mode === "both") removers.push(phoenix.ui.addMessageAccessory({ placement: "content", render: tint }));
    if ((mode === "dot" || mode === "both") && typeof phoenix.ui.addMessageHeaderDecoration === "function") {
      removers.push(
        phoenix.ui.addMessageHeaderDecoration({
          render: (ctx) => (ctx.userId && !(settings.skipSelf && ctx.userId === me()) ? dot(ctx.userId) : undefined),
        }),
      );
    }
    if (settings.memberListColors && typeof phoenix.ui.addMemberDecoration === "function") {
      removers.push(phoenix.ui.addMemberDecoration({ render: (ctx) => (ctx.userId ? dot(ctx.userId) : undefined) }));
    }
  }

  let myId = null;
  const me = () => myId;
  if (typeof phoenix.onAccountSwitch === "function") phoenix.onAccountSwitch((id) => {
    myId = id;
    redraw();
  });
  if (phoenix.gateway && phoenix.gateway.ready) phoenix.on(phoenix.gateway.ready, (ready) => {
    myId = (ready && ready.user && ready.user.id) || myId;
  });

  setup();
})();
