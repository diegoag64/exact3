import {poolFiles, builtRate} from './pool-size.mjs';
import {ownCases} from './own-cases.mjs';
import {readAndLeft, refusedOpens} from './open-cases.mjs';
import {queueCases} from './queue-cases.mjs';
import {freshCases} from './fresh-cases.mjs';

const same = (actual, wanted, reason) => {
  const json = value => JSON.stringify(value, (_, item) => {
    if (typeof item === 'bigint') return `${item}n`;
    if (item instanceof Uint8Array) return [...item];
    if (item && typeof item === 'object' && !Array.isArray(item)) {
      return Object.fromEntries(Object.keys(item).sort().map(key => [key, item[key]]));
    }
    return item;
  });
  if (json(actual) !== json(wanted)) throw Error(`${reason}: ${json(actual)} != ${json(wanted)}`);
};

const base = new URL('../', import.meta.url);
const development = base.pathname === '/dev/';
const storeName = name => `${development ? 'development' : 'release'}-${name}`;

// Each name a worker asked its directory to make or remove, as the worker reported it
// before it called. `late` holds those made after an open of that directory was answered.
const names = {made: 0, removed: [], late: [], handed: 0, emptied: 0, opened: new Set()};

// A module's calls as their letters, each run of one letter as the letter and its length.
const summary = log => log.replace(/(.)\1+/g, (run, letter) => `${letter}${run.length}`).slice(-400);

// A worker that answers nothing for `quiet` ms with a request pending fails its case with
// what was pending and what it answered last: a hang is a failure with its log.
function worker(seed, quiet = 120000) {
  // The shipped worker with its name operations counted, or the seeded worker, which counts too.
  const path = seed === undefined ? 'tests/counting-worker.mjs' : `tests/seed-worker.mjs?seed=${seed}`;
  const port = new Worker(new URL(path, base), {type: 'module'});
  const pending = new Map(), journal = [];
  let serial = 0, watch;
  const failed = reason => {
    for (const {reject} of pending.values()) reject(Error(reason));
    pending.clear();
  };
  const watched = () => {
    clearTimeout(watch);
    if (pending.size) watch = setTimeout(() => failed(`the worker answered nothing for ${quiet} ms with ${pending.size} requests pending (${[...pending.values()].slice(0, 8).map(({op}) => op)}) after ${journal.slice(-12)}`), quiet);
  };
  port.onerror = event => failed(event.message);
  port.onmessage = ({data}) => {
    if (data.names) {
      const {made, removed, directory, handed, emptied} = data.names;
      if (handed || emptied) names[handed ? 'handed' : 'emptied']++;
      else if (removed !== undefined) names.removed.push(`${directory}/${removed}`);
      else if (names.opened.has(directory)) names.late.push(`${directory}/${made}`);
      else names.made++;
      return;
    }
    const {resolve, opening, op} = pending.get(data.id);
    pending.delete(data.id);
    if (journal.push(`${op} ${data.ok ? 'ok' : data.refusal?.kind}`) > 64) journal.splice(0, 32);
    watched();
    if (opening && data.ok) names.opened.add(opening);
    resolve(data);
  };
  return {
    send(op, fields = {}) {
      const id = ++serial;
      return new Promise((resolve, reject) => {
        const message = {id, op, ...fields};
        if (fields.name !== undefined) message.name = storeName(fields.name);
        pending.set(id, {resolve, reject, op, opening: op === 'open' && message.name});
        port.postMessage(message, message.bytes ? [message.bytes.buffer] : []);
        watched();
      });
    },
    async call(op, fields) {
      const reply = await this.send(op, fields);
      if (!reply.ok) {
        const {kind, reason} = reply.refusal;
        throw Error(`${op} refused: ${kind} ${reason ?? ''}`);
      }
      return reply.value;
    },
    stop() {
      clearTimeout(watch);
      port.terminate();
      for (const {resolve} of pending.values()) resolve({aborted: true});
      pending.clear();
    },
  };
}

function packet(length, encode) {
  const buffer = new Uint8Array(length);
  const view = new DataView(buffer.buffer);
  let at = 0;
  const number = value => { view.setUint32(at, value, true); at += 4; };
  const raw = bytes => { buffer.set(bytes, at); at += bytes.length; };
  const sized = bytes => { number(bytes.length); raw(bytes); };
  encode({number, raw, sized, byte: value => { buffer[at++] = value; }});
  same(at, length, 'packet length');
  return buffer;
}

function batch(edits) {
  return packet(4 + edits.reduce((n, [key, value]) => n + 8 + key.length + (value?.length ?? 0), 0),
    ({number, raw}) => {
      number(edits.length);
      for (const [key, value] of edits) {
        number(key.length);
        number(value?.length ?? 0xffffffff);
        raw(key);
        if (value !== null) raw(value);
      }
    });
}

function keyPacket(keys) {
  return packet(4 + keys.reduce((n, key) => n + 4 + key.length, 0), ({number, sized}) => {
    number(keys.length);
    keys.forEach(sized);
  });
}

function rangePacket(lo = [0], hi = [0], limit = 0xffffffff) {
  return packet(6 + (lo[1] ? 4 + lo[1].length : 0) + (hi[1] ? 4 + hi[1].length : 0),
    ({byte, sized, number}) => {
      for (const [tag, key] of [lo, hi]) {
        byte(tag);
        if (key) sized(key);
      }
      number(limit);
    });
}

function range(store, limit, options = {}) {
  return store.call('range', {bytes: rangePacket([0], [0], limit), reverse: false, ...options});
}

function get(store, key) { return store.call('get', {bytes: Uint8Array.from(key)}); }
function commit(store, edits, strict = true) { return store.call('commit', {bytes: batch(edits), strict}); }

const small = {sliceBytes: 1024, freezeBytes: 256n, levelRatio: 8n, backpressureBytes: 8n << 20n};
const open = (store, name, epoch = 1n, options) => store.call('open', {name, epoch, options});
const row = (key, value = key) => [[key], [value]];

async function dir(name) {
  return (await navigator.storage.getDirectory()).getDirectoryHandle(storeName(name));
}
const UNIT = 4096;
const POOL = await poolFiles();
const unitHead = [0x45, 0x78, 0x50, 0x46, 0x0d, 0x0a, 0x1a, 0, 1, 0, 0, 0];

// A pool file's unit, written out from LLP 1172.026.004.000 §1.
function unit(number) {
  const bytes = new Uint8Array(UNIT);
  bytes.set(unitHead);
  const view = new DataView(bytes.buffer);
  view.setUint32(12, number, true);
  view.setUint32(16, crc32c(bytes.subarray(0, 16)), true);
  return bytes;
}

// The directory as the text lays it out: the two slots and each numbered file a pool file
// holds, as [number, bytes, name] in number order, and the names of the free pool files.
async function pool(name) {
  const held = [], free = [];
  for await (const [file, entry] of (await dir(name)).entries()) {
    const bytes = new Uint8Array(await (await entry.getFile()).arrayBuffer());
    const number = bytes.length >= UNIT ? new DataView(bytes.buffer).getUint32(12, true) : 0;
    if (file[0] !== 'p') held.push([Number(file), [...bytes], file]);
    else if (bytes.length >= UNIT && unit(number).every((byte, i) => bytes[i] === byte)) held.push([number, [...bytes.subarray(UNIT)], file]);
    else free.push(file);
  }
  return {held: held.sort((a, b) => a[0] - b[0]), free: free.sort()};
}
async function listing(name) {
  return (await pool(name)).held.map(([number]) => number);
}
async function image(name) {
  return (await pool(name)).held.map(([number, bytes]) => [number, bytes]);
}
// A numbered file no store wrote, in a free pool file, while no worker holds the directory.
async function plant(name, number, bytes) {
  const entry = await (await dir(name)).getFileHandle((await pool(name)).free[0]);
  const output = await entry.createWritable();
  await output.write(unit(number));
  await output.write(bytes);
  await output.close();
}

async function named(store, name, expected, storage) {
  const info = await open(store, name);
  same(info.storage, storage, 'opened storage');
  same(info.durable, false, 'namespace durability');
  if (storage === 'opfs') {
    same(info.persisted, await navigator.storage.persisted(), 'persisted report');
    if (typeof info.allowance !== 'bigint' || info.allowance <= 0n) throw Error('missing storage allowance');
  } else {
    same(info.persisted, false, 'volatile persistence');
    same(info.allowance, null, 'volatile allowance');
  }
  same((await store.call('space')).allowance, info.allowance, 'space allowance');
  const malformed = batch([row(42), row(43)]).slice(0, -1);
  same((await store.send('commit', {bytes: malformed, strict: true})).refusal.kind, 'HostFailure', 'truncated packet refused');
  same(await get(store, [42]), null, 'truncated packet prefix absent');
  let accepted = 0;
  let refused = 0;
  for (const entry of expected) {
    const {op, strict, reverse, lo, hi, limit, stopAfter, keys, key, largeValue} = entry;
    const edits = largeValue === undefined ? entry.edits : [[key, new Uint8Array(largeValue).fill(55)], [key, null]];
    const bytes = op === 'commit' ? batch(edits) : op === 'range' ? rangePacket(lo, hi, limit)
      : op === 'get' ? Uint8Array.from(key) : keyPacket(keys);
    const reply = await store.send(op, {bytes, strict, reverse, stopAfter: stopAfter ?? undefined});
    if (entry.refusal) {
      same(reply.refusal, entry.refusal, `named ${op} refusal`);
      refused++;
    } else {
      same(reply.ok, true, `named ${op} accepted`);
      same(reply.value, entry.value, `named ${op} answer`);
      accepted++;
    }
  }
  if (accepted < 24 || refused < 7) throw Error(`named floor: ${accepted} accepted, ${refused} refused`);
  same(await store.call('backpressure_count'), 0n, 'no backpressure acknowledgements');
  await store.call('close');
  return {accepted, refused};
}

