'use strict';
// Writes the Stream Deck plugin's manifest and its default key pictures from
// code/actions.js and code/icons.js, so what Stream Deck shows before the
// plugin starts matches what it draws. Run: node streamdeck/build.js

const fs = require('node:fs');
const path = require('node:path');

const root = path.join(__dirname, 'com.davidhifi.halocord.sdPlugin');
const { ACTIONS, manifestLooks } = require(path.join(root, 'code', 'actions.js'));
const { key, listIcon } = require(path.join(root, 'code', 'icons.js'));

const VERSION = '1.1.0.0';
const UUID = 'com.davidhifi.halocord';

function write(relative, text) {
  const file = path.join(root, relative);
  fs.mkdirSync(path.dirname(file), { recursive: true });
  fs.writeFileSync(file, text, 'utf8');
}

const actions = ACTIONS.map((action) => {
  const looks = manifestLooks(action);
  write(`imgs/actions/${action.id}.svg`, listIcon(looks[0].glyph, looks[0].digit));
  looks.forEach((look, state) => write(`imgs/keys/${action.id}-${state}.svg`, key(look)));
  return {
    Name: action.name,
    UUID: `${UUID}.${action.id}`,
    Icon: `imgs/actions/${action.id}`,
    Tooltip: action.tooltip,
    Controllers: ['Keypad'],
    DisableAutomaticStates: true,
    UserTitleEnabled: false,
    SupportedInMultiActions: !action.hold,
    States: looks.map((_, state) => ({ Image: `imgs/keys/${action.id}-${state}`, ShowTitle: false })),
  };
});

write('imgs/category.svg', listIcon('voiceOpen'));
write('imgs/plugin.svg', key({ glyph: 'voiceOpen', tone: 'live', ring: 'live' }));

const manifest = {
  $schema: 'https://schemas.elgato.com/streamdeck/plugins/manifest.json',
  SDKVersion: 2,
  UUID,
  Author: 'DavidHiFi',
  Name: 'HaloCord for Discord Phoenix',
  Description: 'Mute, deafen, camera, screen share with one key per screen, push to talk, leave, and the fake voice switches for Discord Phoenix. Needs the hc-deck plugin in HaloCord.',
  Version: VERSION,
  Icon: 'imgs/plugin',
  URL: 'https://github.com/DavidHiFi/HaloCordPhoenix',
  CodePath: 'code/plugin.js',
  PropertyInspectorPath: 'pi/settings.html',
  Nodejs: { Version: '24', Debug: 'disabled' },
  Category: 'HaloCord',
  CategoryIcon: 'imgs/category',
  OS: [{ Platform: 'windows', MinimumVersion: '10' }],
  Software: { MinimumVersion: '6.5' },
  Actions: actions,
};
write('manifest.json', `${JSON.stringify(manifest, null, 2)}\n`);
console.log(`wrote ${actions.length} actions`);
