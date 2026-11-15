import { MalformedOperation, inputJSON } from "./agent-keys.mjs";

import { createHash } from "node:crypto";

import { readFileSync, statSync } from "node:fs";

import { resolve } from "node:path";

import { decodePng, shrink } from "./png.mjs";

/** Film's bounds (LLP 1012.001.000 D2): a drive's pictures, not a recording, decoded in memory at once. */
export const FILM_FRAMES = 240, FILM_PIXELS = 64e6;

export const WORLD_LIMIT = 256 * 1024 * 1024;

export function worldFile(path) {
  if (statSync(path).size > WORLD_LIMIT) throw new Error('world carrier exceeds 256 MiB limit; inspect `state world:*` and reduce saved entities before `screenshot checkpoint.world world save`');
  const bytes = readFileSync(path);
  if (bytes.length > WORLD_LIMIT) throw new Error('world carrier exceeds 256 MiB limit; inspect `state world:*` and reduce saved entities before `screenshot checkpoint.world world save`');
  return bytes;
}

/** A capture's pixels, decoded once, at the drive's `--scale`: shrunk by area from the capture's own pixels a point, never enlarged. */
export function scaledScreenshot(r, scale, host) {
  const png = decodePng(readFileSync(r.screenshot)), drawn = r.scale ?? png.width / r.w, said = Math.round(drawn * 100) / 100;
  if (scale === undefined) return { image: png, shrunk: false };
  if (!Number.isFinite(drawn)) throw new Error(`--scale: the ${host} capture did not say its size in points`);
  if (scale > drawn + 1e-3) throw new Error(`--scale ${scale}: this ${host} capture is ${said} pixel${said === 1 ? '' : 's'} a point; a screenshot is never enlarged`);
  if (drawn - scale <= 1e-3) return { image: png, shrunk: false };
  return { image: shrink(png, Math.max(1, Math.round(png.width * scale / drawn)), Math.max(1, Math.round(png.height * scale / drawn))), shrunk: true };
}

const sourceLocation = value => value && typeof value.file === 'string' && value.file.length > 0
  && ['line', 'col', 'end_col'].every(key => Number.isSafeInteger(value[key]) && value[key] > 0)
  && value.end_col >= value.col && typeof value.component === 'string';

/** @ref LLP 1035.005 D3 / 1035.002 D6 — only the driver reads source maps.
 * The locator discovers candidates; the node's same-reply digest decides whether
 * one is compatible. Identical plans can have different formatting/ranges, so
 * compatibility does not establish the original authored source revision. */
