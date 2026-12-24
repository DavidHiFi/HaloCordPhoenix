'use strict';
// Every key the plugin offers: what a press asks HaloCord for, which entry of
// HaloCord's support list says whether Discord Phoenix can do it, and how the
// key looks for a given state.
//
// Keys marked `picture` keep the owner's own two pictures from the profile:
// the plugin only flips their state, and draws over them only while HaloCord
// is away or the key cannot work.

const SIDES = ['LEFT', 'MAIN', 'RIGHT', 'TOP'];

/** In a call, everything else off: what the manifest's pictures show. */
const RESTING = {
  ok: true, inCall: true, ready: true, mute: false, deafen: false, camera: false, canFilm: true,
  sharing: false, canShare: true, pttMode: false, talking: false, muteHeld: false,
  fakeEnabled: false, fakeMute: false, fakeDeafen: false, fakeCamera: false,
  fakeStream: false, fakeGame: false, fakeCutmic: false,
  screens: [1, 2, 3, 4].map((slot) => ({ slot, present: true, active: false })),
};

const callTone = (s) => (s.inCall ? 'rest' : 'dim');

function screenKey(slot) {
  return {
    id: `screen${slot}`,
    name: `Screen ${slot} (${SIDES[slot - 1][0]}${SIDES[slot - 1].slice(1).toLowerCase()})`,
    tooltip: 'Share this screen in the call. Press another screen key to jump to it, or this one again to stop.',
    press: `screen-${slot}`,
    support: 'share',
    look(s) {
      const screen = (s.screens || []).find((each) => each.slot === slot) || { present: false };
      const base = { glyph: 'screen', digit: String(slot) };
      if (!screen.present) return { ...base, label: 'NONE', tone: 'faint', state: 0 };
      if (screen.active) return { ...base, label: 'LIVE', tone: 'live', ring: 'live', state: 1 };
      return { ...base, label: SIDES[slot - 1], tone: callTone(s), state: 0 };
    },
    on: { inCall: true, sharing: true, screens: RESTING.screens.map((each) => ({ ...each, active: each.slot === slot })) },
  };
}

/** A fake voice switch drawn like the owner's own Mocha pictures. */
function fakeKey(id, kind, name, tooltip, glyph, label, picture) {
  const field = `fake${kind[0].toUpperCase()}${kind.slice(1)}`;
  return {
    id, name, tooltip, press: `fake-${kind}`, picture,
    support: kind === 'enabled' ? null : `fake-${kind}`,
    look: (s) => (s[field]
      ? { glyph, label, tone: 'live', ring: 'live', state: 1 }
      : { glyph, label, tone: 'rest', state: 0 }),
    on: { [field]: true },
  };
}

