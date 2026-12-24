'use strict';
// The plugin's settings. Stream Deck keeps them as the plugin's global
// settings; the settings page edits them and its reset button puts these
// defaults back. A missing or broken value falls back to its default.

const DEFAULTS = Object.freeze({
  profile: 1,
  port: 47830,
  header: 'X-HaloCord-Deck: 1',
  jobTimeout: 4000,
  staleAfter: 20000,
  holdRepeat: 1000,
  redrawEvery: 1000,
  alertOnFail: true,
  offlineLabel: 'OFFLINE',
  naLabel: 'N/A',
  queueLimit: 16,
});

const LIMITS = {
  profile: [1, 4294967295],
  port: [1024, 65535],
  jobTimeout: [500, 30000],
  staleAfter: [3000, 120000],
  holdRepeat: [0, 10000],
  redrawEvery: [250, 10000],
  queueLimit: [1, 256],
};

/** Every setting, in the order the settings page shows them. */
const DESCRIBE = [
  ['profile', 'Client number', 'Use the number in HaloCord’s Clients panel. Main is 1. Enable Deck in that client. Release held keys before switching.'],
  ['port', 'Bridge port', 'Where this plugin listens for HaloCord on this computer. HaloCord\'s hc-deck plugin must use the same port.'],
  ['header', 'Bridge header', 'Header every request must carry, as Name: value. Must match the hc-deck plugin in HaloCord.'],
  ['jobTimeout', 'Key wait (ms)', 'How long a key press waits for HaloCord before the key shows an alert.'],
  ['staleAfter', 'Offline after (ms)', 'How long without word from HaloCord before the keys show OFFLINE.'],
  ['holdRepeat', 'Hold repeat (ms)', 'How often a held key repeats. Set to 0 to turn off repeats. Releasing Push to Mute keeps the mic muted.'],
  ['redrawEvery', 'Redraw check (ms)', 'How often the keys check whether HaloCord went away.'],
  ['alertOnFail', 'Alert on a failed press', 'Show Stream Deck\'s warning triangle when a press did not work.'],
  ['offlineLabel', 'Offline word', 'What a key says while HaloCord is closed or its plugin is off.'],
  ['naLabel', 'Not available word', 'What a key says when Discord Phoenix has no way to do it.'],
  ['queueLimit', 'Most waiting presses', 'Presses beyond this many, waiting for HaloCord, are dropped.'],
];

function clean(raw) {
  const out = { ...DEFAULTS };
  if (!raw || typeof raw !== 'object') return out;
  for (const name of Object.keys(DEFAULTS)) {
    const value = raw[name];
    if (name === 'profile') {
      // Only pre-profile releases omitted the key. An invalid selection
      // must never route a hardware press to another account.
      if (!Object.hasOwn(raw, name)) continue;
      const n = typeof value === 'string' && /^[1-9]\d{0,9}$/.test(value) ? Number(value) : value;
      out.profile = Number.isInteger(n) && n >= 1 && n <= LIMITS.profile[1] ? n : 0;
      continue;
    }
    if (value === undefined || value === null || value === '') continue;
    const fallback = DEFAULTS[name];
    if (typeof fallback === 'number') {
      const n = Math.round(Number(value));
      const [lo, hi] = LIMITS[name];
      if (Number.isInteger(n) && n >= lo && n <= hi) out[name] = n;
    } else if (typeof fallback === 'boolean') {
      if (typeof value === 'boolean') out[name] = value;
      else if (value === 'true' || value === 'false') out[name] = value === 'true';
    } else if (typeof value === 'string' && value.trim()) {
      out[name] = value.trim().slice(0, 64);
    }
  }
  if (!/^[A-Za-z0-9-]+\s*:\s*\S/.test(out.header)) out.header = DEFAULTS.header;
  return out;
}

/** "X-HaloCord-Deck: 1" -> ["x-halocord-deck", "1"] */
function splitHeader(header) {
  const at = header.indexOf(':');
  return [header.slice(0, at).trim().toLowerCase(), header.slice(at + 1).trim()];
}

module.exports = { DEFAULTS, LIMITS, DESCRIBE, clean, splitHeader };