export function sourceMapReader(locator) {
  const maps = new Map(), limit = 64 * 1024 * 1024;
  const hash = bytes => createHash('sha256').update(bytes).digest('hex');
  const digest = value => typeof value === 'string' && /^[a-f0-9]{64}$/.test(value);
  let lastCard = null, problem = 'no development source map';
  const remote = typeof locator === 'string' && /^https?:\/\//i.test(locator);
  async function fetchBytes(url, maximum = limit) {
    const response = await fetch(url, { signal: AbortSignal.timeout(3000), redirect: 'error', cache: 'no-store' });
    if (!response.ok) throw Error(`source map HTTP ${response.status}`);
    if (Number(response.headers.get('content-length')) > maximum) { await response.body?.cancel(); throw Error('source map exceeds size budget'); }
    const reader = response.body.getReader(), parts = [];
    let length = 0;
    try {
      for (;;) {
        const {done, value} = await reader.read();
        if (done) break;
        length += value.length;
        if (length > maximum) throw Error('source map exceeds size budget');
        parts.push(value);
      }
    } finally { await reader.cancel(); }
    return Buffer.concat(parts, length);
  }
  const at = value => ({file: value.file, line: value.line, col: value.col, end_col: value.end_col, component: value.component});
  return {
    /** The map read for a plan digest, if any (LLP 1142 D2: `trace --out` writes it). */
    get(digest) { return maps.get(digest); },
    /** A map a trace carries (LLP 1079 D5): found by its own digest, as a refreshed one is. */
    add(map) { if (digest(map?.digest) && Array.isArray(map.nodes)) maps.set(map.digest, map); },
    async refresh() {
      if (!locator) return false;
      try {
        let bytes, key = null, expected = null;
        if (remote) {
          const envelopeURL = new URL(new URL(locator).pathname.endsWith('/exact.json') ? locator : '/exact.json', locator);
          const envelope = JSON.parse((await fetchBytes(envelopeURL, 1024 * 1024)).toString('utf8'));
          const card = envelope.dev?.sourceMap;
          if (!card) throw Error('no development source map');
          if (!digest(card.sha256) || !Number.isSafeInteger(card.bytes) || card.bytes < 0 || card.bytes > limit
            || typeof card.url !== 'string' || !digest(envelope.plan?.sha256)) throw Error('invalid source map card');
          const url = new URL(card.url, envelopeURL);
          if (url.origin !== envelopeURL.origin) throw Error('source map URL must use the development origin');
          key = `${url.href}:${card.sha256}:${card.bytes}:${envelope.plan.sha256}`;
          if (key === lastCard) return true;
          bytes = await fetchBytes(url, card.bytes);
          if (bytes.length !== card.bytes || hash(bytes) !== card.sha256) throw Error('source map card mismatch');
          expected = envelope.plan.sha256;
        } else {
          const path = `${resolve(locator)}.map.json`;
          if (statSync(path).size > limit) throw Error('source map exceeds size budget');
          bytes = readFileSync(path);
          if (bytes.length > limit) throw Error('source map exceeds size budget');
          key = hash(bytes);
          if (key === lastCard) return true;
        }
        const map = JSON.parse(bytes.toString('utf8'));
        if (!digest(map.digest) || !Array.isArray(map.nodes) || (expected && map.digest !== expected)) throw Error('invalid or mismatched source map');
        maps.delete(map.digest); maps.set(map.digest, map);
        while (maps.size > 4) maps.delete(maps.keys().next().value);
        lastCard = key; problem = 'source map does not match the running plan';
      } catch (error) { problem = error.code === 'ENOENT' ? 'no development source map' : error.message; lastCard = null; }
      return maps.size > 0;
    },
    attach(node) {
      const origin = o => typeof o === 'string' && /^(own|tag|class:.+)$/.test(o);
      delete node.bare_reason;
      for (const style of Object.values(node.style ?? {})) { delete style.origin; delete style.state; delete style.at; }
      const map = digest(node.planDigest) ? maps.get(node.planDigest) : null;
      const entry = Number.isSafeInteger(node.site) && node.site >= 0 ? map?.nodes[node.site] : null;
      if (!entry || !sourceLocation(entry) || !Array.isArray(entry.chain) || !entry.chain.every(sourceLocation)
        || !Array.isArray(entry.bindings) || !entry.bindings.every(b => b && typeof b.row === 'string'
          // A base origin, absent where only a state part writes the row; each part's own.
          && (b.origin === undefined || origin(b.origin)) && (b.states === undefined || Array.isArray(b.states) && b.states.every(p => p && typeof p.state === 'string' && origin(p.origin))))) {
        node.sourceMap = {status: 'unavailable', reason: map ? 'invalid source location' : problem};
        return;
      }
      node.sourceMap = {status: 'compatible', digest: map.digest, ...at(entry), chain: entry.chain.map(at)};
      // @ref LLP 1104 D2 — the first reason belongs only to this compatible plan site.
      if (typeof entry.bare_reason === 'string' && entry.bare_reason.length > 0 && entry.bare_reason.length <= 1024) node.bare_reason = entry.bare_reason;
      for (const b of entry.bindings) {
        const style = node.style?.[b.row];
        if (!style || !['authored', 'dynamic'].includes(style.source)) continue;
        // A row's base origin; a press row has none, and is its `:active` part's, written in its part (LLP 1121 D8).
        const part = b.origin === undefined ? b.states?.find(p => p.state === 'active') : null;
        if (b.origin === undefined && !part) continue;
        style.origin = part ? part.origin : b.origin;
        if (part) style.state = part.state;
        // (Its place where it has one: a conditional class's part has none.)
        const written = part?.at;
        const placed = written && typeof written.file === 'string' && ['line', 'col', 'end_col'].every(k => Number.isSafeInteger(written[k]));
        if (placed) style.at = {file: written.file, line: written.line, col: written.col, end_col: written.end_col};
      }
    },
  };
}

/** Several locators as one reader: the first map whose digest is the node's plan's answers; otherwise the last reason. */
export function sourceMapReaders(locators) {
  const readers = locators.length ? locators.map(sourceMapReader) : [sourceMapReader(null)];
  return {
    add(map) { readers[0].add(map); },
    get(digest) { for (const r of readers) { const map = r.get(digest); if (map) return map; } return null; },
    async refresh() { return (await Promise.all(readers.map(r => r.refresh()))).some(Boolean); },
    attach(node) { for (const r of readers) { r.attach(node); if (node.sourceMap?.status === 'compatible') return; } },
  };
}

/** Resource declarations are joined only to the digest in this same state reply. */
export function identifyResources(reply, maps) {
  const digest = reply.planDigest, map = maps?.get(digest);
  for (const [name, row] of Object.entries(reply.resourceStatus ?? {})) {
    const at = map?.resources?.[name.replace(/\[\d+\]$/, '')];
    const valid = sourceLocation(at);
    row.declaration = valid
      ? {status:'compatible', digest, file:at.file, line:at.line, col:at.col, end_col:at.end_col, component:at.component}
      : {status:'unavailable', reason:map ? 'no resource declaration in this map' : 'no compatible development source map'};
  }
  return reply;
}

/** LLP 1104 D2 / 1035.002 D3: list reasons only when geometry and tree
 * describe the same settlement; a target read already owns its identity. */
export function identifyLayoutNodes(layout, tree, maps) {
  const same = layout.epoch === tree.epoch && layout.incarnation === tree.incarnation;
  const by = new Map(tree.nodes.map(n => [n.id, n]));
  for (const node of layout.nodes) {
    const record = by.get(node.id);
    if (!record) continue;
    node.type = record.type;
    if (record.props.testId) node.testId = record.props.testId;
    if (maps && same) { node.site = record.site; node.planDigest = tree.planDigest; maps.attach(node); }
  }
}

