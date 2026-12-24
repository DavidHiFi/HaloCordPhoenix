// @description Shows a message author's Discord, Nitro, Vencord and Equicord badges beside their name in chat. Only this device changes.
// @version 0.2.0
// @author DavidHiFi
// @permissions gateway discord http

// Ported from Equicord's ShowBadgesInChat. The badges come from the author's public flags, read
// from messages as they arrive and load, and from Phoenix's cache. The Nitro badge needs the
// person's Nitro type, which Discord only sends with their profile, so it shows for people whose
// profile was opened since Discord started, the same as Equicord. Donor and contributor badges
// come from Vencord's and Equicord's public badge lists, read whole, so no list server learns who
// is being looked at. Nothing is sent to Discord.

(() => {
  "use strict";

  const CDN = "https://cdn.discordapp.com/badge-icons/";
  /// How many people's badges are kept in memory.
  const REMEMBERED = 5000;

  /// Bit of the public flags, name, Discord's badge picture and the colour drawn on desktop, in
  /// Equicord's order.
  const PROFILE_BADGES = Object.freeze([
    [0, "Discord Staff", "5e74e9b61934fc1f67c65515d1f7e60d", 0xff5865f2],
    [1, "Partnered Server Owner", "3f9748e53446a137a052f3454e2de41e", 0xff4087ed],
    [2, "HypeSquad Events", "bf01d1073931f921909045f3a39fd264", 0xfffbb848],
    [6, "HypeSquad Bravery", "8a88d63823d8a71cd5e390baa45efa02", 0xff9c84ef],
    [7, "HypeSquad Brilliance", "011940fd013da3f7fb926e4a1cd2e618", 0xfff47b67],
    [8, "HypeSquad Balance", "3aa41de486fa12454c3761e8e223442e", 0xff45ddc0],
    [3, "Discord Bug Hunter", "2717692c7dca7289b35297368a940dd0", 0xff3ba55c],
    [14, "Discord Bug Hunter", "848f79194d4be5ff5f81505cbd0ce1e6", 0xfffaa61a],
    [17, "Early Verified Bot Developer", "6df5892e0f35b051f8b61eace34f4967", 0xff7289da],
    [9, "Early Supporter", "7060786766c9c840eb3019e725d2b358", 0xfff47fff],
    [18, "Moderator Programs Alumni", "fee1624003e2fee35cb398e125dc479b", 0xff00b0f4],
  ]);
  const NITRO = ["2ba85e8026a8614b640c2837bcdfe21b", 0xffff73fa];

  /// Where the donors and the contributors are listed, as in TestCord's own badge code.
  const VENCORD_DONORS = "https://badges.vencord.dev/badges.json";
  const EQUICORD_DONORS = "https://badge.equicord.org/badges.json";
  const CONTRIBUTORS = "https://badges.equicord.org/users";
  const EQUICORD_CONTRIBUTOR = { name: "Equicord Contributor", uri: "https://equicord.org/assets/favicon.png" };
  const VENCORD_CONTRIBUTOR = { name: "Vencord Contributor", uri: "https://cdn.discordapp.com/emojis/1092089799109775453.png" };
  /// How long a list is kept before it is read again.
  const LIST_AGE = 6 * 60 * 60 * 1000;
  /// How long to leave a list alone after it could not be read.
  const RETRY_AGE = 10 * 60 * 1000;
  /// Sunbird draws this many pictures beside a name at most.
  const MOST_ICONS = 8;

  /// Each badge's picture is Discord's own. These shapes stand in where a picture cannot be drawn.
  const SHIELD = '<svg viewBox="0 0 24 24"><path d="M12 2 4 5v6c0 5 3.4 9.7 8 11 4.6-1.3 8-6 8-11V5l-8-3Z"/></svg>';
  const GEM = '<svg viewBox="0 0 24 24"><path d="M6 3h12l4 6-10 12L2 9l4-6Z"/></svg>';

  const settings = phoenix.settings.define({
    showEquicordDonor: {
      type: "switch",
      title: "Equicord donor badges",
      description: "Show Equicord donor badges.",
      default: true,
      onChange: () => changed(),
    },
    showEquicordContributor: {
      type: "switch",
      title: "Equicord contributor badge",
      description: "Show the Equicord contributor badge.",
      default: true,
      onChange: () => changed(),
    },
    showVencordDonor: {
      type: "switch",
      title: "Vencord donor badges",
      description: "Show Vencord donor badges.",
      default: true,
      onChange: () => changed(),
    },
    showVencordContributor: {
      type: "switch",
      title: "Vencord contributor badge",
      description: "Show the Vencord contributor badge.",
      default: true,
      onChange: () => changed(),
    },
    showDiscordProfile: {
      type: "switch",
      title: "Discord profile badges (HypeSquad, Discord Staff, Early Supporter, etc.)",
      description: "Show Discord profile badges.",
      default: true,
      onChange: () => changed(),
    },
    showDiscordNitro: {
      type: "switch",
      title: "Nitro badge",
      description: "Show the Nitro badge, for people whose profile was opened since Discord started.",
      default: true,
      onChange: () => changed(),
    },
    EquicordDonorPosition: {
      type: "number",
      title: "Equicord donor badges: place",
      description: "The position of the Equicord donor badges. Lower numbers come first.",
      default: 0,
      onChange: () => redraw(),
    },
    EquicordContributorPosition: {
      type: "number",
      title: "Equicord contributor badge: place",
      description: "The position of the Equicord contributor badge. Lower numbers come first.",
      default: 1,
      onChange: () => redraw(),
    },
    VencordDonorPosition: {
      type: "number",
      title: "Vencord donor badges: place",
      description: "The position of the Vencord donor badges. Lower numbers come first.",
      default: 4,
      onChange: () => redraw(),
    },
    VencordContributorPosition: {
      type: "number",
      title: "Vencord contributor badge: place",
      description: "The position of the Vencord contributor badge. Lower numbers come first.",
      default: 5,
      onChange: () => redraw(),
    },
    DiscordProfilePosition: {
      type: "number",
      title: "Discord profile badges: place",
      description: "The position of the Discord profile badges. Lower numbers come first.",
      default: 6,
      onChange: () => redraw(),
    },
    DiscordNitroPosition: {
      type: "number",
      title: "Nitro badge: place",
      description: "The position of the Nitro badge. Lower numbers come first.",
      default: 7,
      onChange: () => redraw(),
    },
    colourful: {
      type: "switch",
      title: "Colour the stand-in shapes",
      description: "Where a badge's picture cannot be drawn, colour its shape. Off uses the text colour.",
      default: true,
      onChange: () => redraw(),
    },
    roundness: {
      type: "number",
      title: "Badge corner roundness",
      description: "How round each badge's corners are, in pixels. 0 keeps them square.",
      default: 0,
      onChange: () => redraw(),
    },
  });

  /// One badge list each: user id to its badges, when it was read, and whether a read is running.
  const lists = {
    vencordDonors: { url: VENCORD_DONORS, people: new Map(), due: 0, reading: false, read: donors },
    equicordDonors: { url: EQUICORD_DONORS, people: new Map(), due: 0, reading: false, read: donors },
    contributors: { url: CONTRIBUTORS, people: new Map(), due: 0, reading: false, read: contributors },
  };

  function donors(json) {
    const found = new Map();
    for (const [userId, list] of Object.entries(json || {})) {
      if (!Array.isArray(list)) continue;
      const badges = list
        .filter((b) => b && typeof b.badge === "string" && b.badge.startsWith("https://"))
        .map((b) => ({ name: String(b.tooltip || "Donor"), uri: b.badge }));
      if (badges.length) found.set(userId, badges);
    }
    return found;
  }

  /// User id to which of the two contributor badges they have.
  function contributors(json) {
    const found = new Map();
    for (const [userId, list] of Object.entries((json && json.users) || {})) {
      if (!Array.isArray(list)) continue;
      const has = (mod, tooltip) => list.some((b) => b && b.mod === mod && b.tooltip === tooltip);
      const vencord = has("vencord", VENCORD_CONTRIBUTOR.name);
      const equicord = has("equicord", EQUICORD_CONTRIBUTOR.name);
      if (vencord || equicord) found.set(userId, { vencord, equicord });
    }
    return found;
  }

  /// What `list` says about someone, reading it in the background when it is old.
  function listed(list, userId) {
    if (!list.reading && Date.now() >= list.due) {
      list.reading = true;
      phoenix
        .fetch(list.url)
        .then((answer) => {
          if (!answer.ok) throw new Error(`answered ${answer.status}`);
          list.people = list.read(answer.json());
          list.due = Date.now() + LIST_AGE;
          redraw();
        })
        .catch(() => {
          list.due = Date.now() + RETRY_AGE;
        })
        .then(() => {
          list.reading = false;
        });
    }
    return list.people.get(userId);
  }

  function changed() {
    for (const list of Object.values(lists)) if (!list.people.size) list.due = 0;
    redraw();
  }

  /// User id to `{ flags, premium }`; either may be missing.
  const people = new Map();
  const asked = new Set();

  function learn(userId, facts) {
    if (typeof userId !== "string") return false;
    const before = people.get(userId) || {};
    const after = { ...before };
    if (typeof facts.flags === "number") after.flags = facts.flags;
    if (typeof facts.premium === "number") after.premium = facts.premium;
    const changed = after.flags !== before.flags || after.premium !== before.premium;
    people.delete(userId);
    people.set(userId, after);
    while (people.size > REMEMBERED) {
      const oldest = people.keys().next().value;
      people.delete(oldest);
      asked.delete(oldest);
    }
    return changed;
  }

  function learnAuthor(message) {
    const author = message && message.author;
    if (author && learn(author.id, { flags: author.public_flags, premium: author.premium_type })) redraw(author.id);
  }

  function nitroName(premium) {
    if (premium === 3) return "Discord Nitro Basic";
    if (premium === 1) return "Discord Nitro Classic";
    return "Discord Nitro";
  }

  /// The badges to draw for someone, as `{ name, uri, color, svg }` in order.
  function badgesFor(userId, person) {
    const sources = [];
    const add = (place, badges) => {
      if (badges && badges.length) sources.push({ place: Number(settings[place]) || 0, badges });
    };
    const outside = (b) => ({ ...b, color: 0xff89b4fa, svg: SHIELD });
    if (settings.showEquicordDonor) add("EquicordDonorPosition", (listed(lists.equicordDonors, userId) || []).map(outside));
    if (settings.showVencordDonor) add("VencordDonorPosition", (listed(lists.vencordDonors, userId) || []).map(outside));
    if (settings.showEquicordContributor || settings.showVencordContributor) {
      const has = listed(lists.contributors, userId) || {};
      if (settings.showEquicordContributor && has.equicord) add("EquicordContributorPosition", [outside(EQUICORD_CONTRIBUTOR)]);
      if (settings.showVencordContributor && has.vencord) add("VencordContributorPosition", [outside(VENCORD_CONTRIBUTOR)]);
    }
    const flags = person.flags | 0;
    if (settings.showDiscordProfile) {
      add(
        "DiscordProfilePosition",
        PROFILE_BADGES.filter(([bit]) => flags & (1 << bit)).map(([, name, hash, color]) => ({ name, uri: `${CDN}${hash}.png`, color, svg: SHIELD })),
      );
    }
    if (settings.showDiscordNitro && (person.premium | 0) > 0) {
      add("DiscordNitroPosition", [{ name: nitroName(person.premium), uri: `${CDN}${NITRO[0]}.png`, color: NITRO[1], svg: GEM }]);
    }
    return sources
      .sort((a, b) => a.place - b.place)
      .flatMap((source) => source.badges)
      .slice(0, MOST_ICONS);
  }

  /// Phoenix's cache keys ids padded to 20 digits.
  const key = (id) => String(id).padStart(20, "0");

  function lookUp(userId) {
    if (asked.has(userId) || !phoenix.stores) return;
    asked.add(userId);
    phoenix.stores
      .sql("select json_extract(cast(v as text), '$.public_flags') as f from users where k = ?", key(userId))
      .then((rows) => {
        const flags = rows && rows[0] ? Number(rows[0].f) : NaN;
        if (Number.isFinite(flags) && learn(userId, { flags })) redraw(userId);
      })
      .catch(() => {});
  }

  function render(ctx) {
    const person = people.get(ctx.userId) || {};
    if (typeof person.flags !== "number") lookUp(ctx.userId);
    const badges = badgesFor(ctx.userId, person);
    if (!badges.length) return null;
    const radius = Math.max(0, Number(settings.roundness) || 0);
    return {
      text: badges.map((b) => b.name).join(", "),
      icons: badges.map((b) => {
        const icon = { svg: b.svg, uri: b.uri, radius };
        if (settings.colourful) icon.color = b.color;
        return icon;
      }),
    };
  }

  const decoration = phoenix.ui.addMessageHeaderDecoration
    ? phoenix.ui.addMessageHeaderDecoration({ render })
    : null;

  function redraw(userId) {
    if (decoration && decoration.update) decoration.update(userId);
  }

  for (const name of ["messageCreate", "messageUpdate"]) {
    const sig = phoenix.gateway[name];
    if (sig) phoenix.on(sig, learnAuthor);
  }

  phoenix.discord.onResponse({ method: "GET", pathSuffix: "/messages" }, (res) => {
    const list = res.json();
    if (Array.isArray(list)) list.forEach(learnAuthor);
    return undefined;
  });

  /// A profile carries the Nitro type, which messages leave out.
  phoenix.discord.onResponse({ method: "GET", pathSuffix: "/profile" }, (res) => {
    const profile = res.json();
    const user = profile && profile.user;
    if (!user) return undefined;
    const premium = typeof profile.premium_type === "number" ? profile.premium_type : user.premium_type;
    if (learn(user.id, { flags: user.public_flags ?? user.flags, premium: premium ?? 0 })) redraw(user.id);
    return undefined;
  });

  if (!decoration) phoenix.ui.toast("Show Badges In Chat: this Discord build cannot draw beside names");

  phoenix.onUnload(() => {
    people.clear();
    asked.clear();
    for (const list of Object.values(lists)) list.people.clear();
  });
})();
