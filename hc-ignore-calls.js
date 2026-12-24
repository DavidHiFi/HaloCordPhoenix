// @description Stops calls from chosen people and group chats from ringing. The call still happens and you can join it from the chat. Only this device changes.
// @version 0.1.1
// @author DavidHiFi
// @permissions gateway

// Ported from Vencord's IgnoreCalls. Vencord added an Ignore button to the
// incoming call popup and a list of people whose calls never ring. Phoenix gives
// plugins no button on that popup, so people and chats are added from their right
// click menu, from a call message's menu, or by id in the settings. A call from
// one of them arrives with nobody marked as rung, so Phoenix shows no popup and
// plays no ring. Nothing is sent to Discord: the caller still sees it ringing.

(() => {
  "use strict";

  const STORE_KEY = "ignored";
  const ID = /\d{15,21}/g;

  const settings = phoenix.settings.define({
    enabled: { type: "switch", title: "Ignore calls", description: "Turn off to let every call ring again without losing the list.", default: true },
    everyone: { type: "switch", title: "Ignore every call", description: "No call rings at all, whoever it is from.", default: false },
    groups: { type: "switch", title: "Ignore group calls", description: "Calls in group chats never ring. Calls in one to one chats still follow the list.", default: false },
    permanentlyIgnoredUsers: {
      type: "text",
      title: "Permanently ignored ids",
      description: "Person or chat ids, one per line or separated by spaces. Added to the list the menus keep.",
      default: "",
      multiline: true,
    },
    menuRows: { type: "switch", title: "Rows on right click menus", description: "Temporarily Ignore Calls and Permanently Ignore Calls rows on people and group chats.", default: true, onChange: () => addRows() },
    messageRow: { type: "switch", title: "Row on call messages", description: "A row on the menu of a call message in a chat that ignores or stops ignoring that chat.", default: true, onChange: () => addRows() },
    toast: { type: "switch", title: "Say when a call is ignored", description: "Show a short note when a call stops ringing because of this plugin.", default: false },
    clear: {
      type: "button",
      title: "Clear the menu list",
      description: "Forget every person and chat added from a menu. Ids typed above stay.",
      onPress: () => {
        phoenix.storage.set(STORE_KEY, []);
        phoenix.ui.toast("Ignore Calls: list cleared");
      },
    },
  });

  function stored() {
    const list = phoenix.storage.get(STORE_KEY);
    return Array.isArray(list) ? list.filter((id) => typeof id === "string") : [];
  }

  function typed() {
    return String(settings.permanentlyIgnoredUsers || "").match(ID) || [];
  }

  function ignoredSet() {
    return new Set([...stored(), ...typed()]);
  }

  /// Ignored until Discord restarts, like Vencord's "Temporarily Ignore Calls".
  const temporary = new Set();

  function isIgnored(id) {
    return !!id && ignoredSet().has(String(id));
  }

  function toggleTemporary(id, name) {
    if (!id) return;
    id = String(id);
    if (temporary.delete(id)) {
      phoenix.ui.toast(`Ignore Calls: calls from ${name} ring again`);
    } else {
      temporary.add(id);
      phoenix.ui.toast(`Ignore Calls: calls from ${name} won't ring until Discord restarts`);
    }
  }

  function toggle(id, name) {
    if (!id) return;
    id = String(id);
    const list = stored();
    const at = list.indexOf(id);
    if (at >= 0) {
      list.splice(at, 1);
      phoenix.storage.set(STORE_KEY, list);
      phoenix.ui.toast(typed().includes(id) ? `Ignore Calls: ${name} is still in the typed ids` : `Ignore Calls: calls from ${name} ring again`);
    } else {
      list.push(id);
      phoenix.storage.set(STORE_KEY, list);
      phoenix.ui.toast(`Ignore Calls: calls from ${name} won't ring`);
    }
  }

  /// Whether a call payload comes from an ignored person or chat.
  function shouldIgnore(call) {
    if (!settings.enabled || !call || typeof call !== "object") return false;
    if (!Array.isArray(call.ringing) || call.ringing.length === 0) return false;
    if (settings.everyone) return true;
    const ignored = ignoredSet();
    for (const id of temporary) ignored.add(id);
    if (call.channel_id && ignored.has(String(call.channel_id))) return true;
    const states = Array.isArray(call.voice_states) ? call.voice_states : [];
    const inCall = states.map((s) => s && s.user_id).filter(Boolean).map(String);
    if (settings.groups && inCall.length + call.ringing.length > 2) return true;
    return inCall.some((id) => ignored.has(id));
  }

  function silence(call) {
    if (!shouldIgnore(call)) return undefined;
    if (settings.toast) phoenix.ui.toast("Ignore Calls: a call was kept from ringing");
    return { ...call, ringing: [] };
  }

  const removers = [];

  function addRows() {
    while (removers.length) {
      const remove = removers.pop();
      if (typeof remove === "function") remove();
    }
    const menu = phoenix.ui.addMenuAction;
    if (settings.menuRows && typeof menu === "function") {
      for (const target of ["user", "channel"]) {
        const idOf = (ctx) => (target === "user" ? ctx.userId || ctx.id : ctx.channelId || ctx.id);
        const name = target === "user" ? "this person" : "this chat";
        const temp = (ctx) => temporary.has(String(idOf(ctx)));
        removers.push(menu({ target, label: "Temporarily Ignore Calls", visible: (ctx) => !!idOf(ctx) && !temp(ctx), onPress: (ctx) => toggleTemporary(idOf(ctx), name) }));
        removers.push(menu({ target, label: "Stop Temporarily Ignoring Calls", visible: (ctx) => !!idOf(ctx) && temp(ctx), onPress: (ctx) => toggleTemporary(idOf(ctx), name) }));
        removers.push(menu({ target, label: "Permanently Ignore Calls", visible: (ctx) => !!idOf(ctx) && !isIgnored(idOf(ctx)), onPress: (ctx) => toggle(idOf(ctx), name) }));
        removers.push(menu({ target, label: "Stop Permanently Ignoring Calls", visible: (ctx) => isIgnored(idOf(ctx)), onPress: (ctx) => toggle(idOf(ctx), name) }));
      }
    }
    if (settings.messageRow) {
      removers.push(
        phoenix.ui.addMessageAction({
          label: "Ignore Calls Here",
          visible: (ctx) => !!(ctx.message && ctx.message.call) && !isIgnored(ctx.channelId),
          onPress: (ctx) => toggle(ctx.channelId, "this chat"),
        }),
      );
      removers.push(
        phoenix.ui.addMessageAction({
          label: "Stop Ignoring Calls Here",
          visible: (ctx) => !!(ctx.message && ctx.message.call) && isIgnored(ctx.channelId),
          onPress: (ctx) => toggle(ctx.channelId, "this chat"),
        }),
      );
    }
  }

  addRows();

  let hooked = 0;
  for (const event of ["callCreate", "callUpdate"]) {
    const sig = phoenix.gateway[event];
    if (!sig) continue;
    phoenix.hook(sig, { before: silence });
    hooked++;
  }
  if (!hooked) phoenix.ui.toast("Ignore Calls: this Discord build has no call events for plugins");
})();
