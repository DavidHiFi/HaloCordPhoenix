// @description Hides chosen games, streams, music and other activities from your status. Only what others see changes.
// @version 0.1.1
// @author DavidHiFi
// @platform windows
// @permissions hooks

// Ported from Vencord's IgnoreActivities. Phoenix has no Registered Games
// page for plugins to add toggles to, so the activities to hide are listed by
// app id or name in the settings. Each presence Discord sends (gateway op 3)
// has the hidden ones taken out. A change shows the next time Discord sends
// your presence, such as when a game starts or stops or your status changes.

(() => {
  const TYPES = { 0: "ignorePlaying", 1: "ignoreStreaming", 2: "ignoreListening", 3: "ignoreWatching", 5: "ignoreCompeting" };

  const settings = phoenix.settings.define({
    listMode: {
      type: "select",
      title: "List mode",
      description: "Hide only the listed activities, or keep the listed ones even when their kind is hidden below.",
      options: [
        { value: "whitelist", label: "Keep the listed ones" },
        { value: "blacklist", label: "Hide the listed ones" },
      ],
      default: "blacklist",
    },
    idsList: { type: "text", title: "Activities", description: "App ids or names, separated by commas. Names match without caring about capitals.", default: "" },
    ignorePlaying: { type: "switch", title: "Hide all games", description: "Playing activities, usually games and Rich Presence.", default: false },
    ignoreStreaming: { type: "switch", title: "Hide all streams", description: "Streaming activities.", default: false },
    ignoreListening: { type: "switch", title: "Hide all music", description: "Listening activities, usually Spotify.", default: false },
    ignoreWatching: { type: "switch", title: "Hide all watching", description: "Watching activities.", default: false },
    ignoreCompeting: { type: "switch", title: "Hide all competing", description: "Competing activities.", default: false },
    log: { type: "switch", title: "Log what is hidden", description: "Write each hidden activity's name to the HaloCord console.", default: false },
    about: { type: "notice", title: "When it applies", description: "Your custom status is never touched. A change shows the next time Discord sends your presence." },
  });

  function listed() {
    return String(settings.idsList || "")
      .split(",")
      .map((item) => item.trim().toLowerCase())
      .filter(Boolean);
  }

  function hidden(activity, list) {
    if (!activity || activity.type === 4) return false;
    const id = activity.application_id == null ? "" : String(activity.application_id);
    const name = typeof activity.name === "string" ? activity.name.toLowerCase() : "";
    const onList = list.some((item) => item === id || item === name);
    if (onList) return settings.listMode === "blacklist";
    const flag = TYPES[activity.type];
    return flag ? !!settings[flag] : false;
  }

  phoenix.gateway.onSend(3, (d) => {
    if (!d || !Array.isArray(d.activities) || d.activities.length === 0) return undefined;
    const list = listed();
    const kept = d.activities.filter((activity) => !hidden(activity, list));
    if (kept.length === d.activities.length) return undefined;
    if (settings.log) {
      const gone = d.activities.filter((activity) => !kept.includes(activity)).map((activity) => activity.name);
      phoenix.log.info(`hid ${gone.join(", ")}`);
    }
    return Object.assign({}, d, { activities: kept });
  });
})();
