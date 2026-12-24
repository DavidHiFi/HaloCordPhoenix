// @description Shows the call ping underneath your name in the bottom left corner, and can hide the signal icon in the call panel.
// @version 1.2.0
// @author DavidHiFi
// @platform windows
// @permissions discord
"use strict";

// The reading underneath your name is drawn by the client's own user panel
// (it polls voice_state and lays the text under the account row), because
// rows patchView draws around PanelView land at that view's root, not under
// the name. What is left here is Discord's PingChip view: the signal icon
// beside "Voice Connected". It stays by default: the hide did not hold on
// every redraw, so the icon came and went. The switch below keeps the hide
// for anyone who wants it.
//
// Hiding a named Discord view (patchView) exists only on the JavaScript
// side, so this part stays a script plugin.

(() => {
  const settings = phoenix.settings.define({
    hideSignalIcon: {
      type: "switch",
      title: "Hide the signal icon in the call panel",
      description: "Hides the voice connection icon beside Voice Connected. The ping under your name shows either way.",
      default: false,
      onChange: () => apply(),
    },
  });

  const log = phoenix.log;
  let running = true;
  let hideChip = null;

  function stop() {
    if (hideChip) {
      hideChip();
      hideChip = null;
    }
  }

  function apply() {
    stop();
    if (!running || settings.hideSignalIcon !== true) return;
    try {
      hideChip = phoenix.ui.patchView("PingChip", { hidden: true });
    } catch (err) {
      log.info(`hc-ping-under-name: PingChip patch failed: ${err}`);
    }
  }

  phoenix.onUnload(() => {
    running = false;
    stop();
  });

  apply();
})();