async function refusalImages(name, store) {
  await open(store, name);
  await commit(store, [row(1)]);
  const before = await image(name);
  const refusal = await store.send('commit', {strict: true, bytes: batch([row(2), [[], null]])});
  same(refusal.refusal, {kind: 'KeyOutOfBounds', bytes: 0}, 'invalid commit refusal fields');
  same(await image(name), before, 'refused batch changed numbered files');
  await store.call('close');
  await plant(name, 40, Uint8Array.of(7));
  same((await store.send('open', {name, epoch: 0n})).refusal,
    {kind: 'Superseded', duringRepair: false, requested: 0n, recorded: 1n}, 'lower epoch refusal');
  same(await listing(name), [...before.map(([number]) => number), 40], 'lower epoch removed debris');
}

async function reopen(name, seed, kill) {
  const first = worker(seed), second = worker();
  try {
    await open(first, name);
    await commit(first, [row(1)]);
    if (!kill) await first.call('close');
    first.stop();
    await retryOpen(second, name, 1n);
    same(await get(second, [1]), [1], 'reopen lost an acknowledged strict row');
    await second.call('close');
  } finally { first.stop(); second.stop(); }
}

async function retryOpen(store, name, epoch) {
  const deadline = performance.now() + 4000;
  for (;;) {
    const reply = await store.send('open', {name, epoch});
    if (reply.ok) return reply.value;
    if (reply.refusal.kind !== 'Busy' || performance.now() > deadline) {
      throw Error(`reopen refused: ${reply.refusal.kind} ${reply.refusal.reason ?? ''}`);
    }
    await new Promise(resolve => setTimeout(resolve, 10));
  }
}

async function burst(name, instrumented) {
  const first = worker(instrumented ? 'none' : undefined);
  const second = worker(), third = worker();
  try {
    await open(first, name);
    await commit(first, [row(1)]);
    const pending = [];
    for (let key = 2; key <= 10; key++) {
      // The development worker acknowledges a barrier at the middle of a queued burst.
      // Release partitions the burst at that acknowledgement instead of a test hook.
      if (!instrumented && key === 6) break;
      pending.push(first.send('commit', {bytes: batch([row(key)]), strict: key === 10, hold: key >= 6}));
    }
    const replies = await Promise.all(pending.slice(0, instrumented ? 5 : 4));
    if (replies.slice(0, 4).some(reply => !reply.ok) || (instrumented && !replies[4].held)) throw Error('burst barrier');
    first.stop();
    await retryOpen(second, name, 1n);
    const saved = await range(second);
    same(saved[0], row(1), 'interrupted burst lost prior strict row');
    for (let i = 0; i < saved.length; i++) same(saved[i], row(i + 1), 'interrupted burst was not a prefix');
    if (saved.length > 5) throw Error('worker committed past the abort barrier');
    await Promise.all(Array.from({length: 8}, (_, i) => commit(second, [row(i + 2)], false)));
    await commit(second, [row(10)]);
    second.stop();
    await retryOpen(third, name, 2n);
    same(await range(third), Array.from({length: 10}, (_, i) => row(i + 1)), 'strict burst did not cover relaxed commits');
    await third.call('close');
  } finally { first.stop(); second.stop(); third.stop(); }
}

async function settle(store, reason, limit = 2000) {
  const times = [];
  for (let i = 0; i < limit; i++) {
    const start = performance.now();
    const more = await store.call('maintain');
    times.push(performance.now() - start);
    if (!more) {
      times.sort((a, b) => a - b);
      const at = p => times[Math.ceil(times.length * p) - 1];
      return {steps: times.length, p50: at(.5), p95: at(.95), p99: at(.99), peak: at(1)};
    }
  }
  throw Error(reason);
}

async function cycle(name, seed) {
  const store = worker(seed);
  try {
    await open(store, name, 1n, small);
    for (let i = 1; i <= 25; i++) await commit(store, [row(i)]);
    const result = await settle(store, 'needed file was never opened', 100);
    // The first log is taken back, and the next log, the run and two files ahead are held.
    const names = await listing(name);
    if (names.includes(2)) throw Error('finished file was never removed');
    same(names, [0, 1, 3, 4, 5, 6], 'the files held after a cycle');
    same((await store.call('space')).reclaimable, 0n, 'space still charges reclaimed files');
    same(await range(store), Array.from({length: 25}, (_, i) => row(i + 1)), 'published run rows');
    await store.call('close');
    await open(store, name, 1n, small);
    same(await range(store), Array.from({length: 25}, (_, i) => row(i + 1)), 'reopened run rows');
    same(await store.call('get_many', {bytes: keyPacket([[4], [1], [26], [4]])}),
      [[4], [1], null, [4]], 'reopened batch answers in query order');
    await store.call('close');
    return result.steps;
  } finally { store.stop(); }
}

async function inventory(name, seed) {
  const store = worker(seed);
  try {
    await open(store, name);
    await commit(store, [row(1)]);
    await store.call('close');
    await plant(name, 20, Uint8Array.of(31));
    await open(store, name);
    await settle(store, 'the pool never took back what the open found');
    if ((await listing(name)).includes(20)) throw Error('inventory omitted a numbered file');
    same(await get(store, [1]), [1], 'inventory reclamation lost a row');
    await store.call('close');
  } finally { store.stop(); }
}

async function writer(name, seed) {
  const first = worker(), second = worker(seed);
  try {
    await open(first, name, 5n);
    await commit(first, [row(1)]);
    const refused = await second.send('open', {name, epoch: 6n});
    if (refused.ok) throw Error('second worker obtained a writer');
    same(refused.refusal, {kind: 'Busy', duringRepair: false}, 'second worker busy');
    same((await second.send('destroy', {name})).refusal, {kind: 'Busy'}, 'destroy busy');
    await commit(first, [row(2)]);
    first.stop();
    await retryOpen(second, name, 6n);
    await commit(second, [row(3)]);
    same(await range(second), [row(1), row(2), row(3)], 'takeover preserved the first writer');
    await second.call('close');
    await second.call('destroy', {name});
    same(await listing(name), [0, 1], 'destroy left old numbered data files');
    await open(second, name, 0n);
    same(await range(second), [], 'destroy then open as new');
    await commit(second, [row(7)]);
    same(await get(second, [7]), [7], 'new store after destroy');
    await second.call('close');
  } finally { first.stop(); second.stop(); }
}

// LLP 1172.026.004 §2, one writer: a superseded handle acknowledges nothing and its
// commit leaves no part of its batch. A browser gives one worker a file's handle at a
// time, so the first writer's handles go before the second opens; `resume` gives them
// back once the second has closed, which is when the first can read the recorded epoch.
async function superseded(name, seed, resume) {
  const first = worker(seed), second = worker(), third = worker();
  const lost = [row(9), row(1, 90)];
  let claims = 0;
  const rows = async (store, count, reason) => {
    same(await range(store), Array.from({length: count}, (_, i) => row(i + 1)), reason);
    same(await get(store, [9]), null, `${reason}: the refused batch is present`);
    claims++;
  };
  try {
    same((await open(first, name, 1n)).storage, 'opfs', 'first writer over the origin files');
    await commit(first, [row(1)]);
    const contended = await second.send('open', {name, epoch: 2n});
    const twoHandles = contended.ok;
    if (!twoHandles) {
      same(contended.refusal, {kind: 'Busy', duringRepair: false}, 'second writer while the first holds its handles');
      await first.call('park');
      same((await open(second, name, 2n)).storage, 'opfs', 'second writer over the origin files');
    }
    await commit(second, [row(2)]);
    await commit(second, [row(3)], false);
    const returned = resume && !twoHandles;
    if (returned) {
      await commit(second, [row(4)]);
      await second.call('close');
      await first.call('unpark', {name});
    }
    const before = await image(name);
    // Without handles the first writer cannot read the recorded epoch. Its host says that
    // it could not read, and a refused commit prepares no file.
    const refusals = [];
    for (const attempt of ['next', 'later']) {
      const reply = await first.send('commit', {bytes: batch(lost), strict: true});
      if (reply.ok) throw Error('a superseded writer was acknowledged');
      if (returned || twoHandles) {
        same(reply.refusal, {kind: 'Superseded', requested: 1n, recorded: 2n}, `the superseded writer's ${attempt} strict commit`);
      } else {
        same(reply.refusal.kind, 'HostFailure', `the ${attempt} strict commit of a writer without handles`);
      }
      refusals.push(reply.refusal.kind);
      same(await image(name), before, `the superseded writer's ${attempt} commit changed or prepared a file`);
      claims++;
    }
    same([await get(first, [1]), await get(first, [9])], [[1], null], 'the refused batch reached the first writer');
    if (!returned) {
      await commit(second, [row(4)]);
      await rows(second, 4, 'the second writer while the first is refused');
      await second.call('close');
    }
    first.stop();
    await retryOpen(second, name, 2n);
    await rows(second, 4, 'the second writer returning');
    await second.call('close');
    await open(third, name, 3n);
    await rows(third, 4, 'a third writer');
    await commit(third, [row(5)]);
    await third.call('close');
    const settled = await image(name);
    same((await third.send('open', {name, epoch: 1n})).refusal,
      {kind: 'Superseded', duringRepair: false, requested: 1n, recorded: 3n}, 'the first epoch opening again');
    same(await image(name), settled, 'a fenced open changed a file');
    await open(third, name, 3n);
    await rows(third, 5, 'the third writer returning');
    await third.call('close');
    return {twoHandles, refusals, claims};
  } finally { first.stop(); second.stop(); third.stop(); }
}

