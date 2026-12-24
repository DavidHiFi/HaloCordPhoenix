'use strict';

const test = require('node:test');
const assert = require('node:assert');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { run } = require('../repoint.js');

function page(root, actions) {
  const dir = path.join(root, 'A.sdProfile', 'Profiles', 'P1');
  fs.mkdirSync(dir, { recursive: true });
  const file = path.join(dir, 'manifest.json');
  fs.writeFileSync(file, '﻿' + JSON.stringify({ Controllers: [{ Actions: actions }], Name: 'Main' }), 'utf8');
  return file;
}

test('repoint keeps pictures and titles, backs up, and undoes', () => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'hcdeck-repoint-'));
  const pictures = [{ Image: 'Images/A.png', Title: 'FAKE' }, { Image: 'Images/B.png' }];
  const file = page(root, {
    '0,0': { UUID: 'com.davidhifi.fakevoice.fakecamera', State: 1, States: pictures, Settings: { x: 1 }, ActionID: 'id1' },
    '1,0': { UUID: 'com.davidhifi.yapfast.mute', State: 0, States: [{}] },
    '2,0': { UUID: 'com.elgato.discord.notifications', States: [{}] },
    '3,0': { UUID: 'com.davidhifi.yapfast.gone', States: [{}] },
    '4,0': {
      UUID: 'com.elgato.streamdeck.multiactions', States: [{}],
      Actions: [{ Actions: [{ UUID: 'com.davidhifi.yapfast.deafen', States: [{}, {}] }] }],
    },
  });
  const before = fs.readFileSync(file, 'utf8');
  const lines = [];

  assert.strictEqual(run('check', root, 'T1', (l) => lines.push(l)).changed, 3);
  assert.strictEqual(fs.readFileSync(file, 'utf8'), before, 'check must not write');

  assert.strictEqual(run('apply', root, 'T1', () => {}).changed, 3);
  assert.strictEqual(fs.readFileSync(`${file}.bak-T1`, 'utf8'), before);
  const keys = JSON.parse(fs.readFileSync(file, 'utf8')).Controllers[0].Actions;
  assert.strictEqual(keys['0,0'].UUID, 'com.davidhifi.halocord.fakecamera');
  assert.deepStrictEqual(keys['0,0'].States, pictures);
  assert.strictEqual(keys['0,0'].State, 1);
  assert.strictEqual(keys['0,0'].ActionID, 'id1');
  assert.deepStrictEqual(keys['0,0'].Settings, { x: 1 });
  assert.strictEqual(keys['0,0'].Plugin.UUID, 'com.davidhifi.halocord');
  assert.strictEqual(keys['1,0'].States.length, 2);
  assert.strictEqual(keys['2,0'].UUID, 'com.elgato.discord.notifications');
  assert.strictEqual(keys['3,0'].UUID, 'com.davidhifi.yapfast.gone', 'no matching key: left alone');
  assert.strictEqual(keys['4,0'].Actions[0].Actions[0].UUID, 'com.davidhifi.halocord.deafen');

  assert.strictEqual(run('check', root, 'T2', () => {}).changed, 0, 'second run finds nothing');
  assert.strictEqual(run('undo', root, 'T1', () => {}).changed, 1);
  assert.strictEqual(fs.readFileSync(file, 'utf8'), before);
  fs.rmSync(root, { recursive: true, force: true });
});
