"use strict";
// A stand-in `phoenix` for running a script plugin under node, recording every registration.
// Run the tests with `node --test tests/script-plugins/`.
const fs = require("fs");

function load(file, opts = {}) {
  const rec = {
    actions: [], accessories: [], headers: [], members: [], hooks: {}, responses: [], requests: [],
    updates: [], toasts: [], unload: [], stored: new Map(), values: {}, specs: {}, sql: opts.sql || (async () => []),
    removed: 0, redraws: [],
  };
  const remover = (list, item) => {
    const r = () => { const i = list.indexOf(item); if (i >= 0) list.splice(i, 1); rec.removed++; };
    r.update = (id) => rec.redraws.push(id);
    return r;
  };
  const sigs = new Proxy({}, { get: (_, k) => (typeof k === "string" ? { name: k } : undefined) });
  const phoenix = {
    gateway: sigs,
    hook: (sig, h) => { (rec.hooks[sig.name] ||= []).push(h); },
    on: (sig, fn) => { (rec.hooks[sig.name] ||= []).push({ after: fn }); },
    settings: {
      define(schema) {
        rec.specs = schema;
        for (const [k, v] of Object.entries(schema)) if ("default" in v) rec.values[k] = v.default;
        return new Proxy({}, { get: (_, k) => rec.values[k], set: (_, k, v) => { rec.values[k] = v; return true; } });
      },
    },
    storage: {
      get: (k) => (rec.stored.has(k) ? JSON.parse(rec.stored.get(k)) : undefined),
      set: (k, v) => rec.stored.set(k, JSON.stringify(v)),
      delete: (k) => rec.stored.delete(k),
      keys: () => [...rec.stored.keys()],
    },
    stores: { sql: (...a) => rec.sql(...a) },
    ui: {
      addMessageAction: (o) => { rec.actions.push(o); return remover(rec.actions, o); },
      addMessageAccessory: (o) => { rec.accessories.push(o); return remover(rec.accessories, o); },
      addMessageHeaderDecoration: (o) => { rec.headers.push(o); return remover(rec.headers, o); },
      addMemberDecoration: (o) => { rec.members.push(o); return remover(rec.members, o); },
      toast: (t) => rec.toasts.push(t),
    },
    messages: { updateLocal: (m) => { rec.updates.push(m); return opts.updateLocal ?? true; } },
    discord: {
      onResponse: (f, h) => { const o = { f, h }; rec.responses.push(o); return remover(rec.responses, o); },
      onRequest: (f, h) => { const o = { f, h }; rec.requests.push(o); return remover(rec.requests, o); },
    },
    onUnload: (fn) => rec.unload.push(fn),
    sleep: async () => {},
    fetch: opts.fetch || (async () => ({ ok: false, status: 503, json: () => null, text: () => "" })),
  };
  globalThis.phoenix = phoenix;
  new Function(fs.readFileSync(file, "utf8"))();
  return rec;
}

/// Runs every `before` hook for `name`, as the client would, and returns the payload it handles.
function fire(rec, name, payload) {
  for (const h of rec.hooks[name] || []) {
    if (h.before) { const r = h.before(payload); if (r === false) return false; if (r !== undefined) payload = r; }
  }
  for (const h of rec.hooks[name] || []) if (h.after) h.after(payload);
  return payload;
}

function respond(rec, method, path, body) {
  for (const { f, h } of rec.responses) {
    if (f.method && f.method.toUpperCase() !== method) continue;
    if (f.pathSuffix && !path.endsWith(f.pathSuffix)) continue;
    if (f.pathPrefix && !path.startsWith(f.pathPrefix)) continue;
    if (f.pathIncludes && !path.includes(f.pathIncludes)) continue;
    const text = typeof body === "string" ? body : JSON.stringify(body);
    const r = h({ method, path, status: 200, body: text, json: () => JSON.parse(text) });
    if (r && r.body !== undefined) body = typeof r.body === "string" ? JSON.parse(r.body) : r.body;
  }
  return body;
}

module.exports = { load, fire, respond };
