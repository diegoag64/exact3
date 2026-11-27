// The tuning session's requests as HTTP on the development server's own address, and
// what ending a session says.
import { afterAll, beforeAll, expect, setDefaultTimeout, test } from 'bun:test';
import { tune } from '../serve.mjs';
import { ending } from '../session.mjs';
import { TUNING, open, shared_, tidy } from './harness.mjs';

setDefaultTimeout(60_000); // a watchdog for a hang, and no bound on work
beforeAll(shared_, 600_000); // builds the checker and the description
afterAll(tidy);
let server;
afterAll(() => server?.stop(true));

test('describe, set, changed, revert and save answer as JSON over HTTP', async () => {
  const { session, disk } = await open();
  const answer = tune(session);
  server = Bun.serve({ port: 0, hostname: '127.0.0.1', fetch: async request => (await answer(request)) ?? new Response('Not found', { status: 404 }) });
  const at = path => `http://127.0.0.1:${server.port}/tune/${path}`;
  const post = (path, body) => fetch(at(path), { method: 'POST', body: JSON.stringify(body) }).then(r => r.json());
  const described = await fetch(at('describe')).then(r => r.json());
  const radius = described.types.Tuning[0].fields.find(f => f.name === 'bell_radius');
  expect(radius).toEqual({ name: 'bell_radius', type: 'f32', unit: '', variants: [], value: '8.25', path: 'Tuning/default/bell_radius', saved: '8.25', written: '8.25', shape: { kind: 'f32' }, fields: [] });
  expect(described.types.Tuning.map(r => r.key)).toEqual(['default', 'storm']);
  const set = await post('set', { path: radius.path, value: 9.5, revision: described.revision });
  expect([set.ok, typeof set.part, set.revision]).toEqual([true, 'string', described.revision + 1]);
  expect((await post('set', { path: radius.path, value: '10' })).refused).toBe('request');
  expect((await fetch(at('changed')).then(r => r.json())).changed).toEqual([{ path: radius.path, was: '8.25', is: '9.5' }]);
  const after = await fetch(at('describe')).then(r => r.json());
  expect(after.types.Tuning[0].fields.find(f => f.name === 'bell_radius')).toMatchObject({ value: '9.5', saved: '8.25', written: '9.5', shape: { kind: 'f32' }, fields: [] });
  expect((await post('revert', { path: radius.path })).reverted).toEqual([radius.path]);
  expect((await fetch(at('changed')).then(r => r.json())).changed).toEqual([]);
  await post('set', { path: 'Tuning/storm/round', value: '100s', revision: (await fetch(at('describe')).then(r => r.json())).revision });
  expect((await post('save', {})).saved).toEqual(['tuning.scene']);
  expect(await disk('tuning.scene')).toBe(TUNING.replace('round: 90s', 'round: 100s'));
  expect((await fetch(at('fly')).then(r => r.json())).refused).toBe('request');
  expect((await fetch(at('set'), { method: 'POST', body: 'not json' }).then(r => r.json())).refused).toBe('request');
});

test('ending a session says how many changes were not saved', () => {
  expect([ending(0), ending(1), ending(3)]).toEqual(['nothing unsaved', '1 unsaved change discarded: nothing was written', '3 unsaved changes discarded: nothing was written']);
});
