// Points Stream Deck keys from the retired HaloCord for Yapfast and Fake Voice
// plugins at HaloCord for Discord Phoenix, keeping each key's own pictures and titles.
// Stream Deck must be closed: it rewrites its profiles when it quits.
//
//   node repoint.js check          list what would change
//   node repoint.js apply          back up each page, then change it
//   node repoint.js undo <stamp>   put back the pages saved as manifest.json.bak-<stamp>
'use strict';

const fs = require('node:fs');
const path = require('node:path');

const ROOT = process.env.HC_DECK_PROFILES ||
  path.join(process.env.APPDATA || '', 'Elgato', 'StreamDeck', 'ProfilesV3');
const MANIFEST = require('./com.davidhifi.halocord.sdPlugin/manifest.json');
const PLUGIN = { Name: MANIFEST.Name, UUID: 'com.davidhifi.halocord', Version: MANIFEST.Version };
const NEW = new Map(MANIFEST.Actions.map((a) => [a.UUID.split('.').pop(), a]));
const OLD = ['com.davidhifi.yapfast.', 'com.davidhifi.fakevoice.'];

function stamp() {
  const d = new Date();
  const two = (n) => String(n).padStart(2, '0');
  return `${d.getFullYear()}${two(d.getMonth() + 1)}${two(d.getDate())}-${two(d.getHours())}${two(d.getMinutes())}`;
}

function target(action) {
  const uuid = action && action.UUID;
  if (typeof uuid !== 'string') return null;
  const prefix = OLD.find((p) => uuid.startsWith(p));
  return prefix ? NEW.get(uuid.slice(prefix.length)) || null : null;
}

function repoint(action, next) {
  const states = Array.isArray(action.States) ? action.States.slice() : [];
  while (states.length < next.States.length) states.push({});
  return {
    ...action,
    Name: next.Name,
    Plugin: PLUGIN,
    States: states.slice(0, next.States.length),
    State: Math.min(action.State || 0, next.States.length - 1),
    UUID: next.UUID,
  };
}

// Walks a page's keys, including the steps inside multi-actions.
function visit(actions, where, found) {
  for (const [spot, action] of Object.entries(actions || {})) {
    if (!action || typeof action !== 'object') continue;
    const next = target(action);
    if (next) found.push({ holder: actions, spot, action, next, where: `${where}${spot}` });
    (action.Actions || []).forEach((group, i) => {
      if (group && Array.isArray(group.Actions)) {
        group.Actions.forEach((a, j) => {
          const inner = target(a);
          if (inner) found.push({ holder: group.Actions, spot: j, action: a, next: inner, where: `${where}${spot}/step${i}.${j}` });
        });
      }
    });
  }
}

function pages(root) {
  const out = [];
  const walk = (dir) => {
    let entries;
    try { entries = fs.readdirSync(dir, { withFileTypes: true }); } catch { return; }
    for (const e of entries) {
      const full = path.join(dir, e.name);
      if (e.isDirectory()) walk(full);
      else if (e.name === 'manifest.json') out.push(full);
    }
  };
  walk(root);
  return out;
}

function read(file) {
  try {
    return JSON.parse(fs.readFileSync(file, 'utf8').replace(/^﻿/, ''));
  } catch {
    return null;
  }
}

function run(mode, root = ROOT, when = stamp(), print = console.log) {
  if (mode === 'undo') {
    let back = 0;
    for (const file of pages(root)) {
      const saved = `${file}.bak-${when}`;
      if (fs.existsSync(saved)) {
        fs.copyFileSync(saved, file);
        print(`put back ${path.relative(root, file)}`);
        back++;
      }
    }
    print(`${back} pages put back`);
    return { changed: back, stamp: when };
  }
  let changed = 0;
  for (const file of pages(root)) {
    const data = read(file);
    if (!data) continue;
    const found = [];
    (data.Controllers || []).forEach((c, i) => visit(c.Actions, `c${i}:`, found));
    if (!found.length) continue;
    const page = path.relative(root, path.dirname(file));
    for (const { holder, spot, action, next, where } of found) {
      print(`${page} ${where}: ${action.UUID} -> ${next.UUID}`);
      holder[spot] = repoint(action, next);
      changed++;
    }
    if (mode === 'apply') {
      fs.copyFileSync(file, `${file}.bak-${when}`);
      fs.writeFileSync(file, JSON.stringify(data), 'utf8');
    }
  }
  print(`${changed} keys ${mode === 'apply' ? 'changed' : 'to change'}${mode === 'apply' ? ` (backups end .bak-${when})` : ''}`);
  return { changed, stamp: when };
}

if (require.main === module) {
  const [mode = 'check', when] = process.argv.slice(2);
  if (!['check', 'apply', 'undo'].includes(mode) || (mode === 'undo' && !when)) {
    console.error('use: node repoint.js check | apply | undo <stamp>');
    process.exit(2);
  }
  run(mode, ROOT, when || stamp());
}

module.exports = { run, target, repoint };