/** A targeted reply owns its identity. A concurrently fetched tree may already
 * describe a replacement plan with reused view IDs and cannot relabel it. */
/** `layout`'s CLI arguments (LLP 1012 §7; LLP 1080.001 D1, D2): `layout
 * [<target>]`, `layout <target> at <x> <y>`, `layout <target> native
 * [<depth>]`, `layout agree [<limit>]` — the keyword wins over a testId of
 * that name, which a numeric id still reaches. Returns `layout`'s arguments. */
export function layoutArgs(args) {
  const count = (word) => { const n = Number(word); if (!Number.isInteger(n)) throw new MalformedOperation(`layout: ${word} is not an integer`); return n; };
  if (args[0] === 'agree') return [undefined, undefined, { agree: true, ...(args[1] != null ? { limit: count(args[1]) } : {}) }];
  if (args[1] === 'native') return [args[0], undefined, { native: args[2] != null ? { depth: count(args[2]) } : {} }];
  if (args[1] === 'at') return [args[0], [Number(args[2]), Number(args[3])]];
  return [args[0]];
}

export function identifyInspectedNode(reply, target) {
  const node = reply.node;
  if (!node) return;
  const testId = node.props?.testId;
  if (typeof target !== 'number' && !/^\d+$/.test(String(target)) && testId !== target) {
    throw Error(`layout: target ${target} changed during inspection; retry`);
  }
  if (testId != null) node.testId = testId;
  const box = reply.nodes?.find(value => value.id === node.id);
  if (box) { box.type = node.type; if (testId != null) box.testId = testId; }
}

const size = (n) => (n < 1024 ? `${n} B` : `${(n / 1024).toFixed(1)} KB`);

/** The counters a `perf` site row may carry, in the order they print (LLP 1079 D1). */
const COUNTERS = ['instances', 'created', 'retired', 'evaluated', 'unchanged', 'authored', 'inherited', 'moved', 'rowConstructed', 'rowRebound', 'rowRetired'];

/** `perf [<target>] [during "<op>" …]` and `perf frames [live <ms>] [late <n>]`
 * (LLP 1079 D2, D4). `during` reads, drives each quoted op through `step`, reads
 * again, and subtracts: the delta belongs to the driver, a read changes nothing.
 * `live <ms>` lends the page's clock to the wall for that long and measures the
 * frames it presents . */
/** `tap <node>/<part>` (LLP 1075.003.000.001 §3.5): a control a hatch drew, by the id `tree` lists under its node. Reached
 *  only as real platform input at its place: the host aims (the part live, in its window, not covered), the driver delivers a
 *  pointer event there (a touch on iOS under `--touch platform`), and the host says where it landed, against the aim's token.
 *  `unsupported` where no real carrier exists; never a fallback, never an activation by name. Null when `target` names no part. */
export async function partTap({ s, host, touch }, target, opts = {}) {
  const cut = typeof target === 'string' ? target.lastIndexOf('/') : -1;
  if (cut <= 0 || cut === target.length - 1) return null;
  const of = target.slice(0, cut), name = target.slice(cut + 1);
  let node;
  try { node = await s.target(of); } catch { return null; }
  if (!['web', 'macos', 'ios'].includes(host) || (host === 'ios' && touch === 'agent')) {
    return { tapped: node.id, part: name, delivery: 'unsupported', reason: host === 'ios' ? 'a part takes a real touch: open the simulator with --touch platform' : `the ${host} host has no real pointer carrier for a part` };
  }
  const aim = await s.op({ op: 'tap', id: node.id, part: name, aim: true });
  if (aim.error) throw new Error(aim.error);
  // One real click at the aimed point (`clicks 1 at x y`, the mouse form that takes a point on any node); a touch on iOS.
  await s.tap(of, { ...opts, ...(host === 'ios' ? {} : { clicks: 1 }), at: aim.aimed.at });
  const landed = await s.op({ op: 'tap', id: node.id, part: name, landed: aim.aimed.token });
  if (landed.error) throw new Error(landed.error);
  return { ...landed, target, at: aim.aimed.at };
}

/** Where each app session's scroll track was last read to (`perf frames track`), per driver and session label (a
 *  driver can switch `s.session`), so consecutive reads don't repeat rows; cleared when a start succeeds (a new or
 *  replacing track counts from row 0) and at stop or a track's end. */
const trackCursorMaps = new WeakMap();

const trackCursors = {
  map: s => { let m = trackCursorMaps.get(s); if (!m) trackCursorMaps.set(s, m = new Map()); return m; },
  get: s => trackCursors.map(s).get(s.session ?? ''),
  set: (s, cursor) => trackCursors.map(s).set(s.session ?? '', cursor),
  delete: s => trackCursors.map(s).delete(s.session ?? ''),
};

/** Every unread page of a scroll track (`perf frames track read`), joined: its rows, the rows the ring overwrote first
 *  (`dropped`), and the cursor to read on from (kept for the session). A track no longer leased when a later page is
 *  asked answers its `no-track` refusal, with the rows read before it as `rowsBeforeEnd`, never a page saying more. */
