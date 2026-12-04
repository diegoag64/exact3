// The game's page follows the session (LLP 1183.012 V6, law 7): a part is installed only over an
// older revision, one install at a time and in the order they arrived; the stream is open only
// while the page is shown and its game, which takes look parts, is open.
import { afterAll, expect, test } from 'bun:test';
import * as page from '../page.mjs';
import { seeded, tidySeeds } from './seeded.mjs';

afterAll(tidySeeds);

const sleep = ms => new Promise(r => setTimeout(r, ms));

/** `promise`, or a refusal after 60 s: a watchdog for a hang, not a bound on time. */
async function watched(promise, what) {
  let timer;
  const hung = new Promise((_, reject) => (timer = setTimeout(() => reject(new Error(`${what}: no end within 60 s`)), 60000)));
  try {
    return await Promise.race([promise, hung]);
  } finally {
    clearTimeout(timer);
  }
}

const message = answer => new MessageEvent('message', { data: JSON.stringify(answer) });

/** Announces answers of `revisions` (a revision, or `[revision]` for an answer with no part) and gives what was installed once every install has ended. */
async function installs({ follower }, revisions) {
  const done = [];
  let running = 0, most = 0;
  const f = follower(async (bytes, answer) => {
    most = Math.max(most, ++running);
    await sleep(5);
    done.push([answer.revision, [...bytes]]);
    running -= 1;
  });
  for (const r of revisions) f.hear(message(Array.isArray(r) ? { revision: r[0] } : { revision: r, part: r.toString(16).padStart(4, '0') }));
  await watched(f.settled(), 'the installs');
  return { done, most };
}

async function newerOnly(module) {
  const { done, most } = await installs(module, [1, 3, 2, 3, [4], 5]);
  expect(done).toEqual([[1, [0, 1]], [3, [0, 3]], [5, [0, 5]]]);
  expect(most).toBe(1);
}

test('a part is installed only over an older revision, one at a time, in order', () => newerOnly(page));
test('a part is its hex text\'s bytes', () => expect([...page.bytesOf('0aff10')]).toEqual([10, 255, 16]));

test('a failed install is told, and the next newer part is still installed', async () => {
  const told = [], done = [];
  const f = page.follower(async (_, a) => (a.revision === 1 ? Promise.reject(new Error('refused')) : done.push(a.revision)), m => told.push(m));
  for (const revision of [1, 2]) f.hear(message({ revision, part: '00' }));
  await watched(f.settled(), 'the installs');
  expect([told, done]).toEqual([['the look part of revision 1 was not installed: refused'], [2]]);
});

test('seed: a page that installs every answer it hears is refused', async () => {
  const every = await seeded('page.mjs', '!(answer.revision > installed)', 'false');
  await expect(newerOnly(every)).rejects.toThrow('toEqual');
});

test('seed: a page that installs as answers arrive, not in turn, is refused', async () => {
  const eager = await seeded('page.mjs', 'queue = queue.then(() => install(bytes, answer))', 'queue = Promise.resolve(install(bytes, answer))');
  await expect(newerOnly(eager)).rejects.toThrow('toBe');
});

/** A page `win` holding a game (with `looks` where `looks` is set), the streams it opened, and what it was told. */
function aPage(looks = true) {
  const win = new EventTarget(), opened = [], told = [], installed = [], closed = [];
  const game = { close: async () => void closed.push('game'), ...(looks ? { looks: async bytes => void installed.push([...bytes]) } : {}) };
  win.game = Promise.resolve(game);
  const open = () => {
    const source = Object.assign(new EventTarget(), { closed: false, close: () => (source.closed = true) });
    opened.push(source);
    return source;
  };
  const live = () => opened.filter(s => !s.closed).length;
  return { win, game, open, opened, told, installed, closed, live, tell: m => told.push(m) };
}

