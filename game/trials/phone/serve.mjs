import '../../web/bun-pin.mjs';
import assert from 'node:assert/strict';
import { appendFile, readFile, realpath, stat } from 'node:fs/promises';
import { extname, join, relative, resolve, sep } from 'node:path';
import { parseArgs } from 'node:util';
import { instrument, timerResolution } from './prelude.mjs';
import { readPage, slotDuration } from './reading.mjs';
import { closingRest, summarize, totals } from './report.mjs';

export function options(names) {
  const { values } = parseArgs({ options: Object.fromEntries(names.split(' ').map(name => [name, { type: name === 'dry' ? 'boolean' : 'string' }])) });
  return values;
}
export async function startServer({ page, out, port = 8765, device = { model: 'browser' }, deviceRun = false, onFailure }) {
  assert(page && out, 'pass --page and --out');
  const root = await realpath(page);
  const fileInPage = async path => {
    const file = await realpath(resolve(root, '.' + path));
    const name = relative(root, file);
    if (!name || name === '..' || name.startsWith('..' + sep) || !(await stat(file)).isFile()) throw Error('outside the page');
    return file;
  };
  const manifest = JSON.parse(await readFile(await fileInPage('/bytes.json')));
  assert(manifest.profile === 'release' && !manifest.seed && ['drift', 'greybox', 'plant-life', 'watchfire'].includes(manifest.game), 'choose an unseeded delivery of a measured game');
  const output = resolve(out);
  assert(!output.startsWith(root + sep), 'keep --out outside the served page');
  const prelude = '(' + instrument.toString() + ')(' + timerResolution.toString() + ');\n';
  const database = manifest.game === 'plant-life' ? 'exact-reading-' + crypto.randomUUID() : null;
  const keyValue = crypto.randomUUID();
  const digest = deviceRun && new Bun.CryptoHasher('sha256').update(await readFile(await fileInPage('/fixture.wasm'))).digest('hex');
  const shown = Promise.withResolvers(), away = Promise.withResolvers();
  const driver = '(' + readPage.toString() + ')(' + JSON.stringify(manifest.game) + ',' + timerResolution.toString() + ',' + JSON.stringify(database) + ',' + deviceRun + ',' + slotDuration(manifest.game) + ');';
  let staged, taking = false, displayed = false, closed = false, departed = false;
  const keep = async (outcome, extra) => {
    outcome ??= { state: staged.routeSlots?.includes('missed') ? 'incomplete' : 'completed', status: 0, outstanding: [] };
    await appendFile(output, JSON.stringify({ ...staged, game: manifest.game, device, deliveryBytes: manifest.total, outcome, ...extra }) + '\n');
    return outcome;
  };
  const headers = { 'Cross-Origin-Opener-Policy': 'same-origin', 'Cross-Origin-Embedder-Policy': 'require-corp', 'Cache-Control': 'no-store' };
  let count = 0;
  const server = Bun.serve({
    hostname: '127.0.0.1', port: Number(port), async fetch(request) {
      const url = new URL(request.url);
      if (request.method === 'POST') {
        const answer = status => new Response(null, { status, headers });
        if (request.headers.get('x-reading-key') !== keyValue ||
          (request.headers.has('origin') && request.headers.get('origin') !== url.origin)) return answer(403);
        if (url.pathname === '/away') {
          if (departed || (!displayed && !closed)) return answer(409);
          departed = true; away.resolve(); return answer(204);
        }
        if (closed) return answer(409);
        if (url.pathname === '/void') {
          closed = true;
          onFailure?.(Error('page hidden; repeat with the game in front'));
          return answer(204);
        }
        if (url.pathname === '/shown') {
          if (!staged || displayed) return answer(409);
          displayed = true;
          if (!deviceRun) await keep();
          shown.resolve();
          return answer(204);
        }
        if (url.pathname !== '/reading') return answer(404);
        if (taking) return answer(409);
        taking = true;
        try {
          const reading = await request.json();
          assert.equal(reading.game, manifest.game);
          if (deviceRun) {
            assert.equal(reading.wasmSha256, digest, 'module digest differs; load the selected build');
            checkMinute(reading);
            summarize(reading);
          }
          if (closed) return answer(409);
          staged = { ...reading, totals: totals(reading) };
          count++;
          return new Response('reading staged', { status: 201, headers });
        } catch (error) {
          closed = true;
          onFailure?.(error);
          return new Response(error.message, { status: 400, headers });
        }
      }
      if (request.method !== 'GET') return new Response(null, { status: 405, headers });
      if (url.pathname === '/finish') {
        const script = '(' + finishTab.toString() + ')(' + JSON.stringify(database) + ')';
        return new Response('<!doctype html><title>Closing reading</title><script>' + script + '</script>', { headers: { ...headers, 'Content-Type': 'text/html' } });
      }
      if (url.pathname === '/state') return Response.json({ count, arrived: count > 0 }, { headers });
      if (url.pathname === '/reading.mjs') return new Response(driver, { headers: { ...headers, 'Content-Type': 'text/javascript' } });
      try {
        const path = decodeURIComponent(url.pathname), file = await fileInPage(path === '/' ? '/index.html' : path);
        const type = { '.mjs': 'text/javascript', '.wasm': 'application/wasm', '.html': 'text/html' }[extname(file)] ?? (Bun.file(file).type || 'application/octet-stream');
        let body = Bun.file(file);
        if (file === join(root, 'worker.mjs')) body = prelude + await body.text();
        if (file === join(root, 'index.html')) body = (await body.text()).replace(/^(<!doctype html>)?/i, '$&<script src="/reading.mjs"></script>');
        return new Response(body, { headers: { ...headers, 'Content-Type': type } });
      } catch { return new Response(null, { status: 404, headers }); }
    }
  });
  const launchURL = new URL(server.url);
  launchURL.hash = keyValue;
  return Object.assign(server, {
    launchURL, shown: shown.promise, away: away.promise, hasDeparted: () => departed,
    seal() { closed = true; }, keep
  });

}
function checkMinute(r) {
  const end = r.startMs + r.elapsedMs;
  assert(Number.isFinite(r.startMs) && r.startMs >= 0 && Number.isFinite(r.elapsedMs) && r.elapsedMs >= 60000 && r.elapsedMs <= 62000, 'repeat the scripted minute in front');
  assert(Array.isArray(r.routeSlots), 'record each scripted route slot');
  const resting = closingRest(r) !== null;
  for (const rows of [r.ticks, r.frames]) {
    const mayRest = resting && (rows === r.frames || rows?.at(-1)?.resting === true);
    assert(rows?.length && rows.every((v, i) => Number.isFinite(v.at) && v.at >= r.startMs && v.at <= end && (!i || v.at >= rows[i - 1].at)) &&
      rows[0].at - r.startMs <= 2000 && (end - rows.at(-1).at <= 2000 || mayRest), 'worker timestamps must span the minute');
  }
  assert(r.intervals?.length > 1 && r.intervals.every(ms => Number.isFinite(ms) && ms > 0) &&
    Math.abs(r.intervals.reduce((n, ms) => n + ms, 0) - r.elapsedMs) <= 1, 'animation intervals must sum to the minute within 1 ms');
}
async function finishTab(database) {
  const key = location.hash.slice(1);
  if (!key || window.name !== key) return;
  if (database) await new Promise((resolve, reject) => {
    const drop = indexedDB.deleteDatabase(database);
    drop.onsuccess = resolve;
    drop.onerror = drop.onblocked = reject;
  });
  const ack = await fetch('/away', { method: 'POST', headers: { 'x-reading-key': key } });
  if (ack.ok) { window.name = ''; location.replace('about:blank'); }
}
if (import.meta.main) console.log((await startServer(options('page out port'))).launchURL.href);