async function coldWriters() {
  const stores = [worker(), worker()];
  try {
    const replies = await Promise.all(stores.map(store => store.send('open', {name: 'cold', epoch: 1n})));
    const first = replies.findIndex(reply => reply.ok);
    if (first < 0 || replies[1 - first].ok) throw Error('cold open must claim exactly one writer');
    same(replies[1 - first].refusal, {kind: 'Busy', duringRepair: false}, 'cold contender is busy');
    await stores[first].call('close');
    await open(stores[1 - first], 'cold', 2n);
    await stores[1 - first].call('close');
  } finally { stores.forEach(store => store.stop()); }
}

async function interruptedDestroy() {
  const store = worker(), destroyer = worker('cleanup');
  try {
    await open(store, 'cleanup', 1n);
    await commit(store, [row(1)]);
    await store.call('close');
    const reply = await destroyer.send('destroy', {name: 'cleanup'});
    same(reply.ok, true, 'destroy reported a refusal after publishing the tombstone');
    same(reply.preparation?.kind, 'HostFailure', 'destroy cleanup refusal');
    same(await listing('cleanup'), [0, 1, 2, 3, 4], 'interrupted removal left old names');
    await open(store, 'cleanup', 0n);
    same(await range(store), [], 'interrupted cleanup resurrected destroyed rows');
    same((await listing('cleanup')).includes(2), false, 'reopen removed old log after interrupted destroy');
    await store.call('close');
  } finally { store.stop(); destroyer.stop(); }
}

async function eof(name, seed = 'none') {
  const store = worker(seed);
  try {
    const {read, wrote, eof, empty, buffer} = await store.call('probe', {name});
    same(wrote, 0, 'file probe write');
    same(read, 0, 'file probe exact read');
    same(buffer.subarray(2, 4), [11, 22], 'file probe offset');
    same(eof, -2, 'read past end was accepted');
    same(empty, -2, 'empty read past end was accepted');
  } finally { store.stop(); }
}

async function rejections(name, store) {
  const root = await navigator.storage.getDirectory();
  const directory = await root.getDirectoryHandle(storeName(name), {create: true});
  const unknown = await directory.getFileHandle('foreign', {create: true});
  same((await store.send('open', {name, epoch: 1n})).refusal, {kind: 'NotAByteStore', duringRepair: false}, 'foreign file');
  same((await unknown.getFile()).size, 0, 'foreign file unchanged');
  await directory.removeEntry('foreign');
  // A numbered name is the layout before the pool, and negative/fractional names are foreign.
  for (const [label, list] of [['alone', ['2', '-1', '0.5', '1.5', '-Infinity', 'p0.5']], ['alongside', ['-1', '0.5', '1.5', '-Infinity', 'p0.5']]]) {
    for (const bad of list) {
      await directory.getFileHandle(bad, {create: true});
      same((await store.send('open', {name, epoch: 1n})).refusal, {kind: 'NotAByteStore', duringRepair: false}, `open ${label} ${bad}`);
      same((await store.send('destroy', {name})).refusal, {kind: 'NotAByteStore'}, `destroy ${label} ${bad}`);
      await directory.removeEntry(bad);
    }
    if (label === 'alone') { await open(store, name); await commit(store, [row(1)]); await store.call('close'); }
  }
  await directory.removeEntry((await pool(name)).held.find(([number]) => number === 2)[2]);
  const result = await store.send('open', {name, epoch: 1n});
  same(result.refusal.kind, 'CannotRecover', 'missing live file refuses');
  same((await listing(name)).includes(2), false, 'refused open created a replacement live file');
}

function crc32c(bytes) {
  let crc = -1;
  for (const byte of bytes) {
    crc ^= byte;
    for (let bit = 0; bit < 8; bit++) crc = (crc >>> 1) ^ (0x82f63b78 & -(crc & 1));
  }
  return ~crc >>> 0;
}

async function changeFile(name, number, change) {
  const [, held, file] = (await pool(name)).held.find(([held]) => held === number);
  const bytes = Uint8Array.from(held);
  const next = change(bytes, new DataView(bytes.buffer));
  const output = await (await (await dir(name)).getFileHandle(file)).createWritable();
  if (file[0] === 'p') await output.write(unit(number));
  await output.write(next);
  await output.close();
}

async function formatRefusal(store, name, shortSlots) {
  await open(store, name, 1n, small);
  await commit(store, Array.from({length: 40}, (_, i) => row(i + 1)));
  if (!shortSlots) await settle(store, 'format case never published its run');
  await store.call('close');
  // The count of logs follows the list of runs, and the first commit follows the logs.
  const end = view => {
    const logs = 40 + 16 * view.getUint32(36, true);
    return logs + 12 + view.getUint32(logs, true) * 4;
  };
  if (shortSlots) {
    for (const slot of [0, 1]) {
      await changeFile(name, slot, (bytes, view) => bytes.slice(0, end(view) + 4));
    }
  } else {
    const slots = (await image(name)).slice(0, 2).map(([slot, bytes]) =>
      [slot, new DataView(Uint8Array.from(bytes).buffer)]);
    const [slot, selected] = slots[Number(slots[1][1].getBigUint64(16, true) > slots[0][1].getBigUint64(16, true))];
    if (selected.getUint32(36, true) === 0) throw Error('format case has no run to damage');
    const run = selected.getUint32(40, true);
    let footerCrc;
    await changeFile(name, run, (bytes, view) => {
      const footer = bytes.length - 40;
      view.setUint16(footer + 18, 0, true);
      footerCrc = crc32c(bytes.subarray(footer, footer + 36));
      view.setUint32(footer + 36, footerCrc, true);
      return bytes;
    });
    await changeFile(name, slot, (bytes, view) => {
      view.setUint32(52, footerCrc, true);
      view.setUint32(end(view), crc32c(bytes.subarray(0, end(view))), true);
      return bytes;
    });
  }
  const before = await image(name);
  const result = await store.send('open', {name, epoch: 2n});
  same(result.refusal?.kind, 'CannotRecover', `${name} format fixture refused`);
  same(result.refusal.duringRepair, false, 'obsolete format refused before repair');
  same(await image(name), before, 'refused format left its files unchanged');
}

async function batchViews(name, seed) {
  const store = worker(seed);
  try {
    await open(store, name);
    await commit(store, [[[2], []]]);
    same(await store.call('get_many', {bytes: keyPacket([[1], [2]])}), [null, []], 'batch missing and empty answers');
    await store.call('close');
  } finally { store.stop(); }
}

// A pool of four files. The store's first freeze asks for a fifth numbered file, which is
// answered busy and makes no name. The take-back after the publish frees a pool file, the
// hand-out goes through, and the store's rows are whole.
async function bounded(name, seed) {
  const store = worker(seed);
  try {
    const opened = await store.send('open', {name, epoch: 1n, options: small});
    same([opened.ok, opened.value.made, opened.preparation], [true, 6, undefined], 'a first open over a pool of four');
    let busy = 0;
    const send = async (op, fields) => {
      const reply = await store.send(op, fields);
      if (!reply.ok) throw Error(`${op} refused: ${reply.refusal.kind}`);
      if (reply.preparation?.kind === 'Busy') busy++;
      return reply.value;
    };
    for (let i = 1; i <= 25; i++) await send('commit', {bytes: batch([row(i)]), strict: true});
    for (let steps = 0; await send('maintain'); steps++) {
      if (steps > 200) throw Error('the pool at its bound never settled');
    }
    if (!busy) throw Error('the pool at its bound was never busy');
    same(await range(store), Array.from({length: 25}, (_, i) => row(i + 1)), 'rows over a pool at its bound');
    same(await listing(name), [0, 1, 3, 4, 5, 6], 'the pool at its bound did not recover after the take-back');
    await store.call('close');
    const {held, free} = await pool(name);
    same([held.length, free], [6, []], 'the six names of a pool of four');
    same((await open(store, name, 1n, small)).made, 0, 'names made at a later open');
    same(await range(store), Array.from({length: 25}, (_, i) => row(i + 1)), 'rows reopened over a pool at its bound');
    await store.call('close');
    return busy;
  } finally { store.stop(); }
}

// What an open does when the browser has lost a name (LLP 1172.026.004.000 §1). A lost slot
// refuses, since it may have held the newer manifest. A lost pool file that was free is
// made again and the store opens whole. Every name lost is a new store.
async function lostNames(store) {
  const fresh = async (name, lose) => {
    await open(store, name);
    await commit(store, [row(1)]);
    await store.call('close');
    const directory = await dir(name), before = await pool(name);
    for (const lost of lose(before)) await directory.removeEntry(lost);
    const after = (await pool(name)).held.length + (await pool(name)).free.length;
    const reply = await store.send('open', {name, epoch: 1n});
    return {reply, made: (await pool(name)).held.length + (await pool(name)).free.length - after};
  };
  for (const slot of ['0', '1']) {
    const {reply, made} = await fresh(`lost-slot-${slot}`, () => [slot]);
    same(reply.refusal, {kind: 'CannotRecover', duringRepair: false, reason: `manifest file ${slot} is missing`}, `slot ${slot} lost`);
    same(made, 0, 'an open refused for a lost slot made a name');
  }
  let lost;
  const free = await fresh('lost-free', ({free}) => [lost = free[0]]);
  same([free.reply.ok, free.reply.value.made, free.reply.value.fresh, free.made], [true, 1, false, 1], 'a lost free pool file is made again');
  same(await get(store, [1]), [1], 'a lost free pool file lost a row');
  await store.call('close');
  const all = await fresh('lost-all', ({held, free}) => [...held.map(([, , file]) => file), ...free]);
  same([all.reply.ok, all.reply.value.made, all.reply.value.fresh], [true, 2 + POOL, true], 'every name lost opens as a new store');
  same(await range(store), [], 'the known exposure: a store whose names are all lost opens empty');
  await store.call('close');
  return lost;
}

