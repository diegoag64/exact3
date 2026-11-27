// The panel meets the session: `panel.mjs` itself, on the stand-in page, asks the real `Session`
// and the real resident checker through the serving build's own routes and token check (LLP
// 1183.012 V6 to V8): a description, a set, a stale set, a save, and a description that is
// refused, put back and adopted, whose new part the game's page installs; then saved text the
// new description refuses, which only a repair on disk ends.
import { afterAll, beforeAll, expect, setDefaultTimeout, test } from 'bun:test';
import { mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { follower } from '../page.mjs';
import { start } from '../serve.mjs';
import { Session } from '../session.mjs';
import { open, shared_, tidy } from './harness.mjs';
import { LIGHT, OTHER } from './model.mjs';
import { loader, page } from './standin.mjs';

setDefaultTimeout(60_000); // a watchdog for a hang, and no bound on work
let root;
beforeAll(async () => {
  await shared_();
  root = await mkdtemp(join(tmpdir(), 'tune-meet-'));
  const run = ['cargo', 'test', '--manifest-path', 'game/Cargo.toml', '-p', 'exact-game-scene-text', '--lib', 'panel_descriptions_round_trip', '--quiet'];
  const child = Bun.spawn(run, { env: { ...process.env, TUNE_DESCRIPTIONS: root }, stdout: 'ignore', stderr: 'inherit' });
  expect(await child.exited).toBe(0);
}, 600_000); // builds the checker and the descriptions
const servers = [];
afterAll(async () => {
  for (const s of servers) s.stop(true);
  await tidy();
  await rm(root, { recursive: true, force: true });
});

const PANEL = await readFile(join(import.meta.dir, '..', 'panel.mjs'), 'utf8');
const idOf = path => `f-${path.replace(/[^\w-]/g, c => `_${c.charCodeAt(0).toString(16)}_`)}`;

/** Polls `test` every few milliseconds until it holds; the test's watchdog bounds it. */
async function until(test) {
  while (!(await test())) await new Promise(r => setTimeout(r, 5));
}

/** The panel on the stand-in page over `session`, served as the serving build serves it. */
async function panel(session) {
  const served = start({ session, dist: '/nonexistent', port: 0 });
  servers.push(served.server);
  const { byId, document, buttons, roots } = page();
  const listeners = {};
  const window = { addEventListener: (type, listener) => (listeners[type] = listener) };
  let busy = 0;
  const fetchAt = (url, options) => {
    busy += 1;
    return fetch(`${served.origin}${url}`, options).finally(() => (busy -= 1));
  };
  const view = loader(PANEL)(document, { hash: `#${served.token}` }, window, fetchAt, AbortSignal, setTimeout, clearTimeout);
  const box = path => byId(idOf(path));
  /** Every request the panel has made answered and taken, and none queued. */
  const settled = () => until(() => busy === 0 && view().queue.length === 0 && !/^(Asking|Waiting)/.test(byId('status').textContent));
  return { served, byId, box, buttons, roots, view, settled, focus: () => listeners.focus(), text: id => byId(id).text() };
}

/** Types `text` into the box at `path` as one input. */
function type(p, path, text) {
  const b = p.box(path);
  b.value = text;
  b.fire('input');
}

test('a description, a set, a stale set and a save meet the real session', async () => {
  const { session, disk } = await open();
  const p = await panel(session), RADIUS = 'Tuning/default/bell_radius';
  await until(() => p.box(RADIUS) !== null);
  await p.settled();
  const lines = [...p.view().fields.values()].map(e => [e.f.path, e.f.type, e.control.parts.map(c => c.attributes.type ?? c.tagName).join('+')]);
  console.log(JSON.stringify({ lantern: lines.length, first: lines.slice(0, 5) }));
  expect(p.box(RADIUS).value).toBe('8.25');
  type(p, RADIUS, '9.5');
  await p.settled();
  expect((await session.changed()).changed).toEqual([{ path: RADIUS, was: '8.25', is: '9.5' }]);
  expect(p.view().fields.get(RADIUS).seen).toBe(session.revision);
  // Another caller changes it; the panel's next change, at the revision it saw, comes back stale.
  expect((await session.set(RADIUS, '9', session.revision)).ok).toBe(true);
  type(p, RADIUS, '9.75');
  await p.settled();
  expect(p.box(RADIUS).value).toBe('9');
  expect(p.byId(`${idOf(RADIUS)}-note`).textContent).toMatch(/changed after revision/);
  expect((await session.changed()).changed.find(c => c.path === RADIUS).is).toBe('9');
  p.byId('save').fire('click');
  await until(() => /^Saved tuning\.scene/.test(p.byId('status').textContent));
  expect(await disk('tuning.scene')).toMatch(/bell_radius: 9,/);
  await p.settled();
  expect([p.byId('count').textContent, p.byId('save').disabled]).toEqual(['No changes', true]);
});

test('a refused description is shown once, blocks every change, and its put back adopts it and installs its part', async () => {
  const { checker } = await shared_();
  const dir = await mkdtemp(join(root, 'looks-')), description = join(dir, 'description');
  await writeFile(description, await readFile(join(root, 'light')));
  await writeFile(join(dir, 'light.scene'), LIGHT);
  await writeFile(join(dir, 'other.scene'), OTHER);
  const session = await new Session({ checker, description, dir }).open();
  const p = await panel(session), SUN = 'Light/clear/sun';
  await until(() => p.box(SUN) !== null);
  await p.settled();
  const lines = [...p.view().fields.values()].map(e => `${e.f.path} ${e.f.written === null ? '(left out) ' : ''}${e.control.parts.map(c => c.attributes.type ?? c.tagName).join('+')}`);
  console.log(JSON.stringify({ light: lines }));
  // A field of a record left out of the text is shown with why it is not changed here, as the session refuses it.
  expect((await session.set('Light/clear/at/0', '1', session.revision)).refused).toBe('left-out');
  expect(p.byId(`${idOf('Light/clear/at/0')}-why`).textContent).toStartWith('left-out:');
  // The game's page follows the stream.
  const installed = [], follow = follower(async bytes => void installed.push(Buffer.from(bytes).toString('hex')));
  const stream = (await fetch(`${p.served.origin}/tune/stream`)).body.getReader();
  const reading = (async () => {
    for (let r = await stream.read(); !r.done; r = await stream.read()) {
      for (const line of new TextDecoder().decode(r.value).split('\n')) if (line.startsWith('data: ')) follow.hear({ data: line.slice(6) });
    }
  })().catch(() => {}); // the stream ends when its server stops
  type(p, SUN, '9.5');
  type(p, 'Light/clear/near/x', '2');
  await p.settled();
  expect((await session.changed()).changed.map(c => c.path).toSorted()).toEqual(['Light/clear/near/x', SUN]);
  // The description changes so that the pending value cannot be kept: `sun` becomes an integer.
  await writeFile(description, await readFile(join(root, 'integer')));
  p.focus();
  await p.settled();
  const broken = p.text('broken');
  expect(broken).toContain('The new description is refused: an unsaved change cannot be kept under it.');
  expect(broken).toContain(session.broken.message);
  expect(p.view().broken.paths).toEqual([SUN]);
  expect([p.box(SUN).disabled, p.byId('save').disabled, p.byId('unsaveable').textContent]).toEqual([true, true, 'Save waits until what blocks the new description is put back']);
  expect(p.byId(`${idOf(SUN)}-was`).textContent).toBe('was 3; it blocks the new description');
  const all = p.buttons().filter(b => b.textContent === 'Put back all that block it');
  expect(all.length).toBe(1);
  // A set the panel had queued is refused by the session, and changes nothing.
  expect((await session.set(SUN, '4', session.revision)).refused).toBe('description');
  const before = session.last.part;
  all[0].fire('click');
  await p.settled();
  await until(() => installed.at(-1) === session.last.part);
  expect(session.broken).toBe(null);
  expect(session.last.part).not.toBe(before);
  expect([p.text('broken').trim(), p.box(SUN).disabled, p.box(SUN).value]).toEqual(['', false, '3']);
  expect((await session.changed()).changed.map(c => c.path)).toEqual(['Light/clear/near/x']);
  // Saved text the new description refuses: no path blocks it, so the panel offers no put back.
  await writeFile(description, await readFile(join(root, 'light')));
  p.focus();
  await p.settled();
  type(p, SUN, '9.5');
  await p.settled();
  p.byId('save').fire('click');
  await until(() => /^Saved light\.scene/.test(p.byId('status').textContent));
  await p.settled();
  await writeFile(description, await readFile(join(root, 'integer')));
  p.focus();
  await p.settled();
  expect(p.view().broken.paths).toEqual([]);
  expect(p.text('broken')).toContain('The look text on disk needs repair');
  expect(p.buttons().filter(b => /^Put back/.test(b.textContent))).toEqual([]);
  expect(p.byId('unsaveable').textContent).toBe('Save waits until the look text on disk is repaired');
  // Its repair on disk adopts it.
  await writeFile(join(dir, 'light.scene'), (await readFile(join(dir, 'light.scene'), 'utf8')).replace('sun: 9.5', 'sun: 9'));
  p.focus();
  await p.settled();
  expect([p.text('broken').trim(), p.box(SUN).value, p.box(SUN).disabled]).toEqual(['', '9', false]);
  await stream.cancel();
  await reading;
});
