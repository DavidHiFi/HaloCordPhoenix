// @description Shows a message author's highest server role on their messages in chat. Hide a role from the message menu. Only this device changes.
// @version 0.1.0
// @author DavidHiFi
// @permissions gateway

// Ported from Equicord's ShowRolesInChat. The roles come from Phoenix's cache of servers and
// members, and from the member data Discord sends with each server message. Nothing is sent to
// Discord. Phoenix draws plugin text after a message's time rather than right after the name, so
// the role sits there.

(() => {
  "use strict";

  /// How many servers' role lists, members' roles, channels and messages are kept in memory.
  const GUILDS_KEPT = 200;
  const MEMBERS_KEPT = 5000;
  const CHANNELS_KEPT = 2000;
  const MESSAGES_KEPT = 1000;

  const settings = phoenix.settings.define({
    showBots: {
      type: "switch",
      title: "Show on bots",
      description: "Whether to show the highest role on bots.",
      default: false,
      onChange: () => redraw(),
    },
    useRoleColor: {
      type: "switch",
      title: "Use the role's colour",
      description: "Draw the role name in the role's colour. Off uses the normal text colour.",
      default: true,
      onChange: () => redraw(),
    },
    prefix: {
      type: "text",
      title: "Text before the role",
      description: "Shown before the role name, like a symbol. Empty shows the name alone.",
      default: "",
      onChange: () => redraw(),
    },
    hideLabel: {
      type: "text",
      title: "Hide row name",
      description: "What the message menu row that hides the shown role says.",
      default: "Hide Role in Chat",
      onChange: () => rebuildRows(),
    },
    unhideLabel: {
      type: "text",
      title: "Unhide row name",
      description: "What the message menu row that shows this person's hidden roles again says.",
      default: "Unhide Roles in Chat",
      onChange: () => rebuildRows(),
    },
    showAll: {
      type: "button",
      title: "Show every hidden role",
      description: "Empties the list of roles hidden in chat.",
      onPress: () => {
        phoenix.storage.delete("excludedRoles");
        redraw();
        phoenix.ui.toast("Every role shows in chat again");
      },
    },
  });

  const excluded = () => {
    const list = phoenix.storage.get("excludedRoles");
    return Array.isArray(list) ? list : [];
  };
  const setExcluded = (list) => {
    if (list.length) phoenix.storage.set("excludedRoles", list);
    else phoenix.storage.delete("excludedRoles");
  };

  /// A Map that forgets its oldest entry past `cap`.
  function capped(cap) {
    const map = new Map();
    return {
      get: (k) => map.get(k),
      has: (k) => map.has(k),
      delete: (k) => map.delete(k),
      clear: () => map.clear(),
      keys: () => map.keys(),
      set(k, v) {
        map.delete(k);
        map.set(k, v);
        while (map.size > cap) map.delete(map.keys().next().value);
      },
    };
  }

  /// Guild id to its roles, highest first.
  const guildRoles = capped(GUILDS_KEPT);
  /// `guild:user` to that member's role ids.
  const memberRoles = capped(MEMBERS_KEPT);
  /// Channel id to its guild id, or null for a DM.
  const channelGuild = capped(CHANNELS_KEPT);
  /// Message id to what was shown on it, for the menu rows.
  const shown = capped(MESSAGES_KEPT);

  /// Phoenix's cache keys ids padded to 20 digits.
  const pad = (id) => String(id).padStart(20, "0");
  const unpad = (id) => String(id).replace(/^0+/, "");
  const sql = (q, ...a) => (phoenix.stores ? phoenix.stores.sql(q, ...a) : Promise.resolve([]));
  const parse = (text) => {
    try {
      return typeof text === "string" ? JSON.parse(text) : text;
    } catch {
      return null;
    }
  };

  /// Highest first, as Discord sorts them.
  function sortRoles(roles) {
    return roles
      .filter((r) => r && typeof r.id === "string")
      .sort((a, b) => (b.position | 0) - (a.position | 0) || (BigInt(a.id) < BigInt(b.id) ? -1 : 1));
  }

  async function guildOf(message) {
    if (message.guild_id) return message.guild_id;
    const channelId = message.channel_id;
    if (!channelId) return null;
    if (channelGuild.has(channelId)) return channelGuild.get(channelId);
    const rows = await sql("select k from channels where k like ? limit 1", `%:${pad(channelId)}`);
    const guild = rows && rows[0] ? unpad(String(rows[0].k).split(":")[0]) : "";
    channelGuild.set(channelId, guild || null);
    return guild || null;
  }

  async function rolesOf(guildId) {
    if (guildRoles.has(guildId)) return guildRoles.get(guildId);
    const rows = await sql("select json_extract(cast(v as text), '$.roles') as r from guilds where k = ?", pad(guildId));
    const roles = rows && rows[0] ? parse(rows[0].r) : null;
    const sorted = Array.isArray(roles) ? sortRoles(roles) : [];
    guildRoles.set(guildId, sorted);
    return sorted;
  }

  async function rolesHeldBy(guildId, userId, message) {
    const k = `${guildId}:${userId}`;
    const sent = message.member && message.member.roles;
    if (Array.isArray(sent)) {
      memberRoles.set(k, sent);
      return sent;
    }
    if (memberRoles.has(k)) return memberRoles.get(k);
    const rows = await sql("select json_extract(cast(v as text), '$.roles') as r from members where k = ?", `${pad(guildId)}:${pad(userId)}`);
    const roles = rows && rows[0] ? parse(rows[0].r) : null;
    const held = Array.isArray(roles) ? roles : [];
    memberRoles.set(k, held);
    return held;
  }

  function colorOf(role) {
    const c = (role.colors && role.colors.primary_color) || role.color;
    return c ? (0xff000000 | c) >>> 0 : undefined;
  }

  async function render(ctx) {
    const message = ctx.message;
    const author = message && message.author;
    if (!author || (author.bot && !settings.showBots)) return null;
    let guildId;
    try {
      guildId = await guildOf(message);
      if (!guildId) return null;
      const held = await rolesHeldBy(guildId, author.id, message);
      if (!held.length) return null;
      const all = await rolesOf(guildId);
      const hidden = excluded();
      const role = all.find((r) => held.includes(r.id) && !hidden.includes(r.id));
      shown.set(ctx.messageId, { guildId, userId: author.id, role });
      if (!role) return null;
      const out = { text: `${settings.prefix || ""}${role.name}` };
      const color = settings.useRoleColor ? colorOf(role) : undefined;
      if (color !== undefined) out.color = color;
      return out;
    } catch {
      return null;
    }
  }

  const accessory = phoenix.ui.addMessageAccessory({ placement: "header", render });

  function redraw() {
    if (accessory.update) accessory.update();
  }

  /// The hidden roles this message's author holds, read from what was cached when it was drawn.
  function hiddenHeldBy(ctx) {
    const seen = shown.get(ctx.messageId);
    if (!seen) return [];
    const held = memberRoles.get(`${seen.guildId}:${seen.userId}`) || [];
    return excluded().filter((id) => held.includes(id));
  }

  let rows = [];
  function rebuildRows() {
    rows.forEach((remove) => remove());
    rows = [
      phoenix.ui.addMessageAction({
        label: settings.hideLabel || "Hide Role in Chat",
        priority: -10,
        visible: (ctx) => Boolean(shown.get(ctx.messageId) && shown.get(ctx.messageId).role),
        onPress: (ctx) => {
          const seen = shown.get(ctx.messageId);
          if (!seen || !seen.role) return;
          const list = excluded();
          if (!list.includes(seen.role.id)) setExcluded(list.concat(seen.role.id));
          redraw();
        },
      }),
      phoenix.ui.addMessageAction({
        label: settings.unhideLabel || "Unhide Roles in Chat",
        priority: -11,
        visible: (ctx) => hiddenHeldBy(ctx).length > 0,
        onPress: (ctx) => {
          const back = hiddenHeldBy(ctx);
          setExcluded(excluded().filter((id) => !back.includes(id)));
          redraw();
        },
      }),
    ];
  }
  rebuildRows();

  /// Role and member changes draw every message again with the new roles.
  function roleChanged(event) {
    if (event && event.guild_id) guildRoles.delete(event.guild_id);
    redraw();
  }
  for (const name of ["guildRoleCreate", "guildRoleUpdate", "guildRoleDelete"]) {
    const sig = phoenix.gateway[name];
    if (sig) phoenix.on(sig, roleChanged);
  }
  if (phoenix.gateway.guildMemberUpdate) {
    phoenix.on(phoenix.gateway.guildMemberUpdate, (event) => {
      const user = event && event.user;
      if (!event || !event.guild_id || !user || !Array.isArray(event.roles)) return;
      const k = `${event.guild_id}:${user.id}`;
      const before = memberRoles.get(k);
      if (before && before.length === event.roles.length && before.every((id) => event.roles.includes(id))) return;
      memberRoles.set(k, event.roles);
      redraw();
    });
  }

  phoenix.onUnload(() => {
    rows.forEach((remove) => remove());
    rows = [];
    for (const map of [guildRoles, memberRoles, channelGuild, shown]) map.clear();
  });
})();