// The allowance (LLP 1172.026.004 §5) on an origin whose quota the page sets and which
// charges every byte. The stated allowance leaves out the unit of every pool file, so no
// call the store admits meets the quota. A quota raised after a refusal is seen.
async function quota(name, seed, between) {
  const store = worker(seed);
  const put = async key => (await store.send('commit', {bytes: batch(edits(key, 1, contents(9))), strict: true}));
  try {
    // The store's own 57,232 bytes of room, and the browser's charge for the pool's units.
    const limit = 57_232 + POOL * UNIT;
    await store.call('quota', {limit});
    const {allowance} = await open(store, name, 1n);
    if (seed === 'quota') same(allowance, BigInt(limit - POOL * UNIT), 'the allowance leaves out the unit of each pool file');
    // The test worker counts each write it refused for the quota.
    const met = async reason => {
      if (await store.call('quota')) throw Error(`an admitted call met the ${reason}`);
    };
    let accepted = 0, key = 0;
    for (let attempts = 0; ; attempts++) {
      if (attempts > 5000) throw Error('the quota was never reached');
      const reply = await put(key);
      if (reply.ok) { accepted++; key++; continue; }
      await met('quota');
      if (reply.refusal.kind === 'Full') break;
      if (reply.refusal.kind !== 'Busy') throw Error(`a put under the quota was refused: ${reply.refusal.kind} ${reply.refusal.reason ?? ''}`);
      try { await settle(store, 'maintenance under the quota never settled'); }
      catch (error) { await met('quota'); throw error; }
    }
    if (accepted < 40) throw Error(`quota floor: ${accepted} puts accepted`);
    await store.call('quota', {limit: 4 * limit});
    // An accepted call that is no commit, a second after the last read, reads the figure
    // again after its reply.
    if (between) {
      await store.call('clock', {add: 1000});
      await store.call('maintain');
      if (!(await put(key)).ok) throw Error('a raised quota was not read between calls');
    }
    // The refused put read the figure again after its reply. The next one asks the host.
    const raised = [(await put(key)).ok, (await put(key)).ok];
    if (!raised[1]) throw Error('a raised quota was never seen');
    await met('raised quota');
    await store.call('close');
    return accepted;
  } finally { store.stop(); }
}

// When the worker reads its allowance (INTERFACE.md, "Sequencing"): at open; awaited after
// a refusal; and after another reply only when the last read is a second old, never after
// an accepted commit's. `real` runs the browser's own estimate; the other legs run an
// origin the page sets. The clock is the page's in each: `ownRead` runs the browser's.
async function allowanceReads(name, seed, real) {
  const store = worker(seed);
  const put = key => store.send('commit', {bytes: batch(edits(key, 1, contents(9))), strict: true});
  const commits = 64, other = 10_000;
  try {
    if (!real) await store.call('quota', {limit: 1 << 20});
    // The worker's clock is the test's from before the open, and its rest is held: a read
    // on a commit's path is counted against a clock that stands still, whatever the run takes.
    await store.call('rest');
    await store.call('clock', {add: 0});
    await store.call('reads');
    await open(store, name, 1n);
    const opened = (await store.call('reads', {commits})).started;
    if (opened < 1) throw Error('the allowance was not read at open');
    // The contract's cadence: one maintenance call after each commit. The page posts the
    // whole run at once, so until the last commit is answered one is queued or under way.
    const run = await Promise.all(Array.from({length: commits}, (_, key) => [put(key), store.send('maintain', {count: true})]).flat());
    let quiet = 0;
    for (const [index, reply] of run.entries()) {
      if (!reply.ok || reply.preparation) throw Error(`the run's call ${index} was refused`);
      const {write, truncate, flush} = reply.counts?.calls ?? {};
      if (index % 2 && reply.value === false && !write && !truncate && !flush) quiet++;
    }
    if (quiet < commits) throw Error(`maintenance floor: ${quiet} of ${commits} calls changed no file`);
    const ran = await store.call('reads');
    if (ran.pending) throw Error(`an allowance read began on a commit's path: ${ran.pending} in ${commits} commits`);
    // The reads begun since the last asking, and the figure the worker answers the module.
    const reads = async () => Object.values(await store.call('reads', {held: true}));
    const [, , before] = await reads();
    if (real) {
      // The browser's estimate, read once more a second later on the worker's clock.
      await store.call('clock', {add: 1000});
      await reads();
      await store.call('maintain');
      const [started, , figure] = await reads();
      same([started, typeof figure], [1, 'bigint'], 'a second later the browser\'s estimate is read once');
      await store.call('close');
      return {opened, run: ran};
    }
    // The origin's other storage grows. The next reply other than an accepted commit's
    // that comes 1,000 ms after the last read begins the read that sees it.
    await store.call('quota', {other});
    await store.call('clock', {add: 999});
    same(await store.call('maintain'), false, 'maintenance within the second');
    same(await reads(), [0, 0, before], 'the allowance was read again within a second of the last read');
    await store.call('clock', {add: 1});
    if (!(await put(commits)).ok) throw Error('a commit a second after the last read was refused');
    same((await reads())[0], 0, 'an accepted commit\'s reply began an allowance read');
    same(await store.call('maintain'), false, 'maintenance a second after the last read');
    const [started, , seen] = await reads();
    if (seen !== before - BigInt(other)) throw Error('the origin\'s other usage was not seen a second after the last read');
    same(started, 1, 'reads a second after the last read');
    // A refusal is followed by a read before the next request, whatever the clock says.
    await store.call('quota', {other: 2 * other});
    same((await store.send('commit', {bytes: batch([]), strict: 1})).refusal?.kind, 'HostFailure', 'a commit without a durability');
    same(await reads(), [1, 0, before - BigInt(2 * other)], 'the allowance read before the request after a refusal');
    await store.call('close');
    return {opened, run: ran};
  } finally { store.stop(); }
}

// The pace of maintenance (LLP 1172.026.004 §5). The module charges a commit so many
// bytes of maintenance for each byte it took of the bounds, by the bytes its files hold:
// the development module states the figure, and a call pays a unit at least.
const rate = await builtRate();
const shapes = {
  // Strict batches of 100 rows and relaxed ones, under the default bounds: what an open
  // may replay is passed before 9,000 rows where no maintenance runs.
  batches: {rows: 9600, size: 100, strict: true},
  relaxed: {rows: 9600, size: 100, strict: false},
  // One-row strict commits of 4,200 bytes, each two units of extent and more request
  // bytes than a light commit has, under the least extent bound, which 513 of them pass.
  // The law of even payment at 64,000 rows (LLP 1172.026.004 §5): no commit waits for
  // more calls than a slice of 32 KiB for each of its charge at the store's size and the
  // six that write less, where the charge of a store of any size made 50.
  even: {rows: 64000, size: 100, strict: true, slice: 32768},
  rows: {rows: 1100, size: 1, strict: true, bytes: 4200,
    options: {sliceBytes: 8192, freezeBytes: 65536n, levelRatio: 8n, backpressureBytes: (4n << 20n) + 1n}},
  // Light commits (INTERFACE.md): one-row strict commits of 300 bytes, each a unit of
  // extent, under the same bounds. With the logs under five sixths of the bound nearest
  // no call of the worker's own follows one while another waits, and past it the calls
  // are no more than the charges of the commits so far.
  light: {rows: 1100, size: 1, strict: true, light: true,
    options: {sliceBytes: 4096, freezeBytes: 65536n, levelRatio: 8n, backpressureBytes: (4n << 20n) + 1n}},
};

// Waits until the worker has paid its debt, and returns the module's calls until then.
async function drained(store, limit = 20000) {
  const log = [];
  for (let state = {owed: true}, polls = 0; state.owed || state.log.length; polls++) {
    if (polls > limit) throw Error(`the worker still owed its debt after ${limit} polls: ${summary(log.map(([letter]) => letter).join(''))}`);
    state = await store.call('pace');
    log.push(...state.log);
    if (state.owed) await new Promise(resolve => setTimeout(resolve, 2));
  }
  return log;
}

