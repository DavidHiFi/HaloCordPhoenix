// @description Shows how a message will look before you send it: press the eye in the message box, then send, and it appears only to you. Also /preview.
// @version 0.1.0
// @author DavidHiFi
// @permissions messages

// Ported from Vencord's PreviewMessage. Vencord's eye button read the message
// box and showed the draft as a local message. Phoenix gives plugins no way to
// read the box while you type, so the eye turns on preview mode instead: the
// next message you send is shown here, only to you, and is not sent. /preview
// does the same for the text after it. Nothing reaches Discord either way.

(() => {
  "use strict";

  const EYE =
    '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path fill="#000" d="M12,9A3,3 0 0,0 9,12A3,3 0 0,0 12,15A3,3 0 0,0 15,12A3,3 0 0,0 12,9M12,17A5,5 0 0,1 7,12A5,5 0 0,1 12,7A5,5 0 0,1 17,12A5,5 0 0,1 12,17M12,4.5C7,4.5 2.73,7.61 1,12C2.73,16.39 7,19.5 12,19.5C17,19.5 21.27,16.39 23,12C21.27,7.61 17,4.5 12,4.5Z"/></svg>';
  /// Blurple, the tint while preview mode is on.
  const ON_TINT = 0xff5865f2;

  const settings = phoenix.settings.define({
    button: {
      type: "switch",
      title: "Eye button in the message box",
      description: "Shows the button that turns preview mode on and off. /preview works either way.",
      default: true,
      onChange: () => setButton(),
    },
    once: {
      type: "switch",
      title: "Preview one message at a time",
      description: "Turn preview mode off after one preview, so the next send goes to Discord. Off keeps previewing until you press the eye again.",
      default: true,
    },
    author: {
      type: "text",
      title: "Shown as",
      description: "The name the preview is shown under.",
      default: "Preview, only you can see this",
    },
    command: {
      type: "switch",
      title: "/preview command",
      description: "Adds /preview, which shows the text after it the same way.",
      default: true,
      onChange: () => setCommand(),
    },
  });

  let previewing = false;
  let removeButton = null;
  let removeCommand = null;

  function show(channelId, text) {
    if (!channelId) {
      phoenix.ui.toast("Preview Message: open a chat first");
      return;
    }
    if (!String(text || "").trim()) {
      phoenix.ui.toast("Preview Message: there is nothing to preview");
      return;
    }
    const author = String(settings.author || "").trim() || "Preview, only you can see this";
    try {
      phoenix.messages.addLocal(channelId, text, { author });
    } catch (err) {
      phoenix.ui.toast(`Preview Message: ${err && err.message ? err.message : err}`);
    }
  }

  function setMode(on) {
    previewing = on;
    if (removeButton) removeButton.update({ tint: on ? ON_TINT : null, label: on ? "Preview mode is on" : "Preview message" });
  }

  function setButton() {
    if (removeButton) removeButton();
    removeButton = null;
    if (!settings.button) {
      previewing = false;
      return;
    }
    removeButton = phoenix.ui.addComposerButton({
      icon: EYE,
      label: "Preview message",
      onPress: () => {
        setMode(!previewing);
        phoenix.ui.toast(previewing ? "Preview Message: your next message is shown only to you" : "Preview Message: messages send normally again");
      },
    });
    setMode(previewing);
  }

  function setCommand() {
    if (removeCommand) removeCommand();
    removeCommand = null;
    if (!settings.command) return;
    removeCommand = phoenix.commands.register({
      name: "preview",
      description: "Show a message only to you, to see how it looks",
      options: [{ name: "message", description: "What to preview", type: "text", required: true }],
      execute: (args, ctx) => {
        const text = ctx.options && typeof ctx.options.message === "string" ? ctx.options.message : args;
        show(ctx.channelId, text);
      },
    });
  }

  phoenix.messages.onSend((text, ctx) => {
    if (!previewing) return undefined;
    show(ctx.channelId, text);
    if (settings.once) setMode(false);
    return false;
  });

  setButton();
  setCommand();
})();