export async function readTrack(s, cursor = trackCursors.get(s)) {
  let out = null;
  for (let i = 0; i < 1000; i++) {
    const page = await s.op({ op: 'perf', frames: true, track: 'read', ...(cursor !== undefined ? { cursor } : {}) });
    if (page.error || page.track === false) {
      trackCursors.delete(s);
      return out ? { ...page, rowsBeforeEnd: out.rows, droppedBeforeEnd: out.dropped } : page;
    }
    out = out ? { ...page, rows: out.rows.concat(page.rows), dropped: out.dropped + page.dropped } : page;
    cursor = page.cursor;
    trackCursors.set(s, cursor);
    if (!page.more) break;
  }
  return out;
}

export async function perfOp(s, args, line, step) {
  if (args[0] === 'frames') {
    if (args[1] === 'health') {
      const source = ['app', 'scroll', 'window'].includes(args[2]) ? args[2] : undefined;
      const end = source ? 3 : 2;
      if (args.length !== end && args[end] !== 'during') throw new MalformedOperation('perf frames health [app|scroll|window] [during "<op>" …]');
      const read = cursor => s.op({ op: 'perf', frames: true, health: true, ...(source ? { source } : {}), ...(cursor ? { cursor } : {}) });
      let before;
      try { before = await read(); }
      catch (e) {
        if (args[end] !== 'during' || e.reply?.error !== 'native-scroll-unobserved') { throw e; }
        before = e.reply;
      }
      if (args.length === end || (before.error && before.error !== 'native-scroll-unobserved')) return before;
      const operations = [...line.matchAll(/"((?:[^"\\]|\\.)*)"/g)].map(match => inputJSON(`"${match[1]}"`));
      if (!operations.length) throw new MalformedOperation('perf frames health during requires quoted operations');
      for (const operation of operations) {
        const result = await step(operation), reply = Array.isArray(result) ? result[1] : result;
        if (reply?.error) throw new Error(reply.error);
      }
      return read(before.cursor);
    }
    if (args[1] === 'report') {
      if (args.length > 3 || (args[2] !== undefined && !['app', 'scroll', 'window'].includes(args[2]))) throw new MalformedOperation('perf frames report [app|scroll|window]');
      return s.op({ op: 'perf', frames: true, report: true, ...(args[2] ? { source: args[2] } : {}) });
    }
    if (args[1] === 'track') {
      // `perf frames track start <node> [ms] | read | stop` (exact.frame-health.track/1): one node's scroller, each
      // committed offset, in a bounded ring under a lease. A read gathers every page; stop reads the rest, then releases.
      const action = args[2], durationMs = args[4] === undefined ? 30000 : Number(args[4]);
      if (action === 'start') {
        if (args.length < 4 || args.length > 5 || !Number.isInteger(durationMs) || durationMs < 1 || durationMs > 120000) throw new MalformedOperation('perf frames track start <node> [1–120000 ms] | read | stop');
        // A view id goes straight to the host: the start is a bounded frame read and drains nothing, so it can start or
        // replace a track mid-glide. A testId is resolved first with one `tree`, which lands slices in flight: resolve
        // it before the glide (or pass the id `tree` lists).
        const id = /^\d+$/.test(args[3]) ? Number(args[3]) : (await s.target(args[3])).id;
        const started = await s.op({ op: 'perf', frames: true, track: 'start', node: id, durationMs });
        if (started.track === true) trackCursors.delete(s);
        return started;
      }
      if (!['read', 'stop'].includes(action) || args.length !== 3) throw new MalformedOperation('perf frames track start <node> [1–120000 ms] | read | stop');
      const read = await readTrack(s);
      if (action === 'read' || read.track === false || read.error) return read;
      // Rows can land between the last read and the stop. The stop freezes the track (no more feeds) and answers its
      // first page; the rest is read to the end, and the read that answers `more: false` releases the ring.
      const tail = await s.op({ op: 'perf', frames: true, track: 'stop', cursor: read.cursor });
      if (tail.error || tail.track === false) { trackCursors.delete(s); return { ...tail, rowsBeforeEnd: read.rows, droppedBeforeEnd: read.dropped }; }
      trackCursors.set(s, tail.cursor);
      const rest = tail.more ? await readTrack(s, tail.cursor) : { rows: [], dropped: 0, more: false };
      trackCursors.delete(s);
      if (rest.error || rest.track === false) return { ...rest, rowsBeforeEnd: read.rows.concat(tail.rows ?? [], rest.rowsBeforeEnd ?? []), droppedBeforeEnd: read.dropped + (tail.dropped ?? 0) + (rest.droppedBeforeEnd ?? 0) };
      return { ...tail, ...(tail.more ? { cursor: rest.cursor } : {}), stopped: true, rows: read.rows.concat(tail.rows ?? [], rest.rows ?? []),
        dropped: read.dropped + (tail.dropped ?? 0) + (rest.dropped ?? 0), more: rest.more === true };
    }
    if (args[1] === 'capture') {
      const action = args[2], durationMs = args[3] === undefined ? 60000 : Number(args[3]);
      if (!['start', 'stop', 'clear'].includes(action) || args.length > 4 ||
          (action !== 'start' && args.length !== 3) || !Number.isInteger(durationMs) || durationMs < 1 || durationMs > 120000) {
        throw new MalformedOperation('perf frames capture start [1–120000 ms] | stop | clear');
      }
      const reply = await s.op({ op: 'perf', frames: true, capture: action, ...(action === 'start' ? { durationMs } : {}) });
      // Android's lease lends the display the clock; once it is returned, the driver's goes on from where it stands.
      if (s.host === 'android' && Number.isFinite(reply.clock)) s.now = reply.clock;
      return reply;
    }
    const at = word => { const i = args.indexOf(word); return i < 0 ? undefined : Number(args[i + 1]); };
    const live = at('live'), late = at('late');
    if (live !== undefined && !(Number.isInteger(live) && live > 0 && live <= 120000)) throw new MalformedOperation('perf frames live <ms>: a whole number of milliseconds, 1–120000');
    if (live !== undefined && ['ios', 'host-ios', 'macos', 'host'].includes(s.host)) {
      if (live > 30000 || late !== undefined || args.length !== 3 || args[1] !== 'live') throw new MalformedOperation('perf frames live <1–30000 ms> on Apple; use report for hitch detail');
      const before = await s.op({ op: 'perf', frames: true, health: true });
      if (before.error || !before.available) return before;
      if (before.capture?.agentLeaseRemainingMs > 0) throw new MalformedOperation('a live frame capture is already active; read health or stop that capture first');
      const capture = await s.op({ op: 'perf', frames: true, capture: 'start', durationMs: live + 5000 });
      if (!capture.capture) return capture;
      try {
        await new Promise(resolve => setTimeout(resolve, live));
        return await s.op({ op: 'perf', frames: true, health: true, cursor: before.cursor });
      } finally { await s.op({ op: 'perf', frames: true, capture: 'stop' }); }
    }
    if (live !== undefined && s.host === 'android') {
      // Android's capture lease lends the display the clock (LLP 1079.000 §7.1), so the window's frames are real ones:
      // the baseline is read once it is lent, and the lease ends with the window, giving the driver its clock back.
      if (live > 30000 || late !== undefined || args.length !== 3 || args[1] !== 'live') throw new MalformedOperation('perf frames live <1–30000 ms> on Android; use report for hitch detail');
      const capture = await s.op({ op: 'perf', frames: true, capture: 'start', durationMs: live + 5000 });
      if (!capture.capture) return capture;
      try {
        // Both sources over the same window: Exact's turns, and the window's frames beside them.
        const read = (source, cursor) => s.op({ op: 'perf', frames: true, health: true, source, ...(cursor ? { cursor } : {}) });
        const before = await read('app'), window = await read('window');
        if (before.error || !before.available) return before;
        await new Promise(resolve => setTimeout(resolve, live));
        const after = await read('app', before.cursor);
        return window.cursor ? { ...after, windowFrames: await read('window', window.cursor) } : after;
      } finally {
        const stopped = await s.op({ op: 'perf', frames: true, capture: 'stop' });
        if (Number.isFinite(stopped.clock)) s.now = stopped.clock;
      }
    }
    return s.perf(null, { frames: true, late, ...(live !== undefined ? { live } : {}) });
  }
  // `perf streams [start]` (LLP 1133.003 §9): each stream message's receipt to mapper entry, decode and commit.
  if (args[0] === 'streams') return s.op({ op: 'perf', streams: true, ...(args[1] === 'start' ? { start: true } : {}) });
  // `perf hatches` (LLP 1075.003.000.001 §3.3): the hatches' calls and what their code counted.
  if (args[0] === 'hatches') {
    const read = () => s.op({ op: 'perf', hatches: true });
    const at = line.search(/\sduring\s/);
    if (at < 0) return read();
    const ops = [...line.slice(at).matchAll(/"((?:[^"\\]|\\.)*)"/g)].map(m => inputJSON(`"${m[1]}"`));
    if (!ops.length) throw new MalformedOperation('perf hatches during: quote each op, as perf hatches during "tap start" "clock +1000"');
    const before = await read();
    for (const op of ops) await step(op);
    return hatchDelta(before, await read());
  }
  const target = args[0] && args[0] !== 'during' ? args[0] : undefined;
  const at = line.search(/\sduring\s/);
  if (at < 0) return s.perf(target);
  const ops = [...line.slice(at).matchAll(/"((?:[^"\\]|\\.)*)"/g)].map(m => inputJSON(`"${m[1]}"`));
  if (!ops.length) throw new MalformedOperation('perf … during: quote each op, as perf feed during "tap start" "clock +1000"');
  const before = await s.perf(target);
  for (const op of ops) await step(op);
  if (target?.startsWith('world:')) {
    const after = await s.perf(target, {spanSince: {incarnation: before.incarnation, generation: before.generation, ticks: before.spanTicks}});
    if (after.incarnation !== before.incarnation) throw Error('perf world: world incarnation changed (remount, restart or restore); no difference is defined');
    if (after.generation !== before.generation) throw Error('perf world: recording generation changed; no difference is defined');
    if (after.tick < before.tick || after.restarted !== before.restarted) throw Error('perf world: world restarted between reads');
    return {...after, from:{tick:before.tick, incarnation:before.incarnation, generation:before.generation, spanTicks:before.spanTicks}};
  }
  return perfDelta(before, await s.perf(target));
}

