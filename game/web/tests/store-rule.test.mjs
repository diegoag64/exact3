import assert from 'node:assert/strict';
import { test } from 'bun:test';
import { readFile } from 'node:fs/promises';
import { page } from '../store.mjs';

const config = { save: 'save', settings: 'settings' };
async function host(make = page) {
  const blobs = new Map(), writes = [], requests = [];
  let tick = 2, delay, failure;
  const storage = {
    get: async name => blobs.get(name),
    async put(name, bytes) { if (failure) { const error = failure; failure = null; throw error; } writes.push(name); blobs.set(name, Uint8Array.from(bytes)); },
    drop: async name => blobs.delete(name), close() {}, status: {},
  };
  const launch = async () => {
    const keeper = await make({ KeyA: 'left' }, config, storage);
    const controls = keeper.controls({
      request: async () => {
        requests.push(tick);
        const save = Uint8Array.of(tick);
        if (delay) await delay;
        return save;
      },
      release() {}, held: new Set(), contacts: new Map(), stop() {},
    });
    return { keeper, ...controls };
  };
  return { launch, writes, requests, fail() { failure = Error('write refused'); }, advance() { tick++; }, delay(value) { delay = value; } };
}

async function keptSettings(make = page) {
  const h = await host(make), c = await h.launch();
  await c.keep(); h.advance();
  await c.rebind({ KeyD: 'right' }); await c.volume('master', 725);
  const read = await h.launch();
  assert.deepEqual([...read.keeper.stored.save], [2], 'settings preserve the kept world');
  assert.deepEqual(read.settings(), { keys: { KeyD: 'right' }, volumes: { master: 725 } });
  assert.deepEqual(h.requests, [2], 'settings never request a world capture');
}

test('keep, advance, both settings changes, reload keeps the original world', () => keptSettings());

async function forgotten(make = page, discard = false) {
  const h = await host(make), c = await h.launch();
  await c.volume('master', 425); await c.keep();
  await (discard ? c.keeper.discard() : c.forget());
  let read = await h.launch();
  assert.equal(read.keeper.stored, null, 'forget removes the kept world');
  assert.equal(read.settings().volumes.master, 425, 'forget preserves settings');
  await c.volume('master', 725);
  read = await h.launch();
  assert.equal(read.keeper.stored, null, 'settings cannot restore a forgotten world');
  assert.equal(read.settings().volumes.master, 725);
}

test('keep, forget, volume, reload retains settings and a fresh world', () => forgotten());
test('discard also clears the committed world', () => forgotten(page, true));
test('settings with no keep reopen with a fresh world', async () => {
  const h = await host(), c = await h.launch(); h.advance();
  await c.rebind({ KeyD: 'right' }); await c.volume('master', 725);
  const read = await h.launch();
  assert.equal(read.keeper.stored, null);
  assert.deepEqual(read.settings(), { keys: { KeyD: 'right' }, volumes: { master: 725 } });
  assert.deepEqual(h.requests, []);
});

async function flight(make = page) {
  const h = await host(make), c = await h.launch();
  let finish;
  h.delay(new Promise(resolve => { finish = resolve; }));
  const keep = c.keep();
  await Promise.resolve(); await Promise.resolve();
  let acknowledged = false;
  const volume = c.volume('master', 725).then(() => { acknowledged = true; });
  for (let i = 0; i < 10; i++) await Promise.resolve();
  const early = acknowledged;
  finish(); await Promise.all([keep, volume]);
  const read = await h.launch();
  assert.equal(read.settings().volumes.master, 725, 'a delayed keep cannot lose an acknowledged setting');
  assert.equal(early, false, 'a setting waits for the earlier keep to finish');
  assert.deepEqual([...read.keeper.stored.save], [2]);
}

test('a volume asked during a delayed keep commits after it', () => flight());
test('two keeps and a setting asked in one turn commit in that order', async () => {
  const h = await host(), c = await h.launch();
  await Promise.all([c.keep(), c.keep(), c.volume('master', 725)]);
  const read = await h.launch();
  assert.deepEqual(h.writes, ['save', 'save', 'save']);
  assert.deepEqual(h.requests, [2, 2]);
  assert.deepEqual([...read.keeper.stored.save], [2]);
  assert.equal(read.settings().volumes.master, 725);
});

for (const operation of ['keep', 'volume', 'rebind', 'forget']) {
  test(`a refused ${operation} preserves committed state and the queue remains usable`, async () => {
    const h = await host(), c = await h.launch();
    await c.keep(); h.advance(); h.fail();
    const failed = operation === 'volume' ? c.volume('master', 425)
      : operation === 'rebind' ? c.rebind({ KeyD: 'right' }) : c[operation]();
    const next = c.volume('master', 725);
    await assert.rejects(failed, /write refused/); await next;
    const read = await h.launch();
    assert.deepEqual([...read.keeper.stored.save], [2]);
    assert.deepEqual(read.settings(), { keys: { KeyA: 'left' }, volumes: { master: 725 } });
    await c.forget();
    assert.equal((await h.launch()).keeper.stored, null);
  });
}

test('a refused capture leaves the queue usable', async () => {
  const h = await host(), c = await h.launch();
  h.delay(Promise.reject(Error('capture refused')));
  const keep = c.keep(), setting = c.volume('master', 725);
  await assert.rejects(keep, /capture refused/); await setting;
  assert.equal((await h.launch()).keeper.stored, null);
  h.delay(null); await c.keep();
  assert.equal((await h.launch()).settings().volumes.master, 725);
});

async function mutated(...edits) {
  let source = await readFile(new URL('../store.mjs', import.meta.url), 'utf8');
  for (const [before, after] of edits) {
    assert(source.includes(before), 'the seed changes the implementation');
    source = source.replace(before, after);
  }
  return new Function(source.replace(/^export (default )?/gm, '') + '; return page;')();
}

test('seeded settings capturing the current world are refused', async () => {
  const make = await mutated(['await write(stored, next);',
    "await write({ save: Uint8Array.from(await request('save')), resume: snapshot(held, contacts) }, next);"]);
  await assert.rejects(keptSettings(make), /settings preserve the kept world/);
});

test('seeded keep committing stale settings after a newer setting is refused', async () => {
  const make = await mutated(
    ['const done = tail.then(operation);', 'const done = Promise.resolve().then(operation);'],
    ['await write({ save, resume }, settings(), name);', 'await write({ save, resume }, resume.settings, name);']);
  await assert.rejects(flight(make), /delayed keep cannot lose an acknowledged setting/);
});

test('seeded forget retaining the cached world is refused', async () => {
  const make = await mutated(['if (name === config.save) stored = world;', 'if (name === config.save && world) stored = world;']);
  await assert.rejects(forgotten(make), /settings cannot restore a forgotten world/);
});