const ACTIONS = [
  {
    id: 'mute', name: 'Mute', tooltip: 'Mute or unmute your microphone', press: 'mute', support: 'mute',
    look: (s) => (s.mute
      ? { glyph: 'micOff', label: 'MUTED', tone: 'red', ring: 'red', state: 1 }
      : { glyph: 'mic', label: 'MIC', state: 0 }),
    on: { mute: true },
  },
  {
    id: 'deafen', name: 'Deafen', tooltip: 'Deafen or undeafen', press: 'deafen', support: 'deafen',
    look: (s) => (s.deafen
      ? { glyph: 'headphonesOff', label: 'DEAF', tone: 'red', ring: 'red', state: 1 }
      : { glyph: 'headphones', label: 'SOUND', state: 0 }),
    on: { deafen: true },
  },
  {
    id: 'camera', name: 'Camera', tooltip: 'Turn your camera on or off in the call', press: 'camera', support: 'camera',
    look: (s) => (s.camera
      ? { glyph: 'camera', label: 'CAMERA', tone: 'live', ring: 'live', state: 1 }
      : { glyph: 'cameraOff', label: 'CAMERA', tone: s.inCall && s.canFilm ? 'rest' : 'dim', state: 0 }),
    on: { camera: true },
  },
  {
    id: 'share', name: 'Share Screen', tooltip: 'Share your main screen, or stop sharing', press: 'share', support: 'share',
    look: (s) => (s.sharing
      ? { glyph: 'share', label: 'LIVE', tone: 'live', ring: 'live', state: 1 }
      : { glyph: 'share', label: 'SHARE', tone: s.inCall && s.canShare ? 'rest' : 'dim', state: 0 }),
    on: { sharing: true },
  },
  {
    id: 'voicemode', name: 'Voice Mode', tooltip: 'Switch between voice activity and push to talk', press: 'voice-mode', support: 'voice-mode',
    look: (s) => (s.pttMode
      ? { glyph: 'voicePush', label: 'PUSH', tone: 'live', ring: 'live', state: 1 }
      : { glyph: 'voiceOpen', label: 'VOICE', state: 0 }),
    on: { pttMode: true },
  },
  {
    id: 'talk', name: 'Push to Talk', tooltip: 'Hold to talk', hold: 'talk', support: 'talk',
    look: (s) => (s.talking
      ? { glyph: 'mic', label: 'TALKING', tone: 'live', ring: 'live', state: 1 }
      : { glyph: 'mic', label: 'TALK', tone: callTone(s), state: 0 }),
    on: { talking: true },
  },
  {
    id: 'mutehold', name: 'Push to Mute', tooltip: 'Mute your mic. Release keeps it muted. Use Mute to unmute.', hold: 'mute-hold', support: 'mutehold',
    look: (s) => (s.mute
      ? { glyph: 'micOff', label: 'MUTED', tone: 'red', ring: 'red', state: 1 }
      : { glyph: 'micOff', label: 'MUTE', tone: callTone(s), state: 0 }),
    on: { mute: true },
  },
  {
    id: 'leave', name: 'Leave Call', tooltip: 'Leave the voice call', press: 'leave', support: 'leave',
    look: (s) => (s.inCall
      ? { glyph: 'leave', label: 'LEAVE', tone: 'red', state: 1 }
      : { glyph: 'leave', label: 'NO CALL', tone: 'dim', state: 0 }),
    off: { inCall: false },
  },
  screenKey(1),
  screenKey(2),
  screenKey(3),
  screenKey(4),
  {
    id: 'fakemute', name: 'Fake Mute', tooltip: 'Look muted to others while you still talk', press: 'fake-mute', support: 'fake-mute',
    look: (s) => (s.fakeMute
      ? { glyph: 'micOff', label: 'FAKE ON', tone: 'live', ring: 'live', state: 1 }
      : { glyph: 'micOff', label: 'FAKE', state: 0 }),
    on: { fakeMute: true },
  },
  {
    id: 'fakedeafen', name: 'Fake Deafen', tooltip: 'Look deafened to others while you still hear', press: 'fake-deafen', support: 'fake-deafen',
    look: (s) => (s.fakeDeafen
      ? { glyph: 'headphonesOff', label: 'FAKE ON', tone: 'live', ring: 'live', state: 1 }
      : { glyph: 'headphonesOff', label: 'FAKE', state: 0 }),
    on: { fakeDeafen: true },
  },
  fakeKey('fakeenabled', 'enabled', 'Fake Voice', 'Turn Deck’s own fake indicators on or off', 'power', 'FAKE VOICE', true),
  fakeKey('fakecamera', 'camera', 'Fake Camera', 'Look like your camera is on to others', 'camera', 'FAKE CAM', true),
  fakeKey('fakestream', 'stream', 'Fake Stream', 'Look like you are streaming. Discord Phoenix has no way to do this yet', 'share', 'FAKE LIVE', true),
  fakeKey('fakegame', 'game', 'Fake Game', 'Show a game you are not playing. The game name is a setting in HaloCord', 'gamepad', 'FAKE GAME', true),
  fakeKey('fakecutmic', 'cutmic', 'Cut Mic', 'Mute your real mic. Disarm Cut Mic before unmuting in Discord.', 'micOff', 'CUT MIC', true),
];

/** A key while HaloCord can't be reached: its resting glyph and a yellow dashed ring. */
function offline(action, word) {
  const look = action.look({ ...RESTING, ...(action.off || {}) });
  return { glyph: look.glyph, digit: look.digit, label: word, tone: 'notice', ring: 'notice', state: 0 };
}

/** A key Discord Phoenix gives no way to do: faint, dashed, and says so. */
function unavailable(action, word) {
  const look = action.look({ ...RESTING, ...(action.off || {}) });
  return { glyph: look.glyph, digit: look.digit, label: word, tone: 'faint', ring: 'na', state: 0 };
}

/** The two pictures the manifest lists for a key: state 0, then state 1. */
function manifestLooks(action) {
  const first = action.look({ ...RESTING, ...(action.off || {}) });
  const second = action.look({ ...RESTING, ...(action.on || {}) });
  return [first, second];
}

module.exports = { ACTIONS, RESTING, offline, unavailable, manifestLooks };