// Writes posted back to back, with no maintenance request from the caller: none is refused
// as busy, and each that another waits behind is followed by at most its charge in
// maintenance calls. Behind the last no reply waits: the calls there are its charge and the
// rest's, the join and the merges the burst left due, which write no more than the files
// hold. The worker reads its allowance once a second at most, on the browser's own clock.
async function paced(name, seed, shape) {
  const {rows, size, strict, options, bytes, light} = shapes[shape];
  const store = worker(seed), value = new Uint8Array(bytes ?? 300).fill(7);
  try {
    const opened = performance.now();
    await open(store, name, 1n, options);
    if (seed) await store.call('pace');
    const started = performance.now();
    const sent = [];
    for (let at = 0; at < rows; at += size) {
      sent.push(store.send('commit', {bytes: batch(edits(at, size, value)), strict}));
    }
    const replies = await Promise.all(sent);
    const time = performance.now() - started;
    const busy = replies.filter(reply => reply.refusal?.kind === 'Busy').length;
    if (busy) throw Error(`${busy} writes sent back to back were refused as busy`);
    const refused = replies.find(reply => !reply.ok);
    if (refused) throw Error(`a paced write was refused: ${refused.refusal.kind}`);
    let calls = 0, most = 0, reads = 0, free;
    if (seed) {
      let allowed = 0, since = 0, floated = 0, behind = replies.length, sum = 0, commits = 0;
      const log = await drained(store), seconds = Math.floor((performance.now() - opened + 5) / 1000);
      // The charge for a byte at the most the files held: the store's bytes and the pool's units.
      const held = (await store.call('space')).disk + BigInt(POOL * UNIT), charge = rate(held), rest = Math.ceil(Number(held) / (options?.sliceBytes ?? 32768));
      reads = log.filter(([letter]) => letter === 'e').length;
      if (reads > seconds) throw Error(`the worker read its allowance ${reads} times in ${seconds} s of a burst of ${replies.length} commits`);
      for (const [letter, wrote, steps] of log) {
        if (steps > 1) throw Error('a call of the worker held two pool steps');
        if (letter === 'c') {
          const added = strict ? Math.ceil(wrote / UNIT) * UNIT : wrote;
          // Its charge and that of the commit before it, which floats, and the rest's behind the last.
          // Behind a light commit, the charges of every commit so far that no call has paid.
          [sum, commits] = [sum + added, commits + 1];
          [allowed, since, floated] = [Math.ceil(charge * (light ? sum : added + floated) / UNIT) - (light ? calls : 0) + (--behind ? 0 : rest), 0, added];
        } else if (letter === 'm' && ++since > allowed) {
          throw Error(`a write was followed by more than its charge of ${allowed} maintenance calls`);
        }
        if (letter === 'm') free ??= commits;
        calls += letter === 'm';
        if (behind) most = Math.max(most, since);
      }
      const {slice} = shapes[shape];
      if (slice && most > Math.ceil(charge * (Math.ceil(size * 346 / UNIT) * UNIT + (1 << 20) / 15) / slice) + 6) throw Error(`a write waited for ${most} maintenance calls at a charge of ${charge}`);
    }
    const {steps} = await settle(store, 'a paced store never settled', Math.ceil((rows * 353 + (96 << 20)) / (options?.sliceBytes ?? 32768)) + 64);
    same((await range(store, rows + 1)).length, rows, 'paced rows');
    await store.call('close');
    return {commits: replies.length, busy, calls, most, reads, settle: steps - 1, ms: Math.round(time), ...(light && {free})};
  } finally { store.stop(); }
}

// The worker's loop calls two exports outside any request, `debt` and `maintain`. A module
// published without this worker may lack one, and no reply could say so: a loop that threw
// would answer nothing after its first reply. An open refuses that module by the export's
// name, and every request posted with it is answered.
async function answers(sent) {
  // Firefox takes about a second to open and close a store, and more as its origin fills.
  const late = new Promise(resolve => setTimeout(resolve, 4000));
  const replies = (await Promise.all(sent.map(reply => Promise.race([reply, late])))).filter(Boolean);
  if (replies.length < sent.length) throw Error(`the worker answered ${replies.length} of ${sent.length} requests`);
  return replies;
}

async function mismatched(name, seed, lost) {
  const store = worker(seed);
  try {
    const replies = await answers([store.send('open', {name, epoch: 1n}), store.send('commit', {bytes: batch([row(1)]), strict: true}),
      store.send('get', {bytes: Uint8Array.of(1)}), store.send('close')]);
    same(replies.map(reply => reply.refusal), [
      {kind: 'HostFailure', duringRepair: false, reason: `Error: store.wasm has no ${lost} export: publish it with this worker`},
      ...Array(3).fill({kind: 'HostFailure', reason: 'open the byte store first'})], `a module without ${lost}`);
    return replies.length;
  } finally { store.stop(); }
}

// A maintenance call of the worker's own that does not return, because the module trapped
// or a file call threw through it, fails the handle (INTERFACE.md): every request is still
// answered, each but `close` with the one standing refusal, the module is not entered
// again, `close` releases the files, and the next open finds what was acknowledged.
async function ownFailure(name, seed) {
  const refused = replies => replies.map(reply => {
    const {kind, reason} = reply.refusal ?? {};
    if (kind !== 'HostFailure' || !/^the worker's own maintenance call did not return \(.+\): close the store and open it again$/.test(reason)) {
      throw Error(`after its own call failed the worker answered ${JSON.stringify(reply.refusal ?? 'a success')}`);
    }
    return reason;
  });
  const closed = reply => same([reply.ok, reply.value], [true, null], 'close after the worker\'s own call failed');
  const first = worker(seed), store = worker(seed), next = worker();
  let answered = 0;
  try {
    if (seed !== 'own-file') {
      // The debt is owed from the open, and the call fails behind the open's reply. The
      // three are posted behind that reply: a commit posted with an open is served ahead
      // of the open's calls.
      await first.call('arm');
      const sent = [first.send('open', {name: `${name}-first`, epoch: 1n})];
      await Promise.race([sent[0], new Promise(resolve => setTimeout(resolve, 4000))]);
      sent.push(first.send('commit', {bytes: batch([row(1)]), strict: true}), first.send('get', {bytes: Uint8Array.of(1)}), first.send('close'));
      const [opened, ...rest] = await answers(sent);
      same(opened.ok, true, 'the open before the worker\'s own call');
      refused(rest.slice(0, 2));
      closed(rest[2]);
      answered += 4;
      await open(next, `${name}-first`);
      same(await range(next), [], 'a commit refused after the worker\'s own call failed left rows');
      await next.call('close');
    }
    // An acknowledged commit that owes a freeze, then the failure behind the next commit.
    await open(store, name, 1n, small);
    await commit(store, [[[1], Array(300).fill(7)]]);
    await store.call('arm');
    const replies = await answers([store.send('commit', {bytes: batch([row(2)]), strict: true}), store.send('get', {bytes: Uint8Array.of(1)}),
      store.send('maintain'), store.send('space'), store.send('close')]);
    const reasons = refused(replies.slice(0, 4));
    same(new Set(reasons).size, 1, 'one standing refusal');
    closed(replies[4]);
    answered += 5;
    const {entered} = await store.call('arm');
    await open(next, name);
    same([await get(next, [1]), await get(next, [2])], [Array(300).fill(7), null], 'the rows after the worker\'s own call failed');
    await next.call('close');
    return {answered, entered};
  } finally { first.stop(); store.stop(); next.stop(); }
}

// An open starts its listing and its two storage reads while the lease is being taken, lists
// a whole store once, and makes no file call and takes no other handle before the lease is
// held. A second writer is refused with no file call at all, and opens once the first is gone.
// It takes the lease while the module loads: the seeded worker holds the module's load open
// until the lease is settled. And its file calls are counted: a length of each of the
// fourteen files and no second one, no write, no truncate, and the one flush of its log.
// Its seven reads are the units of the three pool files that hold a file (the log, and the
// two handed out behind the commit and the worker's call after it), the two slots, and the
// log's first unit and its record.
async function openOrder(name, seed) {
  const first = worker(), store = worker(seed), second = worker('order');
  try {
    await open(first, name);
    await commit(first, [row(1)]);
    await first.call('close');
    // The first reopen extends the log to its unit boundary, so the counted open cuts nothing.
    await open(first, name);
    await first.call('close');
    await open(store, name);
    const log = await store.call('order');
    const held = log.indexOf('handle 0 settled');
    if (held < 0) throw Error(`the lease was not taken: ${log}`);
    const before = log.slice(0, held);
    const touched = calls => calls.filter(call => call.startsWith('file ') || (call.startsWith('handle ') && !call.startsWith('handle 0')));
    if (touched(before).length) throw Error(`a file was touched before the lease was held: ${touched(before)}`);
    const late = ['list', 'persisted', 'estimate'].filter(call => log.includes(call) && !before.includes(call));
    if (late.length) throw Error(`began after the lease was held: ${late}`);
    if (log.indexOf('module settled') < held) throw Error(`the lease waited for the module: ${log}`);
    const file = kind => log.filter(call => call === `file ${kind}`).length;
    const counts = {listings: log.filter(call => call === 'list').length, storage: before.filter(call => call === 'persisted' || call === 'estimate').length,
      storageRoot: log.filter(call => call === 'getDirectory').length,
      handles: log.filter(call => /^handle \w+ settled$/.test(call)).length,
      sizes: file('getSize'), reads: file('read'), writes: file('write'), cuts: file('truncate'), flushes: file('flush')};
    same(counts, {listings: 1, storage: 2, storageRoot: 1, handles: 2 + POOL, sizes: 2 + POOL, reads: 7, writes: 0, cuts: 0, flushes: 1}, 'the calls of an open');
    const refused = await second.send('open', {name, epoch: 2n});
    same(refused.refusal, {kind: 'Busy', duringRepair: false}, 'a second writer while the first holds the lease');
    const tried = await second.call('order');
    same([tried.includes('handle 0 refused'), touched(tried)], [true, []], 'the calls of a refused second writer');
    await store.call('close');
    await open(second, name, 2n);
    same(await get(second, [1]), [1], 'the second writer after the first closed');
    await second.call('close');
    return {...counts, refused: tried.length};
  } finally { first.stop(); store.stop(); second.stop(); }
}

async function seeded(action, reason) {
  try { await action(); }
  catch (error) {
    if (!String(error.message).includes(reason)) throw error;
    return reason;
  }
  throw Error(`seed survived: ${reason}`);
}

const fresh = freshCases({worker, open, commit, row, range, get, same, storeName, names, files: 2 + POOL});
export const privateWindow = () => fresh.privateWindow('private');