/** Two `perf` reads' difference, site by site. Refused by name when they
 * describe different runs: another plan, another incarnation, or counters
 * that went backwards (a runner that restarted in place). */
export function perfDelta(a, b) {
  if (!a.plan || !b.plan) throw Error('perf: a read names no plan; no difference is defined');
  // A bounded first read leaves sites out: their whole lifetime would read as new work.
  if (a.truncated) throw Error(`perf: the first read was partial (${a.walked} walked); name a narrower target`);
  if (a.plan !== b.plan) throw Error(`perf: the plan changed between the reads (${a.plan?.slice(0, 12)} → ${b.plan?.slice(0, 12)}); no difference is defined`);
  if (a.incarnation !== b.incarnation) throw Error(`perf: incarnation ${a.incarnation} → ${b.incarnation} between the reads; no difference is defined`);
  if (b.seq < a.seq) throw Error(`perf: seq went back (${a.seq} → ${b.seq}): the runner restarted between the reads`);
  const before = new Map(a.sites.map(x => [x.site, x]));
  const sites = b.sites.map(x => {
    const was = before.get(x.site), d = { ...x };
    for (const k of COUNTERS.slice(1)) if (typeof x[k] === 'number') {
      d[k] = x[k] - (was?.[k] ?? 0);
      if (d[k] < 0) throw Error(`perf: site ${x.site}'s ${k} went back (${was[k]} → ${x[k]}): the runner restarted between the reads`);
    }
    return d;
  });
  // Handlers by site and event (LLP 1142 D6); one that ran only between the reads is all new.
  const ran = new Map((a.handlers ?? []).map(h => [`${h.site} ${h.event}`, h]));
  const handlers = (b.handlers ?? []).map(h => {
    const was = ran.get(`${h.site} ${h.event}`);
    return { ...h, dispatched: h.dispatched - (was?.dispatched ?? 0), committed: h.committed - (was?.committed ?? 0) };
  }).filter(h => h.dispatched > 0);
  const counted = {};
  for (const key of ['work', 'hostWork']) {
    if (!b[key]) continue;
    const before = a[key], after = b[key];
    if (!before || before.since !== after.since || before.scope !== after.scope || before.timebase !== after.timebase)
      throw Error(`perf: ${key} measurement coverage changed between reads; no difference is defined`);
    const counts = {};
    for (const [name, value] of Object.entries(after.counts ?? {})) {
      if (typeof before.counts?.[name] !== 'number') throw Error(`perf: ${key}.${name} was not measured in the first read`);
      counts[name] = value - before.counts[name];
      if (counts[name] < 0) throw Error(`perf: ${key}.${name} went backwards; counters restarted`);
    }
    counted[key] = {...after, counts};
  }
  // Each resource's asks between the reads (LLP 1146 D3); a host that counts none has no `resources`.
  const asked = new Map((a.resources ?? []).map(r => [r.member ?? r.name, r.asked]));
  const resources = b.resources?.map(r => ({ ...r, asked: r.asked - (asked.get(r.member ?? r.name) ?? 0) })).filter(r => r.asked > 0);
  return { ...b, ...counted, sites, handlers, ...(resources ? { resources } : {}), from: { seq: a.seq, clock: a.clock } };
}

