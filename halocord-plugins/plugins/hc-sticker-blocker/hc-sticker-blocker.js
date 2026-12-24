// @description Hides stickers you block, on this device only. Block or unblock a sticker from the message menu.
// @version 0.1.0
// @author DavidHiFi
// @permissions gateway messages discord

// Ported from Equicord's StickerBlocker. Equicord swapped a blocked sticker for a cat gif, a
// line naming it and an Unblock button. Phoenix gives plugins no way to draw in place of a
// sticker, so a blocked sticker is taken out of the message on this device, and a line under the
// message says it was blocked. Block and Unblock are rows on the message menu. Nothing is sent
// to Discord.

(() => {
  "use strict";

  /// Discord's sticker format for Lottie stickers, which Equicord could not block either.
  const LOTTIE = 3;
  /// How many messages with a hidden sticker are remembered, so they can be shown again.
  const REMEMBERED = 1000;

  const settings = phoenix.settings.define({
    showPlaceholder: {
      type: "switch",
      title: "Show a placeholder",
      description: "Show a line where a blocked sticker was.",
      default: true,
      onChange: () => redraw(),
    },
    placeholder: {
      type: "text",
      title: "Placeholder text",
      description: "What the placeholder line says.",
      default: "Blocked sticker",
      onChange: () => redraw(),
    },
    showMessage: {
      type: "switch",
      title: "Show the sticker's id and name",
      description: "Add a line naming the blocked sticker and its id.",
      default: false,
      onChange: () => redraw(),
    },
    showButton: {
      type: "switch",
      title: "Show an Unblock row",
      description: "Add an Unblock row to the menu of a message whose sticker was hidden.",
      default: true,
    },
    blockLabel: {
      type: "text",
      title: "Block row name",
      description: "What the row that blocks a sticker says.",
      default: "Block Sticker",
      onChange: () => addRows(),
    },
    unblockLabel: {
      type: "text",
      title: "Unblock row name",
      description: "What the row that unblocks a sticker says.",
      default: "Unblock Sticker",
      onChange: () => addRows(),
    },
    clear: {
      type: "button",
      title: "Unblock every sticker",
      description: "Empty the block list. Messages already open show their stickers after the channel reloads.",
      onPress: () => {
        phoenix.storage.set("blocked", []);
        redraw();
        phoenix.ui.toast("Sticker Blocker: every sticker is unblocked");
      },
    },
  });

  /// The block list, as `{ id, name }` pairs.
  function blockedList() {
    const list = phoenix.storage.get("blocked");
    if (!Array.isArray(list)) return [];
    return list.filter((s) => s && typeof s.id === "string");
  }

  function isBlocked(id) {
    return blockedList().some((s) => s.id === id);
  }

  function setBlocked(sticker, blocked) {
    const rest = blockedList().filter((s) => s.id !== sticker.id);
    if (blocked) rest.push({ id: sticker.id, name: String(sticker.name || "") });
    phoenix.storage.set("blocked", rest);
  }

  /// Messages with a hidden sticker: id to `{ channelId, items }`, the stickers it had.
  const hidden = new Map();

  function remember(message, items) {
    hidden.delete(message.id);
    hidden.set(message.id, { channelId: message.channel_id, items });
    while (hidden.size > REMEMBERED) hidden.delete(hidden.keys().next().value);
  }

  function blockable(sticker) {
    return !!sticker && typeof sticker.id === "string" && sticker.format_type !== LOTTIE;
  }

  /// The message without its blocked stickers, or nothing when it had none.
  function strip(message) {
    if (!message || typeof message !== "object") return undefined;
    let copy;
    const items = message.sticker_items;
    if (Array.isArray(items) && items.length) {
      const keep = items.filter((s) => !blockable(s) || !isBlocked(s.id));
      if (keep.length !== items.length) {
        remember(message, items);
        copy = { ...message, sticker_items: keep };
        if (Array.isArray(copy.stickers)) copy.stickers = copy.stickers.filter((s) => !s || !isBlocked(s.id));
      }
    }
    const replied = message.referenced_message ? strip(message.referenced_message) : undefined;
    if (replied) {
      copy = copy || { ...message };
      copy.referenced_message = replied;
    }
    return copy;
  }

  /// The stickers of a hidden message that are still blocked.
  function hiddenStickers(messageId) {
    const entry = hidden.get(messageId);
    if (!entry) return [];
    return entry.items.filter((s) => blockable(s) && isBlocked(s.id));
  }

  /// The stickers a message shows that can be blocked.
  function shownStickers(message) {
    const items = message && message.sticker_items;
    return Array.isArray(items) ? items.filter((s) => blockable(s) && !isBlocked(s.id)) : [];
  }

  function placeholderText(messageId) {
    const stickers = hiddenStickers(messageId);
    if (!stickers.length) return null;
    const lines = [];
    if (settings.showPlaceholder) lines.push(String(settings.placeholder || "").trim() || "Blocked sticker");
    if (settings.showMessage) {
      for (const s of stickers) lines.push(`Blocked Sticker. ID: ${s.id}, NAME: ${s.name}`);
    }
    return lines.length ? lines.join("\n") : null;
  }

  const accessory = phoenix.ui.addMessageAccessory({
    render: (ctx) => placeholderText(ctx.messageId),
  });

  function redraw(messageId) {
    if (accessory && accessory.update) accessory.update(messageId);
  }

  function block(ctx, sticker) {
    setBlocked(sticker, true);
    const shown = strip(ctx.message);
    if (shown && !phoenix.messages.updateLocal(shown)) {
      phoenix.ui.toast("Sticker Blocker: blocked, and hidden once the channel reloads");
    }
    redraw(ctx.messageId);
  }

  function unblock(ctx, sticker) {
    setBlocked(sticker, false);
    const entry = hidden.get(ctx.messageId);
    if (entry) {
      const items = entry.items.filter((s) => !blockable(s) || !isBlocked(s.id));
      phoenix.messages.updateLocal({ id: ctx.messageId, channel_id: entry.channelId, sticker_items: items });
      if (!hiddenStickers(ctx.messageId).length) hidden.delete(ctx.messageId);
    }
    redraw(ctx.messageId);
  }

  let removers = [];

  function addRows() {
    for (const remove of removers) remove();
    removers = [];
    const blockLabel = String(settings.blockLabel || "").trim() || "Block Sticker";
    const unblockLabel = String(settings.unblockLabel || "").trim() || "Unblock Sticker";
    // A row's children are fixed when it is added, so each row offers the first sticker, and
    // a message with several stickers gets one row per sticker through `visible`.
    for (let i = 0; i < 3; i++) {
      removers.push(phoenix.ui.addMessageAction({
        label: i === 0 ? blockLabel : `${blockLabel} ${i + 1}`,
        visible: (ctx) => shownStickers(ctx.message).length > i,
        onPress: (ctx) => {
          const sticker = shownStickers(ctx.message)[i];
          if (sticker) block(ctx, sticker);
        },
      }));
      removers.push(phoenix.ui.addMessageAction({
        label: i === 0 ? unblockLabel : `${unblockLabel} ${i + 1}`,
        visible: (ctx) => !!settings.showButton && hiddenStickers(ctx.messageId).length > i,
        onPress: (ctx) => {
          const sticker = hiddenStickers(ctx.messageId)[i];
          if (sticker) unblock(ctx, sticker);
        },
      }));
    }
  }

  addRows();

  for (const name of ["messageCreate", "messageUpdate"]) {
    const sig = phoenix.gateway[name];
    if (sig) phoenix.hook(sig, { before: (message) => strip(message) });
  }

  /// Message history, so stickers in older messages stay hidden too.
  phoenix.discord.onResponse({ method: "GET", pathSuffix: "/messages" }, (res) => {
    const list = res.json();
    if (!Array.isArray(list)) return undefined;
    let changed = false;
    const out = list.map((m) => {
      const shown = strip(m);
      if (shown) changed = true;
      return shown || m;
    });
    return changed ? { body: out } : undefined;
  });

  phoenix.onUnload(() => {
    for (const remove of removers) remove();
    removers = [];
    hidden.clear();
  });
})();