export async function browserCases(expected) {
  const faults = [];
  faults.push(await seeded(() => reopen('offset-seed', 'offset', true), 'reopen lost an acknowledged strict row'));
  faults.push(await seeded(() => eof('eof-seed', 'eof'), 'read past end was accepted'));
  faults.push(await seeded(() => inventory('inventory-seed', 'inventory'), 'inventory omitted a numbered file'));
  faults.push(await seeded(() => cycle('needed-seed', 'needed'), 'needed file was never opened'));
  faults.push(await seeded(() => cycle('finished-seed', 'finished'), 'finished file was never removed'));
  faults.push(await seeded(() => writer('second-seed', 'second'), 'second worker obtained a writer'));
  faults.push(await seeded(() => superseded('unfenced-seed', 'unfenced', true), 'a superseded writer was acknowledged'));

  await batchViews('batch-views-real');
  await batchViews('batch-views-wire', 'batch-views');
  faults.push(await seeded(() => batchViews('batch-views-seed', 'batch-views-missing'), 'batch missing and empty answers'));
  await eof('eof-real');
  await inventory('inventory-real');
  await writer('writer-real');
  await writer('writer-stale-lookup', 'stale-lookup');
  await coldWriters();
  const writers = {
    gone: await superseded('superseded-gone', 'none', false),
    returned: await superseded('superseded-returned', 'none', true),
  };
  await interruptedDestroy();
  const maintenance = await cycle('cycle-real');
  const busy = await bounded('small-pool', 'small');
  faults.push(await seeded(() => bounded('small-pool-seed', 'small-stuck'), 'the pool at its bound did not recover after the take-back'));
  const admitted = await quota('quota-real', 'quota');
  faults.push(await seeded(() => quota('quota-units-seed', 'quota-units'), 'an admitted call met the quota'));
  faults.push(await seeded(() => quota('quota-once-seed', 'quota-once'), 'a raised quota was never seen'));
  await quota('quota-between', 'quota', true);
  faults.push(await seeded(() => quota('quota-refused-seed', 'quota-refused', true), 'a raised quota was not read between calls'));
  const reads = {
    platform: await allowanceReads('reads-platform', 'none', true),
    set: await allowanceReads('reads-set', 'quota'),
  };
  faults.push(await seeded(() => allowanceReads('reads-stale-seed', 'quota-stale'), 'an allowance read began on a commit\'s path'));
  faults.push(await seeded(() => allowanceReads('reads-commit-seed', 'quota-commit'), 'an accepted commit\'s reply began an allowance read'));
  faults.push(await seeded(() => allowanceReads('reads-refused-seed', 'quota-refused'), 'the origin\'s other usage was not seen a second after the last read'));
  // Writes sent back to back are paced on the shipped worker and, counted, on the
  // instrumented one. A worker that pays nothing is refused, and one that pays all.
  const pace = {};
  await paced('paced-real', undefined, 'batches');
  for (const shape of Object.keys(shapes)) {
    pace[shape] = await paced(`paced-${shape}`, 'none', shape);
    faults.push(await seeded(() => paced(`paced-none-${shape}`, 'debt-none', shape), 'writes sent back to back were refused as busy'));
  }
  faults.push(await seeded(() => paced('paced-all', 'debt-all', 'rows'), 'a write was followed by more than its charge'));
  faults.push(await seeded(() => paced('paced-clock', 'debt-clock', 'batches'), 'the worker read its allowance'));
  const {stepRefused, alone, aloneRead, fallen, ownRead, outOfRoom, ownSize, slowRead, unanswered, fallenFreeze, opened, retried, retriedOnItsOwnClock, idle, later, readsFirst} = ownCases({worker, open, batch, edits, contents, keyFor, get, range, drained, settle, summary, units: POOL * UNIT});
  pace.alone = await alone('alone', 'none');
  faults.push(await seeded(() => alone('alone-never', 'rest-never'), 'a store left alone made 0 calls'));
  faults.push(await seeded(() => alone('alone-none', 'rest-none'), 'bytes for its pauses'));
  pace.aloneRead = await aloneRead('alone-read', 'none');
  faults.push(await seeded(() => aloneRead('alone-read-seed', 'debt-no-yield'), 'a read did not arrive while a store left alone settled'));
  pace.step = await stepRefused('step-refused', 'debt-step');
  faults.push(await seeded(() => stepRefused('step-late', 'debt-step-late'), 'reserved against the allowance read before it'));
  pace.fallen = {...await fallen('fallen', 'quota-own'), platform: await ownRead('own-read')};
  faults.push(await seeded(() => fallen('fallen-stale', 'quota-own-stale'), 'met the quota the origin lowered under a burst'));
  faults.push(await seeded(() => fallen('fallen-refused', 'quota-own-refused'), 'a raised quota was not read after a call of the worker\'s own was refused'));
  // On an origin with no room for a pool file the worker's calls end at the refused step
  // and no rest is armed; a commit refused for its own size is accepted when sent again;
  // a slow estimate is read once in a debt; and a worker that answers nothing fails its case.
  pace.room = await outOfRoom('out-of-room', 'debt-pool');
  faults.push(await seeded(() => outOfRoom('room-forgets', 'debt-pool-forgets'), 'a store left alone on an origin with no room made'));
  faults.push(await seeded(() => outOfRoom('room-rearms', 'debt-pool-rearms'), 'a rest was armed behind a refused call'));
  faults.push(await seeded(() => outOfRoom('room-unarmed', 'debt-pool-unarmed'), 'no rest was armed behind a commit served after a refused call'));
  pace.size = await ownSize('own-size', 'none');
  faults.push(await seeded(() => ownSize('own-size-seed', 'debt-none'), 'a commit refused for its own size was sent'));
  pace.slow = await slowRead('slow-read', 'quota-own-slow');
  faults.push(await seeded(() => slowRead('slow-read-seed', 'quota-own-late'), 'allowance reads in the'));
  faults.push(await seeded(unanswered, 'the worker answered nothing for 300 ms with 1 requests pending (mute) after rest ok'));
  // The store asks before a freeze, the worker's calls begin at an open's reply, and one
  // call is tried again behind a refused one; a worker that answers the figure of its open,
  // one that waits for its rest, one whose commit waits for an open's calls, one that
  // never tries again and one that tries again for ever are caught.
  pace.room1 = {freeze: await fallenFreeze('fallen-freeze', 'quota-own'), opened: await opened('opened-owing', 'none'),
    retried: [await retried('retried', 'quota-own', true), await retried('retried-none', 'quota-own', false), await retriedOnItsOwnClock('retried-clock')]};
  faults.push(await seeded(() => fallenFreeze('fallen-freeze-seed', 'quota-own-held'), 'a freeze under an allowance that fell between two commits was answered'));
  faults.push(await seeded(() => opened('opened-waits', 'debt-open-waits'), 'no call of the worker\'s own followed an open'));
  faults.push(await seeded(() => opened('opened-first', 'debt-open-first'), 'a commit posted with an open waited for the open\'s calls'));
  faults.push(await seeded(() => retried('retried-never', 'quota-own-retry-never', true), 'stayed unsettled though its room returned'));
  faults.push(await seeded(() => retried('retried-again', 'quota-own-retry-again', false), 'behind the one retry a timer was armed'));
  // Work in flight is done with no request waiting, and a worker that waits for its
  // rest is caught.
  pace.idle = await idle('idle', 'debt-idle');
  pace.later = await later(seeded, faults);
  // A held reply and a close, a question of the debt that throws, and a commit that calls
  // owed would admit; the workers that fail each are caught (`queue-cases.mjs`).
  pace.queue = await queueCases({worker, open, batch, edits, contents, keyFor, get, range, drained, answers, summary, units: POOL * UNIT}).queue(seeded, faults);
  faults.push(await seeded(() => idle('idle-waits', 'debt-idle-waits'), 'charged the worker made 0 and a maintenance request found more owed'));
  faults.push(await seeded(() => idle('idle-owed', 'debt-idle-owed'), 'the commit behind the one that left the logs past two thirds of a bound waited for'));
  pace.reads = await readsFirst('reads-first', 'none');
  faults.push(await seeded(() => readsFirst('reads-wait-seed', 'debt-reads-wait'), 'a read waited for the debt after it arrived'));
  faults.push(await seeded(() => readsFirst('reads-yield-seed', 'debt-no-yield'), 'a read arrived only once the debt was paid'));
  faults.push(await seeded(() => readsFirst('reads-held-seed', 'debt-holds-none'), 'answered behind that commit\'s reply'));
  // A module without an export the loop calls is refused at open, and a worker whose
  // loop throws at its first call is caught: it answers the open and nothing after.
  const answered = await mismatched('module-debt', 'module-no-debt', 'debt') + await mismatched('module-maintain', 'module-no-maintain', 'maintain');
  faults.push(await seeded(() => mismatched('module-seed', 'module-debt-throws', 'debt'), 'a module without debt'));
  // An open refused for its options or for its module, over a store that exists, leaves the
  // lease free, as the lease comes and taken late; a worker that keeps it is caught.
  const refusedOpen = {}, helpers = {worker, open, same, get, listing};
  for (const seed of [undefined, 'lease-late', 'lease-late-debt']) refusedOpen[seed ?? 'shipped'] = await refusedOpens(helpers, `refused-open-${seed}`, seed);
  faults.push(await seeded(() => refusedOpens(helpers, 'refused-open-seed', 'lease-late-kept'), 'an open after a refused open was answered Busy'));
  // A new store opened, read and closed holds its first log alone, and one left a second
  // also the two files asked for ahead; a worker that never rests is caught.
  const left = await readAndLeft(helpers, 'read-left');
  // An open says whether it found no store, and a window that refuses its directory as a
  // private one does is given the memory store; a worker that says new by the names it
  // made is caught, and one that answers every failure of its files with the memory store.
  const said = {told: await fresh.told('fresh'), refused: await fresh.refused('refused-window')};
  faults.push(await seeded(() => fresh.told('fresh-seed', 'fresh-made'), 'an open after a destroy: [false,0] != [true,0]'));
  faults.push(await seeded(() => fresh.refused('refused-seed', 'refused-file-all'), 'a refused first file call opened the memory store'));
  faults.push(await seeded(() => readAndLeft(helpers, 'read-left-seed', 'rest-never'), 'a store read and left a second holds the files [[2],[2]]'));
  // A call of the worker's own that traps, and one whose file call throws: every request
  // is answered and the module is not entered again. A worker whose loop lets the throw
  // out is caught, and one that forgets the failure.
  const own = {trap: await ownFailure('own-trap', 'own-traps'), file: await ownFailure('own-file', 'own-file')};
  faults.push(await seeded(() => ownFailure('own-escapes', 'own-traps-escapes'), 'the worker answered 1 of 4 requests'));
  faults.push(await seeded(() => ownFailure('own-forgets', 'own-traps-forgets'), 'after its own call failed the worker answered "a success"'));
  const order = await openOrder('open-order', 'order');
  faults.push(await seeded(() => openOrder('open-order-seed', 'order-reads'), 'a file was touched before the lease was held: handle 1,handle 1 settled,file read'));
  faults.push(await seeded(() => openOrder('open-order-module', 'order-module'), 'the lease waited for the module'));
  faults.push(await seeded(() => openOrder('open-order-sizes', 'order-sizes'), `the calls of an open: {"cuts":0,"flushes":1,"handles":${2 + POOL},"listings":1,"reads":7,"sizes":${2 * (2 + POOL)}`));
  faults.push(await seeded(() => openOrder('open-order-step', 'order-step'), 'the calls of an open: {"cuts":0,"flushes":2'));
  await interruptedRewrite();
  await reopen('reopen-close', undefined, false);
  await reopen('reopen-kill', undefined, true);
  await burst('burst', development);
  const store = worker(), memory = worker('memory');
  try {
    const opfs = await named(store, 'named', expected, 'opfs');
    const fallback = await named(memory, 'named-memory', expected, 'memory');
    await open(memory, 'named-memory');
    same(await get(memory, [255]), [33], 'memory survives same-worker close');
    await memory.call('close');
    await refusalImages('refusal-files', store);
    await rejections('recovery-refusals', store);
    const lostFree = await lostNames(store);
    await formatRefusal(store, 'short-slots', true);
    await formatRefusal(store, 'run-missing-longest-key', false);
    const batches = [];
    for (const size of [1000, 8000]) batches.push(await countMany(size, 'none'));
    // After an open of a directory was answered, no worker asked for a name to be made in it
    // or removed from it. The exceptions are the names this page removed itself.
    const late = names.late.filter(made => !made.includes('lost-all')).sort();
    same(late, [`${storeName('lost-free')}/${lostFree}`, `${storeName('recovery-refusals')}/p0`], 'a name was made after the first open');
    same(names.removed, [], 'a name was removed');
    if (names.made < 300) throw Error(`name floor: ${names.made} names made at first opens`);
    return {faults, said, maintenance, pace, answered, refusedOpen, left, own, order, writers, opfs, fallback, batches, reads, names: {made: names.made, late: late.length, busy, admitted, removed: 0, handed: names.handed, emptied: names.emptied}};
  } finally { store.stop(); memory.stop(); }
}