/** Two `perf hatches` reads' difference: calls, time and counters, each
 * cumulative, subtracted; the samples' percentiles are the later read's.
 * Refused across a changed plan or incarnation, as `perfDelta` is. */
export function hatchDelta(a, b) {
  if (!a.plan || !b.plan) throw Error('perf hatches: a read names no plan; no difference is defined');
  if (a.truncated) throw Error('perf hatches: the first read was partial; no difference is defined');
  if (a.plan !== b.plan) throw Error(`perf hatches: the plan changed between the reads (${a.plan?.slice(0, 12)} → ${b.plan?.slice(0, 12)}); no difference is defined`);
  if (a.incarnation !== b.incarnation) throw Error(`perf hatches: incarnation ${a.incarnation} → ${b.incarnation} between the reads; no difference is defined`);
  const less = (x, was, keys) => { const d = { ...x }; for (const k of keys) if (typeof x[k] === 'number') d[k] = x[k] - (was?.[k] ?? 0); return d; };
  const key = c => `${c.hatch}\n${c.site ?? ''}\n${c.moment}`, before = new Map(a.calls.map(c => [key(c), c]));
  const calls = b.calls.map(c => less(c, before.get(key(c)), ['calls', 'ms']));
  const hatches = Object.fromEntries(Object.entries(b.hatches).map(([name, h]) => [name, less(h, a.hatches[name], ['calls', 'ms'])]));
  const counters = Object.fromEntries(Object.entries(b.counters).map(([scope, names]) => [scope, less(names, a.counters[scope], Object.keys(names))]));
  const timings = Object.fromEntries(Object.entries(b.timings).map(([scope, names]) => [scope,
    Object.fromEntries(Object.entries(names).map(([name, t]) => [name, less(t, a.timings[scope]?.[name], ['count', 'sum'])]))]));
  return { ...b, hatches, calls, counters, timings, from: { seq: a.seq, clock: a.clock } };
}

