import assert from 'node:assert/strict';
import { describe, test } from 'bun:test';
import { readFile } from 'node:fs/promises';
import { open, opened, pack, page, refusal, restore, unpack, validName } from '../store.mjs';

describe('the page store interface', () => {
  test('names have the host-independent limits and each refusal names its fix', async () => {
    const rows = (await readFile('game/durable/tests/names.txt', 'utf8')).trimEnd().split('\n');
    for (const row of rows) {
      const [allowed, encoded] = row.split('\t'), name = encoded.replaceAll('\\n', '\n');
      if (allowed === 'yes') assert.equal(validName(name), name);
      else assert.throws(() => validName(name), /E0740:.*fix:/, JSON.stringify(name));
    }
    assert.match(String(refusal('unavailable')), /E0741:.*fix:/);
    assert.match(String(refusal('quota', 8193)), /E0742:.*8193-byte.*fix:/);
  });

  test('restore delegates loading and reconciliation to the session', () => {
    const calls = [];
    restore({ save: [1, 2, 3], resume: { actions: ['right'], contacts: [{ view: 0 }] } }, {
      put: bytes => calls.push(['put', [...bytes]]),
      invoke: name => calls.push(['invoke', name]),
      wasm: { next_tick: () => 9 }, encode: () => [], input: {},
    });
    assert.deepEqual(calls, [
      ['put', [1, 2, 3]],
      ['invoke', 'load'],
      ['invoke', 'resume_live'],
    ]);
  });

  test('keep captures controls and matching settings before awaiting the save, in one blob', async () => {
    const writes = [], held = new Set(['KeyD']), contacts = new Map([[7, { view: 0, position: [10, 20] }]]);
    const storage = {
      status: {}, get: async () => undefined, put: async (name, bytes) => writes.push([name, bytes]),
      drop: async () => {}, close() {}, interruptedPut: async () => {},
    };
    let answer;
    const request = () => new Promise(resolve => { answer = resolve; });
    const kept = await page({ KeyD: 'right' }, { save: 'save', settings: 'settings' }, storage);
    const controls = kept.controls({ request, release() {}, held, contacts, stop() {} });
    const pending = controls.keep();
    await Promise.resolve();
    held.clear(); contacts.clear();
    answer(Uint8Array.of(1, 2, 3));
    await pending;
    assert.equal(writes.length, 1);
    const stored = unpack(writes[0][1]);
    assert.deepEqual(stored.resume.actions, ['right']);
    assert.deepEqual(stored.resume.contacts, [{ view: 0, position: [10, 20] }]);
    assert.deepEqual(stored.resume.settings, { keys: { KeyD: 'right' }, volumes: {} });
    await assert.rejects(controls.keep('settings'), /save and settings names are distinct/);
  });

  test('the settings inside a save win over a separately written older snapshot', async () => {
    const encoded = value => new TextEncoder().encode(JSON.stringify(value));
    const old = encoded({ keys: { KeyA: 'left' }, volumes: { master: 100 } });
    const resume = { actions: [], contacts: [], settings: { keys: { KeyD: 'right' }, volumes: { master: 800 } } };
    const blob = pack(Uint8Array.of(9), resume);
    const storage = {
      status: {}, get: async name => name === 'settings' ? old : blob,
      put: async () => {}, drop: async () => {}, close() {}, interruptedPut: async () => {},
    };
    const kept = await page({}, { save: 'save', settings: 'settings' }, storage);
    assert.deepEqual(kept.keys, { KeyD: 'right' });
    assert.deepEqual(kept.controls({ request() {}, release() {}, held: new Set(), contacts: new Map(), stop() {} }).settings().volumes, { master: 800 });
  });

  async function settingsAfterKeep(seedEmbeddedWins) {
    const blobs = new Map();
    const storage = {
      status: {}, get: async name => blobs.get(name), drop: async name => blobs.delete(name),
      close() {}, interruptedPut: async () => {},
      async put(name, bytes) {
        if (seedEmbeddedWins && name === 'save' && blobs.has(name)) {
          const changed = unpack(bytes).resume.settings;
          blobs.set('settings', new TextEncoder().encode(JSON.stringify(changed)));
          return;
        }
        blobs.set(name, Uint8Array.from(bytes));
      },
    };
    const controls = (await page({ KeyA: 'left' }, { save: 'save', settings: 'settings' }, storage))
      .controls({ request: async () => Uint8Array.of(7, 8, 9), release() {}, held: new Set(), contacts: new Map(), stop() {} });
    await controls.keep();
    await controls.rebind({ KeyD: 'right' });
    await controls.volume('master', 725);
    const relaunched = await page({}, { save: 'save', settings: 'settings' }, storage);
    const settings = relaunched.controls({ request() {}, release() {}, held: new Set(), contacts: new Map(), stop() {} }).settings();
    assert.deepEqual([...relaunched.stored.save], [7, 8, 9]);
    assert.deepEqual(settings, { keys: { KeyD: 'right' }, volumes: { master: 725 } });
  }

  test('a setting changed after a keep survives a reload with the kept save', async () => {
    await settingsAfterKeep(false);
  });

  test('seeded_embedded_settings_always_winning_is_refused', async () => {
    await assert.rejects(settingsAfterKeep(true));
  });

  test('connections close on version change, late success, and failed initialization', async () => {
    const connection = () => ({ closed: 0, close() { this.closed++; }, createObjectStore() {} });
    {
      const db = connection(), request = {}, factory = { open: () => request };
      const result = opened('store', factory);
      request.result = db; request.onsuccess();
      assert.equal(await result, db);
      db.onversionchange();
      assert.equal(db.closed, 1);
    }
    {
      const db = connection(), request = {}, factory = { open: () => request };
      const result = opened('store', factory);
      request.onblocked();
      await assert.rejects(result, /E0741/);
      request.result = db; request.onsuccess();
      assert.equal(db.closed, 1);
    }
    {
      const db = { ...connection(), transaction() { throw Error('initialization failed'); } };
      const request = {}, factory = { open: () => request };
      const result = open({ save: 'save', settings: 'settings', persist: false }, 'store', factory);
      request.result = db; request.onsuccess();
      await assert.rejects(result, /E0741/);
      assert.equal(db.closed, 1);
    }
  });

  test('bad settings and saves are set aside once and leave reset reachable', async () => {
    for (const [badName, bytes] of [['settings', Uint8Array.of(0xff)], ['save', Uint8Array.of(1, 2)]]) {
      const dropped = [];
      const storage = {
        status: {}, get: async name => name === badName ? bytes : undefined,
        put: async () => {}, drop: async name => dropped.push(name), close() {}, interruptedPut: async () => {},
      };
      const kept = await page({ KeyA: 'left' }, { save: 'save', settings: 'settings' }, storage);
      assert.equal(kept.stored, null);
      assert.equal(kept.error.code, 'E0743');
      assert.deepEqual(dropped, [badName]);
      await kept.controls({ request() { throw Error('no game'); }, release() {}, held: new Set(), contacts: new Map(), stop() {} }).forget();
      assert.deepEqual(dropped, [badName]);
      assert.equal(kept.stored, null);
    }
  });

  test('another identity is refused without preventing a fresh start', () => {
    const failure = Object.assign(Error('E0102: save belongs to another identity'), { code: 'E0102' });
    const calls = [];
    const found = restore({ save: [1], resume: {} }, {
      put: () => {}, invoke: name => { calls.push(name); if (name === 'load') throw failure; },
    });
    assert.equal(found, failure);
    assert.deepEqual(calls, ['load']);
  });
});