function keyFor(number) {
  const bytes = new Uint8Array(40);
  new DataView(bytes.buffer).setUint32(0, number);
  return bytes;
}

const contents = stamp => new Uint8Array(300).fill(stamp);
const edits = (start, count, value) =>
  Array.from({length: count}, (_, i) => [keyFor(start + i), value]);

async function populate(store, size) {
  for (let i = 0; i < size; i += 1000) {
    const put = () => store.send('commit', {bytes: batch(edits(i, Math.min(1000, size - i), contents(41))), strict: false});
    const reply = await put();
    if (reply.ok) continue;
    // Batches back to back meet the bound on both logs: the caller lets maintenance run.
    if (reply.refusal.kind !== 'Busy') throw Error(`populate refused: ${reply.refusal.kind}`);
    await settle(store, 'populate never settled');
    if (!(await put()).ok) throw Error('populate refused after maintenance settled');
  }
  await commit(store, []);
}

async function interruptedRewrite() {
  const first = worker(), second = worker();
  const name = 'interrupted-rewrite';
  try {
    // A slice is a unit and every commit owes a freeze. The run of 4,000 rows is some 350
    // slices, and this log is under what the worker begins its own maintenance at: the 40
    // calls below leave the one-row commit's rewrite unpublished.
    await open(first, name, 1n, {sliceBytes: 4096, freezeBytes: 256n, levelRatio: 8n, backpressureBytes: 8n << 20n});
    await populate(first, 4000);
    await settle(first, 'populate never settled');
    const held = await listing(name);
    await commit(first, [[keyFor(4000), contents(42)]]);
    for (let step = 0; step < 40; step++) {
      same(await first.call('maintain'), true, 'rewrite still in progress');
    }
    // The frozen log and the output are held beside the run, the log and the two files
    // ahead: two more than at rest.
    same((await listing(name)).length, held.length + 2, 'an unpublished rewrite keeps its input beside its output');
    first.stop();
    await retryOpen(second, name, 2n);
    same(await get(second, keyFor(4000)), contents(42), 'abort recovered the strict row');
    same(await get(second, keyFor(3999)), contents(41), 'abort recovered the strict batch');
    await settle(second, 'aborted rewrite never republished');
    same(await get(second, keyFor(3999)), contents(41), 'republished run retained the strict batch');
    await second.call('close');
  } finally { first.stop(); second.stop(); }
}

function assertCommitLaw(counts) {
  const calls = counts.calls;
  if (Object.values(calls).reduce((sum, count) => sum + count, 0) !== 6 ||
      calls.len !== 2 || calls.read !== 2 || calls.write !== 1 || calls.flush !== 1) {
    throw Error('strict commit exceeded its import bound');
  }
  if (counts.copies !== 1 || counts.bytes !== 352) throw Error('strict commit exceeded its transfer copy bound');
}

async function countCommit(name, size, seed) {
  const store = worker(seed);
  try {
    await open(store, name);
    await populate(store, size);
    const bytes = batch(edits(0, 1, contents(7))), start = performance.now();
    const reply = await store.send('commit', {strict: true, bytes, count: true});
    const ms = performance.now() - start;
    if (!reply.ok) throw Error(`counted commit refused: ${reply.refusal.kind}`);
    assertCommitLaw(reply.counts);
    same(await get(store, keyFor(0)), contents(7), 'counted edit was accepted');
    await store.call('close');
    return {retained: size, ...reply.counts, ms};
  } finally { store.stop(); }
}

async function countMany(size, seed) {
  const store = worker(seed);
  try {
    // A freeze is owed at 256 KiB of records, so the smaller size too is read from a run.
    await open(store, `batch-law-${seed}-${size}`, 1n, {sliceBytes: 32768, freezeBytes: 1n << 18n, levelRatio: 8n, backpressureBytes: 8n << 20n});
    await populate(store, size);
    await settle(store, 'batch law never published its run');
    const keys = Array.from({length: 100}, (_, i) => keyFor((i * 17) % 22));
    // The first batch after a publication also reads the one page of the index that names
    // its blocks. The run holds that page afterwards, and the law is of the batch that follows.
    const cold = await store.send('get_many', {bytes: keyPacket([...keys, [0]])});
    if (!cold.ok) throw Error(`first batched lookup refused: ${cold.refusal.kind}`);
    const bytes = keyPacket([...keys, [0]]);
    const start = performance.now();
    const reply = await store.send('get_many', {bytes, count: true});
    const ms = performance.now() - start;
    if (!reply.ok) throw Error(`batched lookup refused: ${reply.refusal.kind}`);
    same(reply.value, [...keys.map(() => contents(41)), null], 'counted batch answers');
    same(reply.counts.calls, {read: 2}, 'batched lookup crossed the host for something besides distinct blocks');
    same(reply.counts.readBytes, 2 * (11 * (40 + 300 + 6) + 4), 'batched lookup read the distinct block bytes');
    return {retained: size, ...reply.counts, ms};
  } finally { store.stop(); }
}

// What the pool costs in host imports and milliseconds: a first open, which makes the fixed
// names, a later open, the maintenance call that freezes and the ones whose publish takes
// a file back: a flush's one, and the three of a join one a reply.
export async function poolCosts() {
  const store = worker('none');
  const timed = async (op, fields) => {
    const start = performance.now();
    const reply = await store.send(op, {...fields, count: true});
    if (!reply.ok) throw Error(`${op} refused: ${reply.refusal.kind}`);
    // No maintenance reply holds more than one of the pool's steps, and so one of its flushes.
    if (op === 'maintain' && (reply.counts.calls.truncate ?? 0) + (reply.counts.units ?? 0) > 1) throw Error('a maintenance reply held two pool steps');
    return {value: reply.value, calls: reply.counts.calls, made: reply.value?.made ?? 0, ms: performance.now() - start};
  };
  try {
    const opening = {name: 'pool-costs', epoch: 1n, options: small};
    const firstOpen = await timed('open', opening);
    // Each cycle's publish takes back the frozen log, and its run is one more of the list.
    // Behind the third the join's publish takes back the three runs it read, one a reply.
    const cycle = async first => {
      for (let i = 0; i < 25; i++) await commit(store, [row(first + i)]);
      const freeze = await timed('maintain');
      let reclaim = freeze;
      for (let steps = 0; reclaim.value && !(reclaim !== freeze && reclaim.calls.truncate); steps++) {
        reclaim = await timed('maintain');
        if (steps > 200) throw Error('pool cost cycle never reclaimed');
      }
      let later = 0;
      for (let more = reclaim.value; more;) {
        const next = await timed('maintain');
        later += next.calls.truncate ?? 0;
        more = next.value;
      }
      return [freeze, reclaim, later];
    };
    const [freeze, reclaim, none] = await cycle(1);
    const [, reclaimTwo, second] = await cycle(26), [, , joined] = await cycle(51);
    same([freeze.calls.truncate, reclaim.calls.truncate, none, reclaimTwo.calls.truncate, second, joined], [undefined, 1, 0, 1, 0, 3],
      'a freeze takes nothing back, a flush\'s publish one file, and the join of three runs three in three replies');
    await store.call('close');
    const laterOpen = await timed('open', opening);
    same([firstOpen.made, laterOpen.made], [2 + POOL, 0], 'names made at a first open and at a later one');
    await store.call('close');
    const strip = ({calls, made, ms}) => ({calls, made, ms});
    return {firstOpen: strip(firstOpen), laterOpen: strip(laterOpen), freeze: strip(freeze), reclaim: strip(reclaim), reclaimTwo: strip(reclaimTwo)};
  } finally { store.stop(); }
}