const box = (b) => (b ? `${b.x},${b.y} ${b.w}×${b.h}` : '—');

/** The tasks due within 1 ms of `now`, `[name, at]`, soonest first: an `after(1, …)` an input or an answer armed, the web's
 * `setTimeout(f, 0)`, which runs a commit after the one that armed it. A frozen clock reaches it only when it moves, so
 * `clock settle` runs it as part of settling and `clock data`, which fires no timer, names it. */
export async function nextCommitTasks(session, now) {
  const tasks = Object.entries((await session.state())?.tasks ?? {});
  return tasks.filter(([, at]) => Number.isFinite(at) && at > now && at <= now + 1).sort((a, b) => a[1] - b[1]);
}

/** `clock settle`'s reply when tasks are still due a commit later after its 16 rounds: not settled, and which. */
export function settleBound(soon) {
  const names = soon.map(([name]) => `\`${name}\``).join(', ');
  return { settled: false, reason: 'tasks', tasks: Object.fromEntries(soon), diagnostic: `clock settle ran 16 rounds of tasks due a commit later and ${names} ${soon.length > 1 ? 'are' : 'is'} due again at ${soon[0][1]} ms: a task that re-arms itself \`after(1, …)\` never settles; \`clock +N\` moves past it` };
}

/** Explain a refused placed-child tap using the world's own visibility. */
export async function tapRefusal(session, target, error) {
  if (error.transport || error.malformed) return error; // App state cannot explain malformed input or a failed transport.
  // What covers a target may leave on one of the app's timers, which the agent's frozen clock never reaches (a boot
  // overlay's `after(900, …)`): the tasks still waiting, and the step that runs them.
  if (/covers its middle/.test(error.message ?? '')) try {
    const r = await session.state(), now = r?.clock;
    const due = Object.entries(r?.tasks ?? {}).filter(([, at]) => Number.isFinite(at) && at > now).sort((a, b) => a[1] - b[1]);
    if (Number.isFinite(now) && due.length) {
      const shown = due.slice(0, 3).map(([name, at]) => `\`${name}\` at ${at} ms`).join(', ') + (due.length > 3 ? `, and ${due.length - 3} more` : '');
      error.message += `; the agent's clock stands at ${now} ms, and the app's tasks wait on it (${shown}): if what covers it leaves on a timer, \`clock +${Math.ceil(due[Math.min(2, due.length - 1)][1] - now)}\` runs ${due.length > 1 ? 'them' : 'it'}`;
    }
  } catch { /* the refusal as it was */ }
  try {
    for (const canvas of (await session.tree()).nodes.filter(n => n.world)) {
      const canvasName = canvas.props?.testId ?? canvas.id;
      const outline = await session.tree(canvasName);
      if (!outline.entities?.some(entity => entity.name === target)) continue;
      const owner = `${canvasName}:${target}`;
      const state = await session.state(owner).catch(() => null);
      if (!state?.entity?.placed?.hidden) continue;
      const box = await session.layout(owner);
      const reason = box.entity?.visible?.behindCamera ? 'hidden (behind the camera)' : 'hidden';
      error.message = `${target} is ${reason}: \`layout ${owner}\` (with --json before the quoted operation) shows visibility and any available screen box; layout ${target} shows the child when mounted`;
      return error;
    }
  } catch { /* Preserve the original refusal if the diagnostic target also vanished. */ }
  return error;
}

