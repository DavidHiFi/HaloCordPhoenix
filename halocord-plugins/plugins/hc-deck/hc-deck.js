// @description Lets the HaloCord Stream Deck keys drive Discord: mute, deafen, camera, screen share, push to talk, leave, and the fake voice switches.
// @version 1.3.0
// @author DavidHiFi
// @platform windows
// @permissions gateway discord http hooks
"use strict";

// The Stream Deck plugin serves a small bridge on this computer. This plugin
// asks it for key presses (one long request at a time), runs them with the
// client's own commands, and sends back the voice state the keys draw.
// Fake mute, deafen and camera rewrite voice updates Discord already sends.
// Cut Mic can only mute the real microphone. Commands run outside gateway
// hooks because the command runner takes the same store lock.

(() => {
  const VERSION = "1.3.0";
  // Older single-window releases use the original route. A peer never
  // falls back to it, even if the hardware plugin needs an update.
  const profile = phoenix.profileNumber === undefined ? 1 : phoenix.profileNumber;
  if (!Number.isInteger(profile) || profile < 1 || profile > 0xffffffff) {
    phoenix.log.warn("hc-deck: controls paused because the profile number is unavailable");
    return;
  }
  const endpoint = profile === 1 ? "/sunbird" : "/profiles/" + profile;

  const settings = phoenix.settings.define({
    port: { type: "number", title: "Bridge port", description: "Where the Stream Deck plugin listens on this computer.", default: 47830 },
    header: { type: "text", title: "Bridge header", description: "Header the bridge requires on every request, as Name: value.", default: "X-HaloCord-Deck: 1" },
    wait: { type: "number", title: "Wait per request (ms)", description: "How long one request waits for a key press. Keep it under 14000.", default: 10000 },
    retry: { type: "number", title: "Retry after a failed request (ms)", description: "Pause before asking again when the Stream Deck is closed.", default: 3000 },
    startTimeout: { type: "number", title: "Startup read timeout (ms)", description: "How long to wait for Discord to answer at startup before trying again.", default: 4000 },
    push: { type: "number", title: "State check (ms)", description: "How often a changed voice state is sent to the keys.", default: 250 },
    fakeAutoEnable: { type: "switch", title: "Fake keys switch fake voice on", description: "Pressing a fake key while fake voice is off turns it on.", default: true },
    fakeAutoMute: { type: "switch", title: "Fake deafen mutes too", description: "Show you muted as well while fake deafen is on, as a real deafen does", default: true },
    gameName: { type: "text", title: "Fake game name", description: "What others see you playing while Fake Game is on.", default: "Minecraft" },
    swapInPlace: { type: "switch", title: "Swap screens without stopping", description: "While sharing, a screen key moves the live share to that screen without ending it. Off: stop the old share and start a new one.", default: true },
    jumpGap: { type: "number", title: "Screen jump gap (ms)", description: "When swapping is off or fails: after stopping one screen, wait this long before sharing the next, so Discord's late stop does not end the new share too.", default: 900 },
    jumpCheck: { type: "number", title: "Screen jump check (ms)", description: "How long after a jump to check the new share is still up, and start it again if Discord ended it. 0 turns the check off.", default: 1500 },
    screenOrder: { type: "text", title: "Screen order", description: "auto, or four screen numbers from Discord's list for slots 1 to 4 (left, main, right, top), like 2,1,3,4.", default: "auto" },
    verbose: { type: "switch", title: "Log every press", description: "Write each key press and its result to the HaloCord console.", default: false },
    status: { type: "notice", title: "Status", description: "Fake voice keys wait for Discord's next update. Disarm Cut Mic before unmuting in Discord." },
  });

  const log = phoenix.log;
  const store = phoenix.storage;
  let running = true;
  phoenix.onUnload(() => { running = false; });

  const real = {
    known: false, inCall: false, guild: null, channel: null,
    mute: false, deaf: false, video: false,
    sharing: false, streamKey: null, screen: 0, pttMode: false, talking: false, muteHeld: false,
  };
  const fake = { enabled: false, mute: false, deafen: false, camera: false, game: false, cutmic: false };
  const routes = store.get("routes") || {};
  const support = {};
  let screens = [];
  let me = null;
  let names = null;
  let dirty = true;
  // Key repeats and late releases belong to one physical press.
  let muteHoldId = null;
  let talkHoldId = null;
  let releaseNeeded = false;
  let releasing = null;
  function endHold() {
    real.muteHeld = false;
    muteHoldId = null;
    dirty = true;
  }
  let cutMicRequest = null;
  let selected = true;

  const VOICE_KEYS = ["mute", "deafen", "camera"];
  const WAIT_VOICE = "Waiting for Discord's next voice update";
  const WAIT_PRESENCE = "Waiting for Discord's next presence update";
  const WAIT_CUT_MIC = "Cut Mic is armed for the next call";
  const NO_GATEWAY = "This client has no outgoing gateway hook";
  const voiceHooks = !!(phoenix.gateway && phoenix.gateway.onSend);

  // The two switches live with Fake Voice in this profile. Only the local
  // settings bridge may change them. A key must never add control data to a
  // voice packet or depend on another plugin being there to strip it out.
  const SHARED_KEYS = ["mute", "deafen"];
  const GUARD_UNKNOWN = "Update HaloCord or wait for Fake Voice to finish starting";
  const PANEL_CUT = "Turn off Cut Mic in the Fake Voice panel first";
  const awaiting = new Map();
  let linked = false;
  let guard = null;
  let revision = null;
  let panelCut = false;
  let connection = 0;

  function syncLocal() {
    let view;
    try { view = phoenix.deckVoice?.read(); } catch { /* unavailable while reloading */ }
    const valid = view && (view.status === "ready" || view.status === "off") &&
      typeof view.guard === "string" && typeof view.revision === "string" &&
      typeof view.mute === "boolean" && typeof view.deafen === "boolean" &&
      typeof view.cutMic === "boolean";
    const active = !!valid && view.status === "ready";
    const next = valid ? view.status + "/" + view.guard : null;
    const cut = !!valid && view.cutMic;
    if (guard !== next || panelCut !== cut || linked !== active) {
      if (active !== linked || next === null) {
        for (const key of SHARED_KEYS) {
          fake[key] = false;
          awaiting.delete(key);
          support["fake-" + key] = !voiceHooks ? NO_GATEWAY : valid ? true : GUARD_UNKNOWN;
        }
      }
      guard = next;
      panelCut = cut;
      linked = active;
      dirty = true;
    }
    revision = valid ? view.revision : null;
    if (active) {
      for (const key of SHARED_KEYS) {
        if (fake[key] === view[key]) continue;
        fake[key] = view[key];
        awaiting.delete(key);
        support["fake-" + key] = voiceHooks ? WAIT_VOICE : NO_GATEWAY;
        dirty = true;
      }
    }
  }

  function micBlock() {
    if (guard === null) return GUARD_UNKNOWN;
    if (panelCut) return PANEL_CUT;
    return fake.cutmic ? "Disarm Cut Mic before unmuting" : "";
  }

  // At most this acknowledges our own echo. It cannot tell what a peer heard.
  function heardVoice(d) {
    if (!d || me == null || String(d.user_id) !== me || d.channel_id == null ||
        String(d.channel_id) !== real.channel) return;
    for (const [kind, expected] of awaiting) {
      if (d[expected.field] !== expected.value) continue;
      awaiting.delete(kind);
      support["fake-" + kind] = true;
      dirty = true;
    }
  }

  function waitForEcho(d) {
    for (const kind of VOICE_KEYS) {
      if (support["fake-" + kind] !== WAIT_VOICE) continue;
      const field = kind === "mute" ? "self_mute" : kind === "deafen" ? "self_deaf" : "self_video";
      // The other plugin applies its display switches after this hook.
      const value = linked && SHARED_KEYS.includes(kind) && fake[kind] ? true : d[field];
      if (typeof value === "boolean") awaiting.set(kind, { field, value });
    }
  }

  // ---- outgoing gateway frames -------------------------------------------

  function rewriteVoice(d) {
    if (!d || typeof d !== "object") return d;
    const channel = d.channel_id == null ? null : String(d.channel_id);
    if (channel == null || (real.channel != null && channel !== real.channel)) {
      connection += 1;
      awaiting.clear();
      endHold();
    }
    real.known = true;
    real.guild = d.guild_id == null ? null : String(d.guild_id);
    real.channel = channel;
    real.inCall = real.channel != null;
    real.mute = !!d.self_mute;
    real.deaf = !!d.self_deaf;
    real.video = !!d.self_video;
    dirty = true;
    if (!real.inCall) {
      real.sharing = false;
      real.streamKey = null;
      real.screen = 0;
      return d;
    }
    if (fake.cutmic) {
      if (d.self_mute === false) scheduleCutMic();
      else if (d.self_mute === true) support["fake-cutmic"] = true;
    }
    syncLocal();
    if (!fake.enabled) {
      waitForEcho(d);
      return d;
    }
    const out = Object.assign({}, d);
    if (!linked) {
      if (fake.mute) out.self_mute = true;
      if (fake.deafen) { out.self_deaf = true; if (settings.fakeAutoMute !== false) out.self_mute = true; }
    }
    if (fake.camera) out.self_video = true;
    waitForEcho(out);
    return out;
  }

  function rewritePresence(d) {
    if (support["fake-game"] === WAIT_PRESENCE) {
      support["fake-game"] = true;
      dirty = true;
    }
    if (!fake.enabled || !fake.game) return d;
    const name = settings.gameName || "Minecraft";
    const others = Array.isArray(d.activities) ? d.activities.filter((a) => !(a && a.type === 0 && a.name === name)) : [];
    support["fake-game"] = true;
    dirty = true;
    return Object.assign({}, d, { activities: [{ name, type: 0 }, ...others] });
  }

  if (voiceHooks) {
    phoenix.gateway.onSend(4, rewriteVoice);
    phoenix.gateway.onSend(3, rewritePresence);
    phoenix.gateway.onSend(18, (d) => {
      real.sharing = true;
      const kind = d.type || "guild";
      real.streamKey = d.guild_id ? `${kind}:${d.guild_id}:${d.channel_id}:${me || ""}` : `call:${d.channel_id}:${me || ""}`;
      dirty = true;
    });
    phoenix.gateway.onSend(19, () => { real.sharing = false; real.streamKey = null; real.screen = 0; dirty = true; });
    if (phoenix.gateway.voiceStateUpdate) phoenix.on(phoenix.gateway.voiceStateUpdate, heardVoice);
  } else {
    log.warn("hc-deck: no outgoing gateway hook on this client, fake keys are off");
    for (const kind of [...VOICE_KEYS, "game"]) {
      support[`fake-${kind}`] = NO_GATEWAY;
    }
  }

  // ---- client commands ----------------------------------------------------

  const has = (name) => !names || names.has(name);

  async function command(name, args) {
    const result = await phoenix.discord.command(name, args || {});
    return result;
  }

  /** Tries each [name, args] in turn, starting with the one that worked last time. */
  async function attempt(action, candidates) {
    const list = candidates.filter(([name]) => has(name));
    const first = routes[action];
    const order = list.map((_, i) => i);
    if (first != null && first < list.length) order.sort((a, b) => (b === first) - (a === first));
    let lastError = list.length ? "" : "Discord has no command for this";
    for (const index of order) {
      const [name, args] = list[index];
      if (action === "talk" && (args.active || args.value)) {
        syncLocal();
        if (!running || micBlock()) return { ok: false, error: micBlock() || "Deck closed" };
      }
      try {
        const result = await command(name, args);
        if (routes[action] !== index) { routes[action] = index; store.set("routes", routes); }
        support[action] = true;
        return { ok: true, via: name, result };
      } catch (error) {
        lastError = `${name}: ${String(error && error.message ? error.message : error)}`;
      }
    }
    // Only a route Discord does not have marks the key as not available; any
    // other failure (not in a call, a busy device) just fails this press.
    if (!list.length || /unknown variant|no command|unknown command/i.test(lastError)) support[action] = lastError;
    return { ok: false, error: lastError };
  }

  /** Runs one command, quietly, and returns its result or null. */
  async function quiet(name, args) {
    if (!has(name)) return null;
    try { return await command(name, args); } catch { return null; }
  }

  function find(value, keys) {
    if (!value || typeof value !== "object") return undefined;
    for (const k of keys) if (k in value) return value[k];
    for (const v of Object.values(value)) {
      if (v && typeof v === "object") {
        const hit = find(v, keys);
        if (hit !== undefined) return hit;
      }
    }
    return undefined;
  }

  function sameVoiceCall(state, channel) {
    if (!state || find(state, ["connected"]) === false) return false;
    const id = find(state, ["channel_id", "channel"]);
    return id != null && String(typeof id === "object" ? id.id : id) === channel;
  }

  function syncSharing(state) {
    const stream = find(state, ["self_stream", "streaming"]);
    if (stream === undefined) return;
    real.sharing = !!stream;
    if (!stream) { real.screen = 0; real.streamKey = null; }
    dirty = true;
  }

  async function readVoiceState() {
    const state = await quiet("voice_state");
    if (state && !real.known) {
      const channel = find(state, ["channel_id", "channel"]);
      if (channel !== undefined) {
        real.channel = channel == null ? null : String(typeof channel === "object" ? channel.id : channel);
        real.inCall = real.channel != null;
      }
      const guild = find(state, ["guild_id"]);
      if (guild !== undefined) real.guild = guild == null ? null : String(guild);
      const mute = find(state, ["self_mute", "mute", "muted"]);
      if (mute !== undefined) real.mute = !!mute;
      const deaf = find(state, ["self_deaf", "deaf", "deafened"]);
      if (deaf !== undefined) real.deaf = !!deaf;
      const video = find(state, ["self_video", "video"]);
      if (video !== undefined) real.video = !!video;
    }
    // Discord's own answer wins: the start and stop messages are not always
    // seen (a reload, a share started elsewhere), and a stale flag turns a
    // press on the live screen into a restart instead of a stop.
    syncSharing(state);
    const mode = await quiet("voice_input_mode");
    if (mode != null) {
      const text = JSON.stringify(mode).toLowerCase();
      const ptt = find(mode, ["push_to_talk", "ptt"]);
      real.pttMode = typeof ptt === "boolean" ? ptt : /"mode":\s*"push/.test(text);
    }
    dirty = true;
  }

  // ---- screens ------------------------------------------------------------

  function bounds(screen) {
    if (!screen || typeof screen !== "object") return null;
    const b = screen.bounds || screen.rect || screen.frame || screen;
    const x = Number(b.x ?? b.left), y = Number(b.y ?? b.top);
    const w = Number(b.width ?? (b.right != null ? b.right - x : NaN));
    const h = Number(b.height ?? (b.bottom != null ? b.bottom - y : NaN));
    return [x, y, w, h].every(Number.isFinite) ? { x, y, w, h } : null;
  }

  /** Slot 2 is the main screen, 1 the nearest on its left, 3 on its right, 4 above it. */
  function slotsFor(list) {
    const order = String(settings.screenOrder || "auto").trim().toLowerCase();
    if (order !== "auto" && order !== "") {
      const used = new Set();
      const slots = order.split(/[\s,;]+/).filter(Boolean).slice(0, 4).map((n) => {
        if (!/^\d+$/.test(n)) return null;
        const at = Number(n) - 1;
        if (at < 0 || at >= list.length || used.has(at)) return null;
        used.add(at);
        return list[at];
      });
      while (slots.length < 4) slots.push(null);
      return slots;
    }
    const placed = list.map((s) => ({ s, b: bounds(s) }));
    // This client's screen list carries no bounds, so there is no geometry
    // to guess from: slot N is entry N, matching its "Screen N" names. The
    // screen order setting remaps them when that guess is wrong.
    if (placed.some((p) => !p.b)) return [0, 1, 2, 3].map((i) => list[i] || null);
    const main = placed.find((p) => p.s.primary || p.s.is_primary || (p.b.x === 0 && p.b.y === 0)) || placed[0];
    const taken = new Set([main]);
    const near = (pick, dist) => {
      const hit = placed.filter((p) => !taken.has(p) && pick(p.b)).sort((a, b) => dist(a.b) - dist(b.b))[0];
      if (hit) taken.add(hit);
      return hit;
    };
    const m = main.b;
    const levelY = (b) => b.y < m.y + m.h && m.y < b.y + b.h;
    const levelX = (b) => b.x < m.x + m.w && m.x < b.x + b.w;
    const left = near((b) => b.x + b.w <= m.x && levelY(b), (b) => m.x - (b.x + b.w));
    const right = near((b) => b.x >= m.x + m.w && levelY(b), (b) => b.x - (m.x + m.w));
    const top = near((b) => b.y + b.h <= m.y && levelX(b), (b) => m.y - (b.y + b.h));
    return [left, main, right, top].map((p) => (p ? p.s : null));
  }

  async function readScreens() {
    const got = (await quiet("voice_screens")) || (await quiet("voice_go_live_sources"));
    // A failed read keeps the last known list: one missed answer must not
    // blank every screen key until the next press.
    if (got == null) return;
    let list;
    if (Array.isArray(got)) list = got;
    else if (typeof got === "object") {
      list = Object.values(got).find(Array.isArray);
      if (list === undefined) return;
    } else return;
    screens = slotsFor(list);
    dirty = true;
  }

  function screenId(s) {
    if (s == null) return null;
    if (typeof s === "string") return s || null;
    if (typeof s === "number") return Number.isFinite(s) ? s : null;
    if (typeof s !== "object") return null;
    for (const key of ["id", "source_id", "sourceId", "handle", "source"]) {
      const value = s[key];
      if (typeof value === "string" && value) return value;
      if (typeof value === "number" && Number.isFinite(value)) return value;
      if (value && typeof value === "object") {
        const nested = screenId(value);
        if (nested != null) return nested;
      }
    }
    return typeof s.name === "string" && s.name ? s.name : null;
  }

  const screenKind = (s) => {
    if (!s || typeof s !== "object") return "screen";
    const kind = s.kind || s.type;
    return typeof kind === "string" && kind ? kind : "screen";
  };

  // The client's start_stream takes no source, so a screen key has to set
  // the video source first. Discord's own op for that is SetVideoSource
  // {id, kind}; the Sunbird fork answers the matching set_video_source
  // command (older calls used the name set_stream_source, which the fork
  // still accepts). Screen keys send kind "screen" unless Discord's own
  // list for that entry says otherwise.
  //
  // null: untried, true: the fork hook answered, false: this loader has no
  // such command. Only a missing command settles it, so a timeout or a bad
  // id on one press does not switch the hook off for later presses. This
  // calls the command directly instead of through quiet(), because a
  // fork-only command never appears in Discord's hello list and quiet()
  // would filter it out forever.
  let streamSourceWorks = null;
  async function trySetStreamSource(source) {
    if (streamSourceWorks === false) return false;
    const id = screenId(source);
    if (id == null) return false;
    try {
      await command("set_video_source", { id: String(id), kind: screenKind(source) });
      streamSourceWorks = true;
      return true;
    } catch (error) {
      const message = String(error && error.message ? error.message : error);
      // Loaders up to 23157e6a store the source but answer {}, which the
      // runtime reports this way. The source is set.
      if (/neither ok nor error/i.test(message)) { streamSourceWorks = true; return true; }
      if (/unknown variant|unknown command|no such command/i.test(message)) streamSourceWorks = false;
      return false;
    }
  }

  // ---- fake voice ---------------------------------------------------------

  async function cutMic() {
    const state = await quiet("voice_state");
    if (!running || !fake.cutmic) return { ok: true };
    const channel = find(state, ["channel_id", "channel"]);
    const mute = find(state, ["self_mute", "mute", "muted"]);
    if (channel === null || find(state, ["connected"]) === false) {
      return { ok: true, note: WAIT_CUT_MIC };
    }
    if (channel === undefined || typeof mute !== "boolean") {
      return { ok: false, error: "Cut Mic could not read Discord's mic state" };
    }
    if (mute) return { ok: true };
    try {
      await command("set_self_mute_deaf", { mute: true });
      return { ok: true, via: "set_self_mute_deaf" };
    } catch {
      return { ok: false, error: "Cut Mic could not mute the mic. Use Discord's mute button." };
    }
  }

  function scheduleCutMic() {
    if (!cutMicRequest) {
      cutMicRequest = (async () => {
        // The outgoing hook holds the store lock. Read Discord after it returns.
        await phoenix.sleep(0);
        if (!running || !fake.cutmic) return { ok: true };
        const result = await cutMic();
        if (fake.cutmic) {
          support["fake-cutmic"] = result.error || result.note || true;
          dirty = true;
        }
        return result;
      })().finally(() => { cutMicRequest = null; });
    }
    return cutMicRequest;
  }

  function setCutMic(on) {
    fake.cutmic = on;
    support["fake-cutmic"] = true;
    dirty = true;
    return on ? scheduleCutMic() : { ok: true };
  }

  const NO_FAKE_STREAM = "HaloCord gives plugins no way to announce a stream without really sharing a screen";
  support["fake-stream"] = NO_FAKE_STREAM;

  function setFake(kind, on) {
    if (!voiceHooks) return { ok: false, error: NO_GATEWAY };
    if (SHARED_KEYS.includes(kind)) {
      if (guard === null) return { ok: false, error: GUARD_UNKNOWN };
      if (linked) {
        let accepted = false;
        try { accepted = phoenix.deckVoice.set(kind, on, revision) === true; } catch { /* reload */ }
        syncLocal();
        if (!accepted || !linked || fake[kind] !== on) {
          return { ok: false, error: "Fake Voice changed. Check the panel and try again." };
        }
        // Do not also enable independent camera or game choices.
        return { ok: true, note: WAIT_VOICE };
      }
    }
    const wasEnabled = fake.enabled;
    fake[kind] = on;
    if (on && kind !== "enabled" && settings.fakeAutoEnable) fake.enabled = true;
    const changed = [];
    if (fake.enabled !== wasEnabled) {
      for (const key of [...VOICE_KEYS, "game"]) {
        if (fake[key] && !(linked && SHARED_KEYS.includes(key))) changed.push(key);
      }
    } else if (kind !== "enabled" && fake.enabled) {
      changed.push(kind);
    }
    for (const key of changed) {
      awaiting.delete(key);
      support["fake-" + key] = key === "game" ? WAIT_PRESENCE : WAIT_VOICE;
    }
    dirty = true;
    return { ok: true, note: changed.length ? support[`fake-${changed[0]}`] : "" };
  }

  // ---- key presses ----------------------------------------------------------

  async function press(action, holdId = null) {
    syncLocal();
    const startShare = async (source, slot) => {
      const id = screenId(source);
      // Routes are cached by index, and the candidate list changes shape
      // with and without an id, so one shared "share" route would point at
      // a different candidate on the next press. Each screen slot keeps
      // its own route; the plain share key keeps "share".
      const routeKey = slot ? `share-${slot}` : "share";
      // Set the source before starting, then start with no source field:
      // the client ignores the choice otherwise and shares the primary
      // screen. When the source cannot be set, a screen key shares nothing:
      // showing a call the wrong monitor is worse than a key that fails.
      if (id != null && !(await trySetStreamSource(source)) && slot) {
        return { ok: false, error: "this HaloCord build cannot choose a screen, so nothing was shared" };
      }
      const done = await attempt(routeKey, [
        ["start_stream", {}],
      ]);
      // The Stream Deck keys look sharing support up under "share", so a
      // per-slot result still has to say whether sharing works at all.
      if (done.ok) support.share = true;
      else if (typeof support[routeKey] === "string" && support.share !== true) support.share = support[routeKey];
      return done;
    };
    // The stream key comes from our own start message. A share started
    // before this plugin loaded has none, so build it from the call Discord
    // reports: stop_stream needs the key.
    const currentStreamKey = async () => {
      if (real.streamKey) return real.streamKey;
      const state = await quiet("voice_state");
      const guild = find(state, ["guild_id"]);
      const channel = find(state, ["channel_id"]);
      if (!channel || !me) return null;
      return guild ? `guild:${guild}:${channel}:${me}` : `call:${channel}:${me}`;
    };
    const stopShare = async () => {
      const key = await currentStreamKey();
      const done = await attempt("stop-share", [
        ...(key ? [["stop_stream", { stream_key: key }]] : []),
        ["stop_stream", {}],
      ]);
      if (done.ok) { real.sharing = false; real.screen = 0; real.streamKey = null; dirty = true; }
      return done;
    };
    switch (action) {
      case "mute":
        if (micBlock()) return { ok: false, error: micBlock() };
        return attempt("mute", [["toggle_self_mute", {}]]);
      case "deafen":
        if (micBlock()) return { ok: false, error: micBlock() };
        return attempt("deafen", [["toggle_self_deaf", {}]]);
      case "camera":
        return real.video
          ? attempt("camera-off", [["stop_camera", {}]])
          : attempt("camera", [["start_camera", {}]]);
      case "share": return real.sharing ? stopShare() : startShare(null);
      case "voice-mode": {
        const mode = real.pttMode ? "voice_activity" : "push_to_talk";
        const camel = real.pttMode ? "VoiceActivity" : "PushToTalk";
        const done = await attempt("voice-mode", [
          ["set_voice_input_mode", { mode }], ["set_voice_input_mode", { input_mode: mode }],
          ["set_voice_input_mode", { mode: camel }], ["set_push_to_talk", { enabled: !real.pttMode }],
        ]);
        if (done.ok) { real.pttMode = !real.pttMode; dirty = true; }
        return done;
      }
      case "talk-up": {
        if (holdId !== null && holdId !== talkHoldId) return { ok: true };
        if (!real.talking) return { ok: true };
        releaseNeeded = true;
        return stopTalking();
      }
      case "talk-down": {
        if (releaseNeeded || releasing) return { ok: false, error: "Still releasing Push to Talk" };
        if (micBlock()) return { ok: false, error: micBlock() };
        if (real.talking) return talkHoldId === holdId
          ? { ok: true } : { ok: false, error: "Another key is holding Push to Talk" };
        const done = await attempt("talk", [["set_ptt_active", { active: true }], ["set_ptt_active", { value: true }]]);
        if (done.ok) {
          talkHoldId = holdId;
          real.talking = true;
          dirty = true;
        }
        return done;
      }
      case "mute-hold-down": {
        if (real.muteHeld && holdId === muteHoldId) return { ok: true };
        endHold();
        const channel = real.channel;
        const before = connection;
        const state = await quiet("voice_state");
        syncLocal();
        if (!running || before !== connection || !channel || channel !== real.channel || !sameVoiceCall(state, channel)) {
          return { ok: false, error: "Hold Mute needs an active call" };
        }
        const mute = find(state, ["self_mute", "mute", "muted"]);
        if (typeof mute !== "boolean") return { ok: false, error: "Cannot read the mic state" };
        real.muteHeld = true;
        muteHoldId = holdId;
        dirty = true;
        if (mute) return { ok: true };
        // Never use a blind toggle. A second press after a delayed response
        // could otherwise turn a muted mic back on.
        const done = await attempt("mutehold", [["set_self_mute_deaf", { mute: true }]]);
        if (!done.ok) endHold();
        return done;
      }
      case "mute-hold-cancel":
      case "mute-hold-up":
        // Phoenix cannot condition a restore on ownership of the original
        // mute. A second read can race with Cut Mic, deafen or a new call.
        if (muteHoldId === holdId) endHold();
        return { ok: true };
      case "leave":
        if (!real.inCall) return { ok: true, note: "not in a call" };
        return attempt("leave", [["leave_voice", {}]]);
      case "screen-1": case "screen-2": case "screen-3": case "screen-4": {
        await readScreens();
        const slot = Number(action.slice(-1));
        const target = screens[slot - 1];
        if (!target) return { ok: false, error: `no screen in slot ${slot}` };
        syncSharing(await quiet("voice_state"));
        if (real.sharing && real.screen === slot) return stopShare();
        if (real.sharing && settings.swapInPlace !== false) {
          // A start while sharing re-aims the live share at the newly set
          // screen: Discord switches the capture and the share never ends,
          // so viewers just see the other screen appear.
          const swapped = await startShare(target, slot);
          if (swapped.ok) {
            real.sharing = true;
            real.screen = slot;
            dirty = true;
            return swapped;
          }
          log.info(`hc-deck: swapping to screen ${slot} failed (${swapped.error}), stopping and starting instead`);
        }
        if (real.sharing) {
          const stopped = await stopShare();
          if (!stopped.ok) return stopped;
          // Discord reports the stop a moment later; starting before that
          // would let the late stop clear the new share's state.
          for (let waited = 0; real.sharing && waited < 2000; waited += 50) await phoenix.sleep(50);
          // Discord drops its own share at once, but the server's delete for
          // the old share lands a few hundred ms later. The new share has the
          // same stream key, so a start before that delete is ended by it.
          await phoenix.sleep(Math.max(0, Math.min(5000, Number(settings.jumpGap) || 0)));
          const done = await startShare(target, slot);
          if (!done.ok) return done;
          real.sharing = true;
          real.screen = slot;
          const check = Math.max(0, Math.min(5000, Number(settings.jumpCheck) || 0));
          if (check > 0) {
            await phoenix.sleep(check);
            const stream = find(await quiet("voice_state"), ["self_stream", "streaming"]);
            if (stream === false && real.screen === slot) {
              log.info(`hc-deck: screen ${slot} share was ended by the old share's stop, starting it again`);
              const again = await startShare(target, slot);
              if (again.ok) { real.sharing = true; real.screen = slot; }
              return again;
            }
          }
          return done;
        }
        const done = await startShare(target, slot);
        if (done.ok) { real.sharing = true; real.screen = slot; }
        return done;
      }
      case "fake-enabled": return setFake("enabled", !fake.enabled);
      case "fake-mute": return setFake("mute", !fake.mute);
      case "fake-deafen": return setFake("deafen", !fake.deafen);
      case "fake-camera": return setFake("camera", !fake.camera);
      case "fake-stream": return { ok: false, error: NO_FAKE_STREAM };
      case "fake-game": return setFake("game", !fake.game);
      case "fake-cutmic":
        if (panelCut && !fake.cutmic) return { ok: false, error: PANEL_CUT };
        return setCutMic(!fake.cutmic);
      case "refresh": await readVoiceState(); await readScreens(); return { ok: true };
      default: return { ok: false, error: `unknown key ${action}` };
    }
  }

  function snapshot() {
    syncLocal();
    return {
      ok: true, ready: real.known || real.inCall, version: VERSION, profile,
      inCall: real.inCall, mute: real.mute, deafen: real.deaf, camera: real.video, canFilm: real.inCall,
      sharing: real.sharing, canShare: real.inCall, pttMode: real.pttMode, talking: real.talking, muteHeld: real.muteHeld,
      fakeEnabled: fake.enabled, fakeMute: fake.mute, fakeDeafen: fake.deafen, fakeCamera: fake.camera,
      fakeStream: false, fakeGame: fake.game, fakeCutmic: fake.cutmic || panelCut, panelCutMic: panelCut, fakeLinked: linked,
      screens: [1, 2, 3, 4].map((slot) => ({ slot, present: !!screens[slot - 1], active: real.sharing && real.screen === slot })),
      support,
    };
  }

  // ---- bridge -----------------------------------------------------------------

  function headers() {
    const [name, ...rest] = String(settings.header || "X-HaloCord-Deck: 1").split(":");
    return { [name.trim()]: rest.join(":").trim(), "Content-Type": "application/json" };
  }

  const base = () => `http://127.0.0.1:${Math.round(Number(settings.port) || 47830)}`;

  async function post(path, body) {
    return phoenix.fetch(base() + path, { method: "POST", headers: headers(), body });
  }

  // Retry only a failed release. Keep accepting Leave, Mute and other
  // controls even when the audio device stays unavailable.
  async function stopTalking() {
    if (releasing) return releasing;
    releasing = attempt("talk", [["set_ptt_active", { active: false }], ["set_ptt_active", { value: false }]]);
    try {
      const done = await releasing;
      if (done.ok) {
        releaseNeeded = false;
        talkHoldId = null;
        real.talking = false;
        dirty = true;
      }
      return done;
    } finally {
      releasing = null;
    }
  }

  async function cancelHolds() {
    if (real.muteHeld) endHold();
    if (real.talking) await press("talk-up");
  }

  async function askLoop() {
    let failing = false;
    while (running) {
      try {
        const wait = selected ? Math.max(1000, Math.min(14000, Number(settings.wait) || 10000)) : 0;
        const answer = await phoenix.fetch(`${base()}${endpoint}/next?wait=${wait}&serial=1`, { headers: headers() });
        if (!running) break;
        if (answer.status === 409) {
          // Another client is selected on the Deck. Do not queue presses,
          // publish state or log repeated failures while it is selected.
          selected = false;
          await cancelHolds();
          await phoenix.sleep(Math.max(1000, Number(settings.retry) || 3000));
          continue;
        }
        if (!selected && (answer.status === 200 || answer.status === 204)) {
          selected = true;
          dirty = true;
          if (answer.status === 204) await post(endpoint + "/state", snapshot());
        }
        if (failing) { log.info("hc-deck: connected to the Stream Deck bridge"); failing = false; dirty = true; }
        if (answer.status === 200) {
          const job = answer.json();
          let outcome;
          try { outcome = await press(String(job.action), job.holdId); } catch (error) { outcome = { ok: false, error: String(error) }; }
          if (settings.verbose || outcome.note) log.info(`hc-deck: ${job.action} -> ${outcome.ok ? outcome.note || "ok" : outcome.error}`);
          const reply = await post(endpoint + "/result", { id: job.id, ok: !!outcome.ok, error: outcome.error || "", via: outcome.via || "", state: snapshot() });
          if (reply.status !== 200) await cancelHolds();
        } else if (answer.status !== 204) {
          throw new Error(`bridge answered ${answer.status}`);
        }
      } catch (error) {
        await cancelHolds();
        if (!failing) log.info(`hc-deck: Stream Deck bridge not reachable (${String(error && error.message ? error.message : error)}), retrying`);
        failing = true;
        await phoenix.sleep(Math.max(500, Number(settings.retry) || 3000));
      }
    }
  }

  async function pushLoop() {
    let last = "";
    let lastSent = 0;
    let screenTicks = 0;
    let retryAt = 0;
    while (running) {
      await phoenix.sleep(Math.max(100, Number(settings.push) || 250));
      if (running && releaseNeeded && !releasing && Date.now() >= retryAt) {
        retryAt = Date.now() + 500;
        await stopTalking();
      }
      if (!running || !selected) continue;
      // Screens have no gateway hook to stay fresh with, so re-read them
      // about every 20 ticks or a plugged or unplugged monitor only shows
      // on the next press.
      screenTicks += 1;
      if (screenTicks >= 20) { screenTicks = 0; await readScreens(); }
      syncLocal();
      lastSent += 1;
      if (!dirty && lastSent < 20) continue;
      const body = JSON.stringify(snapshot());
      if (body === last && lastSent < 20) { dirty = false; continue; }
      dirty = false;
      try {
        await post(endpoint + "/state", body);
        last = body;
        lastSent = 0;
      } catch { dirty = true; }
    }
  }

  /** Resolves to the promise's value, or to `fallback` once `ms` pass. */
  function within(promise, ms, fallback) {
    return Promise.race([promise, phoenix.sleep(ms).then(() => fallback)]);
  }

  // Discord can start before an account signs in. Its commands then fail or
  // never answer, so the bridge loops start first and the reads retry until
  // a signed-in client answers them.
  async function warmUp() {
    const limit = Math.max(500, Number(settings.startTimeout) || 4000);
    for (let round = 0; running; round += 1) {
      try {
        const user = await within(phoenix.discord.me(), limit, null);
        me = user && user.id ? String(user.id) : null;
      } catch { me = null; }
      let ready = false;
      try {
        const hello = await within(command("hello"), limit, null);
        if (hello) {
          const text = JSON.stringify(hello);
          const found = new Set((text.match(/"[a-z][a-z0-9_]{2,60}"/g) || []).map((s) => s.slice(1, -1)));
          if (found.has("toggle_self_mute")) names = found;
          ready = me != null;
          try { await post(endpoint + "/hello", text); } catch { /* bridge not up yet */ }
        }
      } catch (error) {
        if (round === 0) log.info(`hc-deck: command list not available (${String(error)}), trying every route`);
      }
      await within(readVoiceState(), limit, null);
      await within(readScreens(), limit, null);
      if (ready) return true;
      await phoenix.sleep(Math.max(500, Number(settings.retry) || 3000));
    }
    return false;
  }

  async function start() {
    pushLoop();
    askLoop();
    log.info(`hc-deck ${VERSION}: started`);
    if (await warmUp()) log.info("hc-deck: signed in, voice state and screens read");
  }

  start();
})();