// What taking a pool file back costs by its length: the truncate to nothing and the flush
// after it, the least and the median of three, in milliseconds.
export async function takeBacks() {
  const body = async ({data: bytes}) => {
    const root = await navigator.storage.getDirectory(), times = [];
    const file = await (await root.getFileHandle('take-back', {create: true})).createSyncAccessHandle();
    try {
      const piece = new Uint8Array(1 << 20).fill(165);
      for (let run = 0; run < 3; run++) {
        for (let at = 0; at < bytes; at += piece.length) file.write(piece, {at});
        file.flush();
        const start = performance.now();
        file.truncate(0);
        const truncated = performance.now();
        file.flush();
        times.push([performance.now() - start, truncated - start]);
      }
      times.sort((a, b) => a[0] - b[0]);
      postMessage({bytes, least: times[0][0], median: times[1][0], medianTruncate: times[1][1]});
    } catch (error) { postMessage({bytes, error: String(error)}); } finally {
      file.close();
      await root.removeEntry('take-back');
    }
  };
  const url = URL.createObjectURL(new Blob([`onmessage = ${body}`], {type: 'text/javascript'}));
  const rows = [];
  for (const mib of [1, 16, 200]) {
    const measuring = new Worker(url);
    rows.push(await new Promise((resolve, reject) => {
      measuring.onmessage = ({data}) => resolve(data);
      measuring.onerror = reject;
      measuring.postMessage(mib << 20);
    }));
    measuring.terminate();
  }
  return rows;
}

export async function workLaw() {
  const rows = [];
  for (const size of [1000, 8000]) {
    await seeded(() => countCommit(`law-calls-${size}`, size, 'calls'), 'strict commit exceeded its import bound');
    await seeded(() => countCommit(`law-copies-${size}`, size, 'copies'), 'strict commit exceeded its transfer copy bound');
    rows.push(await countCommit(`law-real-${size}`, size, 'none'));
    await seeded(() => countMany(size, 'batch-reads'), 'batched lookup crossed the host for something besides distinct blocks');
  }
  return rows;
}

export async function readings() {
  const store = worker(), reopened = worker();
  const samples = 128;
  // `between` is maintenance after a commit, outside the timing: the caller's calls until
  // nothing is owed, which clears the worker's debt, so no commit here waits behind one.
  // What a write waits behind a debt is the fill's reading.
  const between = async () => { while (await store.call('maintain')); };
  async function sample(call, after = () => {}) {
    const times = [];
    for (let i = 0; i < samples; i++) {
      const start = performance.now();
      await call(i);
      times.push(performance.now() - start);
      await after();
    }
    times.sort((a, b) => a - b);
    return {p50: (times[63] + times[64]) / 2, p99: times[Math.ceil(samples * .99) - 1]};
  }
  try {
    await open(store, 'readings', 1n);
    await populate(store, 64000);
    await settle(store, 'reading run never published');
    // The logs hold at most 8 MiB of extent, so 20 MB on disk is rows in runs.
    if ((await store.call('space')).disk < 20_000_000n) throw Error('reading did not reach a run');
    const strictRow = await sample(i => commit(store, edits(i, 1, contents(18))), between);
    const strictBatch = await sample(i => commit(store, edits(1000 + i * 100, 100, contents(19))), between);
    const point = await sample(async i => {
      const answer = await get(store, keyFor(32000 + i));
      if (answer?.length !== 300 || answer[0] !== 41) throw Error('reading point missed the run');
    });
    const window = await sample(async i => {
      const first = 32000 + i;
      const answer = await store.call('range', {bytes: rangePacket([1, keyFor(first)], [0], 200), reverse: false});
      if (answer.length !== 200 || answer[0][1][0] !== 41 || new DataView(answer[199][0].buffer).getUint32(0) !== first + 199) {
        throw Error('reading range missed the run');
      }
    });
    const churn = await settle(store, 'reading churn never published');
    await store.call('close');
    const start = performance.now();
    await open(reopened, 'readings', 1n);
    const openMs = performance.now() - start;
    same(await get(reopened, keyFor(0)), contents(18), 'reading reopened retained state');
    await reopened.call('close');
    return {samples, strictRow, strictBatch, point, window, openMs, churn};
  } finally { store.stop(); reopened.stop(); }
}

// A reading, not a check: an empty store filled by strict batches of 100 rows, with the
// time, each batch's wait and the bytes on disk. With `caller`, one batch at a time and,
// on a busy reply, a maintenance request until the commit is taken, which is what a
// worker that pays no debt asks of its caller. Without, every batch is posted at once and
// a batch's wait is the time between the reply before it and its own.
export async function fill(rows, caller) {
  const store = worker();
  try {
    await open(store, `fill-${rows}-${caller ? 'caller' : 'paced'}`);
    const waits = [], put = at => store.send('commit', {bytes: batch(edits(at, 100, contents(23))), strict: true});
    let busy = 0, last = performance.now();
    const taken = reply => {
      if (!reply.ok && reply.refusal.kind !== 'Busy') throw Error(`fill refused: ${reply.refusal.kind}`);
      if (!reply.ok) return busy++, false;
      const now = performance.now();
      waits.push(now - last);
      last = now;
      return true;
    };
    const started = last;
    if (caller) {
      for (let at = 0; at < rows; at += 100) while (!taken(await put(at))) await store.call('maintain');
    } else {
      await Promise.all(Array.from({length: rows / 100}, (_, i) => put(i * 100).then(taken)));
    }
    const ms = performance.now() - started;
    const {disk} = await store.call('space');
    const settled = await settle(store, 'a filled store never settled', 100000);
    const total = performance.now() - started;
    await store.call('close');
    waits.sort((a, b) => a - b);
    const at = p => waits[Math.ceil(waits.length * p) - 1];
    return {rows, busy, ms, settledMs: total, settle: settled.steps - 1, disk: Number(disk), wait: {p50: at(.5), p95: at(.95), max: at(1)}};
  } finally { store.stop(); }
}

// A reading, not a check: the platform's read alone, 4 MiB taken a unit a call and a span
// a call through a synchronous handle, eight passes a timing.
async function readAlone(bytes = 4 << 20) {
  const code = `onmessage = async ({data: bytes}) => {
    const root = await navigator.storage.getDirectory();
    const file = await (await root.getFileHandle('open-rate-read', {create: true})).createSyncAccessHandle();
    file.truncate(0);
    file.write(new Uint8Array(bytes).fill(7), {at: 0});
    file.flush();
    const time = size => {
      const buffer = new Uint8Array(size), times = [];
      for (let run = 0; run < 5; run++) {
        const start = performance.now();
        for (let pass = 0; pass < 8; pass++) for (let at = 0; at < bytes; at += size) file.read(buffer, {at});
        times.push((performance.now() - start) / 8);
      }
      return times.sort((a, b) => a - b)[2];
    };
    const result = {unitMs: time(4096), spanMs: time(262144)};
    file.close();
    await root.removeEntry('open-rate-read');
    postMessage(result);
  };`;
  const port = new Worker(URL.createObjectURL(new Blob([code], {type: 'text/javascript'})));
  try {
    return await new Promise((resolve, reject) => {
      port.onmessage = ({data}) => resolve(data);
      port.onerror = event => reject(Error(event.message));
      port.postMessage(bytes);
    });
  } finally { port.terminate(); }
}

// A reading, not a check: what an open costs over the largest live log of each shape of
// LLP 1172.026.004 §5, in a worker that has the module (warm) and in a new one (cold),
// beside the same over a log with no record. Strict rows fill 4 MiB of extent, batches
// the 3 MiB of records an open may be left to replay, and one put of 4 MiB is alone.
export async function openRates() {
  const idle = {sliceBytes: 32768, freezeBytes: 1n << 40n, levelRatio: 8n, backpressureBytes: 64n << 20n};
  const median = times => times.sort((a, b) => a - b)[times.length >> 1];
  const shapes = {
    empty: async () => {},
    strict: async store => { for (let i = 0; i < 1022; i++) await commit(store, edits(i, 1, contents(7))); },
    batches: async store => {
      for (let i = 0; i < 86; i++) await commit(store, edits(i * 100, 100, contents(7)), false);
      await commit(store, []);
    },
    large: async store => {
      await commit(store, [[keyFor(0), new Uint8Array((4 << 20) - 46).fill(7)]], false);
      await commit(store, []);
    },
  };
  const result = {};
  for (const [shape, write] of Object.entries(shapes)) {
    const name = `open-rate-${shape}`;
    const writer = worker();
    try {
      await open(writer, name, 1n, idle);
      await write(writer);
      await writer.call('close');
    } finally { writer.stop(); }
    // Three new workers give the cold reading, and the last of them 15 more opens.
    const cold = [], warm = [];
    for (let fresh = 0; fresh < 3; fresh++) {
      const store = worker();
      try {
        for (let i = 0; i < (fresh === 2 ? 16 : 1); i++) {
          const start = performance.now();
          await open(store, name, 1n, idle);
          (i === 0 ? cold : warm).push(performance.now() - start);
          await store.call('close');
        }
      } finally { store.stop(); }
    }
    result[shape] = {coldMs: median(cold), warmMs: median(warm), warmLeastMs: warm[0]};
  }
  try { result.read = await readAlone(); } catch (error) { result.read = {error: String(error)}; }
  return result;
}