/** The subscriber's lifetime: open with the page, closed on `pagehide` and with the game, open again on `pageshow`. */
async function lifetime({ subscribe }) {
  const p = aPage(), followed = await watched(subscribe(p.win, p.open, p.tell), 'the subscriber');
  expect([p.opened.length, p.live()]).toEqual([1, 1]);
  p.opened[0].dispatchEvent(message({ revision: 3, part: '0a' }));
  p.win.dispatchEvent(new Event('pagehide'));
  expect(p.live()).toBe(0);
  p.win.dispatchEvent(new Event('pageshow'));
  expect([p.opened.length, p.live()]).toEqual([2, 1]);
  p.opened[1].dispatchEvent(message({ revision: 3, part: '0a' }));
  p.opened[1].dispatchEvent(message({ revision: 4, part: '0b' }));
  await watched(followed.settled(), 'the installs');
  expect(p.installed).toEqual([[10], [11]]);
  await p.game.close();
  expect([p.live(), p.closed]).toEqual([0, ['game']]);
  p.win.dispatchEvent(new Event('pageshow'));
  expect(p.live()).toBe(0);
  expect(p.told).toEqual([]);
}

/** A page whose game takes no look part opens no stream and is told so once. */
async function noLooks({ subscribe }) {
  const p = aPage(false);
  await watched(subscribe(p.win, p.open, p.tell), 'the subscriber');
  p.win.dispatchEvent(new Event('pageshow'));
  expect(p.opened.length).toBe(0);
  expect(p.told.length).toBe(1);
  expect(p.told[0]).toMatch(/takes no look part/);
}

/** A page hidden before its game is ready opens no stream until it is shown again. */
async function hiddenEarly({ subscribe }) {
  const p = aPage();
  let ready;
  p.win.game = new Promise(resolve => (ready = resolve));
  const followed = subscribe(p.win, p.open, p.tell);
  p.win.dispatchEvent(new Event('pagehide'));
  ready(p.game);
  await watched(followed, 'the subscriber');
  expect(p.opened.length).toBe(0);
  p.win.dispatchEvent(new Event('pageshow'));
  expect([p.opened.length, p.live()]).toEqual([1, 1]);
}

test('a page hidden before its game is ready opens its stream only when shown', () => hiddenEarly(page));

test('seed: a subscriber that misses a pagehide before its game is ready is refused', async () => {
  const late = await seeded('page.mjs', '    hidden = true;\n', '');
  await expect(hiddenEarly(late)).rejects.toThrow('toBe');
});

test('the stream is open while the page is shown and its game is open, and a part is installed once across a reopening', () => lifetime(page));
test('a page with no looks opens nothing and is told once', () => noLooks(page));

test('seed: a subscriber that opens its stream for a page with no looks is refused', async () => {
  const eager = await seeded('page.mjs', "if (typeof game?.looks !== 'function' && typeof game?.development !== 'function') return void told(", 'if (false) told(');
  await expect(noLooks(eager)).rejects.toThrow('toBe');
});

test('seed: a subscriber that stays open past pagehide is refused', async () => {
  const kept = await seeded('page.mjs', '    hidden = true;\n    end();\n', '    hidden = true;\n');
  await expect(lifetime(kept)).rejects.toThrow('toBe');
});

test('seed: a subscriber that does not open again on pageshow is refused', async () => {
  const once = await seeded('page.mjs', '    hidden = false;\n    start();\n', '    hidden = false;\n');
  await expect(lifetime(once)).rejects.toThrow('toEqual');
});

test('seed: a subscriber that outlives its game is refused', async () => {
  const outlives = await seeded('page.mjs', '      end();\n      return close.apply', '      return close.apply');
  await expect(lifetime(outlives)).rejects.toThrow('toEqual');
});

test('watch events invoke game.watch and post structured answers, or refuse cleanly when absent', async () => {
  const answers = [];
  const p = aPage(true);
  p.game.watch = async ({ query, entity, component }) => ({ ok: true, tick: '12', data: { query, entity, component } });
  await watched(page.subscribe(p.win, p.open, p.tell, async body => answers.push(body)), 'watch subscriber');
  p.opened[0].dispatchEvent(new MessageEvent('watch', { data: JSON.stringify({ id: 'w1', query: 'why', entity: '7', component: 'Water' }) }));
  await sleep(10);
  expect(answers).toEqual([{ id: 'w1', ok: true, tick: '12', data: { query: 'why', entity: '7', component: 'Water' } }]);

  delete p.game.watch;
  p.opened[0].dispatchEvent(new MessageEvent('watch', { data: JSON.stringify({ id: 'w2', query: 'why' }) }));
  await sleep(10);
  expect(answers[1].id).toBe('w2');
  expect(answers[1].ok).toBe(false);
  expect(answers[1].message).toContain('no watch hook');
});