/** A convenience over state, screenshot and type; wire replies keep all tags. */
export function worldView(session, name) {
  return {
    /** The first page of entities (512), or every page with {all:true}, read at one tick and hash. */
    async snapshot({all = false} = {}) {
      const page = {limit:5000};
      const first = all ? await session.state(`${name}:*`, undefined, false, false, page) : await session.state(`${name}:*`);
      const {tick, hash} = first, entities = [...first.entities];
      for (let r = first; all && r.truncated;) {
        r = await session.state(`${name}:*`, undefined, false, false, {...page, from:r.next});
        if (r.tick !== tick || r.hash !== hash || r.tableEdits !== first.tableEdits) throw new Error('world changed while paging; capture on the agent clock with no concurrent drive');
        entities.push(...r.entities);
      }
      return {tick, hash, entities, truncated: all ? false : first.truncated, ...Object.fromEntries(["tableEdits", "developmentEdits", "sessionDevelopmentEdits", "queuedSets"].filter(k => first[k] !== undefined).map(k => [k, first[k]]))};
    },
    /** Every resource's value, as `state world:* resources` reads them. */
    async resources() { return (await session.state(`${name}:*`, undefined, false, false, {limit:1, resources:true})).resources; },
    state: entity => session.state(`${name}:${entity}`),
    save: path => session.screenshot(path, name, 'save'),
    run: ms => {
      if (!Number.isFinite(ms) || ms < 0) throw new MalformedOperation('run duration must be finite and nonnegative');
      // Like Sim::run, establish the current epoch after deferred assets settle
      // before moving time. Otherwise a newly ready world can eat the first seek.
      return session.clock('+0').then(() => session.clock(`+${ms}`));
    },
    settle: async () => (await session.clock('settle')).settled === true,
    tap: code => session.type(name, {key:code}),
    key_down: code => session.type(name, {key:code, phase:'down'}),
    key_up: code => session.type(name, {key:code, phase:'up'}),
    async local_position(entity) { return (await this.get(entity, 'Transform'))?.position; },
    async global_position(entity) {
      try { return (await session.layout(`${name}:${entity}`)).entity?.world?.position; }
      catch (error) {
        if ((error.reply?.error === `no entity named \`${entity}\`` || error.reply?.error?.startsWith(`no entity named \`${entity}\`; `))) return undefined;
        throw error;
      }
    },
    async get(entity, component) {
      try {
        return (await session.state(`${name}:${entity}`)).entity?.components?.[component];
      } catch (error) {
        if ((error.reply?.error === `no entity named \`${entity}\`` || error.reply?.error?.startsWith(`no entity named \`${entity}\`; `))) return undefined;
        throw error;
      }
    },
    hold: (code, ms) => session.type(name, {key:code, for:ms}),
  };
}

// @ref LLP 1123 D10 — the layout regions, `env(-exact-<region>-inset-<edge>)`: the Apple hosts report UIKit's and
// AppKit's; a host that reports none resolves each to its safe area, which is what its facts then say too.
const REGIONS = ['safe-area-corners', 'layout-margins', 'layout-margins-corners', 'readable-content', 'readable-content-corners'];

export function withRegions(env) {
  if (!env || typeof env !== 'object') return env;
  for (const region of REGIONS) for (const edge of ['top', 'right', 'bottom', 'left']) env[`-exact-${region}-inset-${edge}`] ??= env[`safe-area-inset-${edge}`] ?? 0;
  return env;
}

/** After `clock settle` (`r` its reply) and every pixel `screenshot`, each shown world's tells where its canvas draws (LLP
 * 1127.000 D1): a look frame of the tick the clock reached, whose `look: …` lines reach the world's `logs`. The reply
 * carries them as `look`, the canvases looked at as `lookSeen`, what a frame could not measure, or a drawing canvas's "no
 * picture", as `lookGaps`, and a look frame that failed as `lookFailed`. The worlds are the ones shown now (a settle's
 * reply lists them; otherwise `state` does). A canvas that draws no frames (the GPU-less host) answers at once and adds
 * none. */
export async function worldTells(s, r) {
  if (r == null || r.error != null) return r;
  const lines = [], gaps = [], failed = [], seen = [];
  const shown = Array.isArray(r.world) ? r.world : await s.op({ op: 'state' }).then((st) => st.world ?? [], (error) => (failed.push(`worlds: ${error.message}`), []));
  for (const id of shown.map((w) => w.canvas).filter((c) => c != null)) {
    const reply = await s.op({ op: 'state', id, world: true, look: true, drawing: true }).catch((error) => ({ error: error.message }));
    if (reply.unavailable) { if (reply.drawing !== false) gaps.push(`canvas ${id}: ${reply.unavailable}`); continue; }
    if (reply.error != null || !reply.look) { failed.push(`canvas ${id}: ${reply.error ?? 'no look in the reply'}`); continue; }
    seen.push(id);
    lines.push(...reply.look.tells.map((t) => t.line));
    gaps.push(...(reply.look.gaps ?? []).map((g) => `canvas ${id}: ${g}`));
  }
  const tags = [['look', lines], ['lookSeen', seen], ['lookGaps', gaps], ['lookFailed', failed]];
  return { ...r, ...Object.fromEntries(tags.filter(([, v]) => v.length)) };
}

/** A film's frames together (`s.film`): each judged frame's tells as one entry of `lookFrames` (a live frame's lines, or
 * a look frame from the game's camera at full resolution; a reduced or other view's frame is a picture), all of them as
 * `look`, and every frame's gaps, failures and canvases looked at. */
export function lookAcross(replies) {
  const frames = [], gaps = [], failed = [], seen = [];
  for (const r of replies) {
    const own = r?.look && !Array.isArray(r.look) && !r.look.reduced && !r.view ? r.look : null;
    const judged = Array.isArray(r?.look) ? r.look : own ? (own.tells ?? []).map((t) => t.line) : null;
    if (judged) frames.push(judged);
    gaps.push(...(r?.lookGaps ?? []), ...(own?.gaps ?? []));
    failed.push(...(r?.lookFailed ?? []));
    seen.push(...(r?.lookSeen ?? []));
  }
  const tags = [['look', frames.flat()], ['lookFrames', frames.some((f) => f.length) ? frames : []], ['lookGaps', gaps], ['lookFailed', failed], ['lookSeen', [...new Set(seen)]]];
  return Object.fromEntries(tags.filter(([, v]) => v.length));
}
