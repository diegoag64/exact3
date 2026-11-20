import {mark} from './calibration-hooks.mjs';
import {poolFiles} from './pool-size.mjs';

const options = {sliceBytes: 1024, freezeBytes: 256n, levelRatio: 8n, backpressureBytes: 8n << 20n};
const commits = [
  ['strict-1', 1, true, 8], ['relaxed-1', 1, false, 8],
  ['strict-100', 100, true, 8], ['relaxed-100', 100, false, 8],
  ['strict-large', 2, true, 3500], ['relaxed-tail', 1, false, 8],
];

function row(key, size) {
  return [Uint8Array.of(key >> 8, key & 255), new Uint8Array(size).fill(key % 251 + 1)];
}

function packet(rows) {
  const bytes = new Uint8Array(4 + rows.reduce((size, [key, value]) => size + 8 + key.length + value.length, 0));
  const view = new DataView(bytes.buffer);
  view.setUint32(0, rows.length, true);
  let at = 4;
  for (const [key, value] of rows) {
    view.setUint32(at, key.length, true);
    view.setUint32(at + 4, value.length, true);
    bytes.set(key, at + 8);
    bytes.set(value, at + 8 + key.length);
    at += 8 + key.length + value.length;
  }
  return bytes;
}

function worker(trace) {
  const port = new Worker(trace ? './tests/calibration-worker.mjs' : './worker.mjs', {type: 'module'});
  let id = 0;
  return {
    call(label, op, fields = {}) {
      if (trace) mark('request', label);
      return new Promise((resolve, reject) => {
        port.onerror = ({message}) => reject(Error(message));
        port.onmessage = ({data}) => {
          if (data.id !== id) return reject(Error('out-of-order store reply'));
          if (trace) mark('reply', label, data.ok);
          resolve(data);
        };
        port.postMessage({id: ++id, op, ...fields});
      });
    },
    stop: () => port.terminate(),
  };
}

function accept(reply) {
  // A reply with `preparation` is a pool step refused, which this fixture never meets.
  if (!reply.ok || reply.preparation) {
    throw Error(JSON.stringify(reply, (_, value) => typeof value === 'bigint' ? String(value) : value));
  }
  return reply.value;
}

const unbounded = Uint8Array.of(0, 0, 255, 255, 255, 255);
const openFields = {name: 'calibration', epoch: 1n, options};

function compare(rows, expected) {
  for (const [i, [key, value]] of rows.entries()) {
    const wanted = expected[i];
    if (!wanted || !key.every((byte, j) => byte === wanted[0][j]) ||
        key.length !== wanted[0].length || value.length !== wanted[1].length ||
        !value.every((byte, j) => byte === wanted[1][j])) throw Error(`unexpected row ${i + 1}`);
  }
}

export async function exercise({trace, full, largeTail}) {
  const store = worker(trace);
  const call = async (label, op, fields) => accept(await store.call(label, op, fields));
  const range = label => call(label, 'range', {bytes: unbounded, reverse: false});
  const expected = [];
  const fields = full ? {...openFields, options: {...options, sliceBytes: 32768}} : openFields;
  try {
    const pool = await poolFiles();
    const {storage, durable, made} = accept(await store.call('first-open', 'open', fields));
    if (made !== 2 + pool) throw Error(`the first open made ${made} names for a pool of ${pool}`);
    if (storage !== 'opfs' || durable !== false) throw Error('expected real OPFS with unverified durability');
    for (const [label, count, strict, size] of commits) {
      const length = full && label === 'strict-large' ? 330 : count;
      const rows = Array.from({length}, (_, i) => row(expected.length + i + 1, size));
      await call(label, 'commit', {bytes: packet(rows), strict});
      expected.push(...rows);
    }
    let steps = 0;
    while (await call(`maintain-${++steps}`, 'maintain')) {
      if (steps >= 200) throw Error('rewrite did not settle');
    }
    const dir = await (await navigator.storage.getDirectory()).getDirectoryHandle(openFields.name);
    const present = [];
    for await (const name of dir.keys()) present.push(name);
    // The fixed names of the first open, and no other: the pool made none and removed none.
    const fixed = ['0', '1', ...Array.from({length: pool}, (_, i) => `p${i}`)];
    if (present.sort().join() !== fixed.sort().join()) throw Error(`unexpected names ${present}`);
    const extra = row(expected.length + 1, 8);
    await call('strict-after-publish', 'commit', {bytes: packet([extra]), strict: true});
    expected.push(extra);
    for (const label of ['published', 'recovered']) {
      const rows = await range(label);
      if (rows.length !== expected.length) throw Error(`row count after ${label}: ${rows.length}`);
      compare(rows, expected);
      await call(`close-${label}`, 'close');
      if (label === 'published') await call('reopen', 'open', fields);
    }
    if (largeTail) {
      await call('split-open', 'open', fields);
      // An open takes no pool step, and a store just opened is not at rest. It is settled
      // here, so the two commits are charged nothing and no call of the worker's own
      // follows them: the calls recorded are then the same in every run.
      for (let settle = 0; await call(`split-settle-${++settle}`, 'maintain');) {
        if (settle >= 200) throw Error('the reopened store did not settle');
      }
      const padding = row(expected.length + 1, 8);
      const large = row(expected.length + 2, 1048576);
      await call('split-pad', 'commit', {bytes: packet([padding]), strict: false});
      await call('split-large', 'commit', {bytes: packet([large]), strict: true});
      const value = await call('split-get', 'get', {bytes: large[0]});
      compare([[large[0], value]], [large]);
      await call('split-close', 'close');
    }
    return {steps, rows: expected.length, present, pool};
  } finally { store.stop(); }
}

export async function recover({minimum, maximum}) {
  const store = worker(false);
  try {
    const opened = await store.call('restore', 'open', openFields);
    if (!opened.ok) {
      const {kind, reason = ''} = opened.refusal;
      // A lost name is made again, empty, so a file the manifest names is absent from the pool.
      const missing = kind === 'CannotRecover' &&
        /^(manifest file [01] is missing|missing frozen log|required file bytes are missing)$/.test(reason);
      return {status: missing ? 'missing-file' : 'refused', kind, reason};
    }
    if (opened.value.storage !== 'opfs') throw Error('profile reopened without OPFS');
    const rows = accept(await store.call('range', 'range', {bytes: unbounded, reverse: false}));
    const expected = [];
    for (const [, count, , size] of commits) {
      for (let i = 0; i < count; i++) expected.push(row(expected.length + 1, size));
    }
    expected.push(row(expected.length + 1, 8));
    await store.call('close', 'close').then(accept);
    try { compare(rows, expected); }
    catch (error) { return {status: 'wrong-rows', reason: error.message, rows: rows.length}; }
    if (rows.length < minimum) return {status: 'lost', rows: rows.length};
    if (rows.length > maximum) return {status: 'wrong-rows', rows: rows.length};
    return {status: 'whole', rows: rows.length};
  } finally { store.stop(); }
}
