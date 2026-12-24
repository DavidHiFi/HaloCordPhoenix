// @description Reveal spoilers from the message menu, with optional click shortcuts and automatic reveal. Only this device changes.
// @version 0.3.2
// @author DavidHiFi
// @permissions gateway messages discord

// Ported from Vencord's RevealAllSpoilers.

(() => {
  "use strict";

  /// Discord's attachment flag for a spoiler.
  const SPOILER_FLAG = 8;
  const SPOILER_TEXT = /\|\|([\s\S]+?)\|\|/g;

  const settings = phoenix.settings.define({
    label: {
      type: "text",
      title: "Menu row name",
      description: "What the row on the message menu says.",
      default: "Reveal Spoilers",
      onChange: () => addRow(),
    },
    attachments: { type: "switch", title: "Reveal images and files too", description: "Also uncover attachments marked as spoilers, not just spoiler text.", default: true },
    revealNew: {
      type: "switch",
      title: "Reveal all spoilers automatically",
      description: "Reveal spoilers as chat messages load, arrive or are edited. Reopen a chat that is already on screen.",
      default: false,
    },
    ctrlClickSpoiler: {
      type: "switch",
      title: "Ctrl-click a spoiler to reveal more",
      description: "Works on spoilers drawn by supported message add-ons. Hold Shift too to reveal spoilers in the chat.",
      default: true,
      onChange: () => syncCtrlClick(),
    },
    ctrlClickRow: {
      type: "switch",
      title: "Ctrl-click anywhere on a message with spoilers",
      description: "Works on desktop message rows. Hold Shift too to reveal spoilers in the chat.",
      default: false,
      onChange: () => syncCtrlClick(),
    },
    doubleClick: {
      type: "switch",
      title: "Double-click a message to reveal spoilers",
      description: "Reveal spoilers in the message you double-click on desktop.",
      default: false,
      onChange: () => syncDoubleClick(),
    },
  });

  function hasSpoilerText(content) {
    return typeof content === "string" && /\|\|[\s\S]+?\|\|/.test(content);
  }

  function isSpoilerAttachment(attachment) {
    if (!attachment) return false;
    const name = typeof attachment.filename === "string" ? attachment.filename : "";
    return name.startsWith("SPOILER_") || ((attachment.flags | 0) & SPOILER_FLAG) !== 0;
  }

  function hasSpoiler(message) {
    if (!message) return false;
    if (hasSpoilerText(message.content)) return true;
    return !!settings.attachments && Array.isArray(message.attachments) && message.attachments.some(isSpoilerAttachment);
  }

  function uncoverAttachment(attachment) {
    if (!isSpoilerAttachment(attachment)) return attachment;
    const copy = { ...attachment };
    if (typeof copy.filename === "string" && copy.filename.startsWith("SPOILER_")) copy.filename = copy.filename.slice("SPOILER_".length);
    if (typeof copy.flags === "number") copy.flags &= ~SPOILER_FLAG;
    copy.spoiler = false;
    return copy;
  }

  /// Send only changed fields so a stale cached message cannot overwrite other fields.
  function revealPatch(message) {
    if (!hasSpoiler(message)) return undefined;
    const patch = { id: message.id, channel_id: message.channel_id };
    if (hasSpoilerText(message.content)) patch.content = message.content.replace(SPOILER_TEXT, "$1");
    if (settings.attachments && Array.isArray(message.attachments) && message.attachments.some(isSpoilerAttachment)) {
      patch.attachments = message.attachments.map(uncoverAttachment);
    }
    return patch;
  }

  function uncover(message) {
    const patch = revealPatch(message);
    return patch && { ...message, ...patch };
  }

  /// How many of a chat's newest messages the whole-chat row goes through.
  const CHAT_MESSAGES = 500;

  let removeRow = null;
  let removeDoubleClick = null;
  let removeSpoilerCtrlClick = null;
  let removeRowCtrlClick = null;

  function revealMessage(message) {
    const shown = revealPatch(message);
    if (!shown) return false;
    if (phoenix.messages.updateLocal(shown)) return true;
    phoenix.ui.toast("Reveal All Spoilers: this Discord build cannot redraw messages");
    return false;
  }

  function handleCtrlClick(ctx) {
    if (!hasSpoiler(ctx.message)) return false;
    if (!ctx.shiftKey) return revealMessage(ctx.message);
    const channel = channelFor(ctx);
    if (!channel || !phoenix.stores) return false;
    void revealChat(channel);
    return true;
  }

  function syncCtrlClick() {
    if (typeof phoenix.ui.onEvent !== "function") return;
    if (settings.ctrlClickSpoiler && !removeSpoilerCtrlClick) {
      removeSpoilerCtrlClick = phoenix.ui.onEvent("spoilerCtrlClick", handleCtrlClick);
    } else if (!settings.ctrlClickSpoiler && removeSpoilerCtrlClick) {
      removeSpoilerCtrlClick();
      removeSpoilerCtrlClick = null;
    }
    if (settings.ctrlClickRow && !removeRowCtrlClick) {
      removeRowCtrlClick = phoenix.ui.onEvent("rowCtrlClick", handleCtrlClick);
    } else if (!settings.ctrlClickRow && removeRowCtrlClick) {
      removeRowCtrlClick();
      removeRowCtrlClick = null;
    }
  }

  function syncDoubleClick() {
    if (settings.doubleClick && typeof phoenix.ui.onEvent === "function") {
      if (!removeDoubleClick) {
        removeDoubleClick = phoenix.ui.onEvent("rowDoubleTap", (ctx) => revealMessage(ctx.message));
      }
    } else if (removeDoubleClick) {
      removeDoubleClick();
      removeDoubleClick = null;
    }
  }

  function channelFor(ctx) {
    return ctx.channelId || ctx.message?.channel_id;
  }

  const revealing = new Set();

  async function revealChat(channelId) {
    if (!channelId || !phoenix.stores || revealing.has(channelId)) return;
    revealing.add(channelId);
    try {
      await revealCached(channelId);
    } finally {
      revealing.delete(channelId);
    }
  }

  async function revealCached(channelId) {
    const start = String(channelId).padStart(20, "0");
    let rows = [];
    try {
      rows = await phoenix.stores.sql(
        // Bound the read before filtering. Plain messages never enter the script engine.
        `select v from (
           select cast(v as text) as v from messages where k >= ? and k < ? order by k desc limit ${CHAT_MESSAGES}
         ) where case when json_valid(v) then
           instr(json_extract(v, '$.content'), '||') > 0 or json_array_length(v, '$.attachments') > 0
         end`,
        `${start}:`,
        `${start};`,
      );
    } catch {
      phoenix.ui.toast("Reveal All Spoilers: could not read this chat's messages");
      return;
    }
    let shown = 0;
    let failed = 0;
    for (const row of rows || []) {
      let message;
      try {
        const cached = JSON.parse(row.v);
        if (cached?.channel_id !== channelId || cached.deleted || typeof cached.id !== "string") continue;
        message = revealPatch(cached);
      } catch {
        continue;
      }
      if (!message) continue;
      if (phoenix.messages.updateLocal(message)) shown++;
      else failed++;
    }
    if (failed && !shown) {
      phoenix.ui.toast("Reveal All Spoilers: this Discord build cannot redraw messages");
      return;
    }
    if (failed) {
      phoenix.ui.toast(`Revealed spoilers in ${shown} messages. Could not redraw ${failed}.`);
      return;
    }
    phoenix.ui.toast(shown ? `Revealed spoilers in ${shown} message${shown === 1 ? "" : "s"}` : "Reveal All Spoilers: no spoilers found in this chat");
  }

  function addRow() {
    if (removeRow) removeRow();
    const label = String(settings.label || "").trim() || "Reveal Spoilers";
    removeRow = phoenix.ui.addMessageAction({
      label,
      visible: (ctx) => hasSpoiler(ctx.message),
      onPress: (ctx) => revealMessage(ctx.message),
    });
  }

  addRow();
  syncDoubleClick();
  syncCtrlClick();
  phoenix.ui.addMessageAction({
    label: "Reveal Spoilers in Chat",
    visible: (ctx) => !!phoenix.stores && !!channelFor(ctx),
    onPress: (ctx) => revealChat(channelFor(ctx)),
  });

  /// Older messages are uncovered as Discord loads them.
  phoenix.discord.onResponse({ method: "GET", pathPrefix: "/channels/", pathSuffix: "/messages" }, (res) => {
    if (!settings.revealNew || res.status !== 200 || !/^\/channels\/\d+\/messages(?:\?|$)/.test(res.path)) return undefined;
    const list = res.json();
    if (!Array.isArray(list) || !list.some(hasSpoiler)) return undefined;
    return { body: JSON.stringify(list.map((message) => uncover(message) || message)) };
  });

  for (const event of [phoenix.gateway.messageCreate, phoenix.gateway.messageUpdate]) {
    if (event) {
      phoenix.hook(event, {
        before: (message) => (settings.revealNew ? uncover(message) : undefined),
      });
    }
  }
})();
