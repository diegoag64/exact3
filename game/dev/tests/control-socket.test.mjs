// Tests for `/tune/status`, `/tune/watch`, and `game/dev/control.mjs` (LLP 1183.015 Rank #4).
import { afterAll, expect, test } from 'bun:test';
import { mkdir, mkdtemp, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { callControl, parseArgs } from '../control.mjs';
import { start } from '../serve.mjs';

const servers = [];
const dirs = [];
afterAll(async () => {
  servers.forEach(s => s.stop(true));
  await Promise.all(dirs.map(d => rm(d, { recursive: true, force: true })));
});

function fakeSession() {
  return {
    revision: 3,
    last: { part: 'abc', digest: 'def' },
    unsaved: () => ['tuning.scene'],
    describe: () => ({ ok: true, revision: 3, types: {} }),
    changed: () => ({ ok: true, changed: [] }),
    set: (path, value, revision) => ({ ok: true, path, value, revision: (revision ?? 3) + 1 }),
    revert: () => ({ ok: true, reverted: [] }),
    save: () => ({ ok: true, saved: ['tuning.scene'] }),
    command: () => ({ ok: true }),
  };
}

async function openServer() {
  const dist = await mkdtemp(join(tmpdir(), 'exact-ctl-'));
  dirs.push(dist);
  await mkdir(dist, { recursive: true });
  await writeFile(join(dist, 'index.html'), '<!doctype html><canvas></canvas>');
  const srv = start({ session: fakeSession(), dist, port: 0 });
  servers.push(srv.server);
  return srv;
}

test('control client reads /tune/status and enforces token on /tune/watch', async () => {
  const srv = await openServer();
  const status = await callControl({ url: srv.origin, op: 'status' });
  expect(status.status).toBe(200);
  expect(status.json).toEqual({
    ok: true,
    revision: 3,
    connectedPages: 0,
    unsaved: ['tuning.scene'],
    pendingCommands: 0,
  });

  // Watch without token is refused as caller (403).
  const unauth = await callControl({ url: srv.origin, op: 'watch', body: { query: 'why' } });
  expect(unauth.status).toBe(403);
  expect(unauth.json.refused).toBe('caller');

  // Watch with token and no connected page is refused cleanly as page.
  const noPage = await callControl({
    url: srv.origin,
    token: srv.token,
    op: 'watch',
    body: { query: 'why', entity: '42', component: 'Transform' },
  });
  expect(noPage.status).toBe(200);
  expect(noPage.json.ok).toBe(false);
  expect(noPage.json.refused).toBe('page');
});

test('/tune/watch dispatches SSE event to connected page and returns structured receipt', async () => {
  const srv = await openServer();
  const controller = new AbortController();
  const res = await fetch(`${srv.origin}/tune/stream`, { signal: controller.signal });
  const reader = res.body.getReader();
  const dec = new TextDecoder();

  // Wait for initial SSE frame so stream is registered.
  await reader.read();
  const status = await callControl({ url: srv.origin, op: 'status' });
  expect(status.json.connectedPages).toBe(1);

  // Issue watch request concurrently while reading the SSE watch event and answering it.
  const watchPromise = callControl({
    url: srv.origin,
    token: srv.token,
    op: 'watch',
    body: { query: 'why', entity: '7', component: 'Water' },
  });

  const chunk = await reader.read();
  const text = dec.decode(chunk.value);
  expect(text).toContain('event: watch');
  const dataLine = text.split('\n').find(l => l.startsWith('data: '));
  const payload = JSON.parse(dataLine.slice(6));
  expect(payload.query).toBe('why');
  expect(payload.entity).toBe('7');
  expect(payload.component).toBe('Water');

  // Connected page answers /tune/answer with structured watch data.
  const ans = await fetch(`${srv.origin}/tune/answer`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json', Origin: srv.origin },
    body: JSON.stringify({
      id: payload.id,
      ok: true,
      tick: '42',
      data: { writer: 'game/fixtures/plant-life/src/lib.rs:210', before: 10, after: 15 },
    }),
  });
  expect((await ans.json()).ok).toBe(true);

  const watchRes = await watchPromise;
  expect(watchRes.json).toEqual({
    ok: true,
    tick: '42',
    data: { writer: 'game/fixtures/plant-life/src/lib.rs:210', before: 10, after: 15 },
  });

  controller.abort();
});

test('parseArgs shapes CLI invocations cleanly', () => {
  expect(parseArgs(['--url', 'http://127.0.0.1:8000', '--token', 'abc', 'watch', 'why', '7', 'Water'])).toEqual({
    url: 'http://127.0.0.1:8000',
    token: 'abc',
    op: 'watch',
    body: { query: 'why', entity: '7', component: 'Water' },
  });
});
