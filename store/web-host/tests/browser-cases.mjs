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

function worker(seed) {
  const path = seed === undefined ? 'worker.mjs' : `tests/seed-worker.mjs?seed=${seed}`;
  const port = new Worker(new URL(path, base), {type: 'module'});
  const pending = new Map();
  let serial = 0;
  port.onerror = event => {
    for (const {reject} of pending.values()) reject(Error(event.message));
    pending.clear();
  };
  port.onmessage = ({data}) => {
    const {resolve} = pending.get(data.id);
    pending.delete(data.id);
    resolve(data);
  };
  return {
    send(op, fields = {}) {
      const id = ++serial;
      return new Promise((resolve, reject) => {
        pending.set(id, {resolve, reject});
        const message = {id, op, ...fields};
        if (fields.name !== undefined) message.name = storeName(fields.name);
        port.postMessage(message, message.bytes ? [message.bytes.buffer] : []);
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

const small = {sliceBytes: 1024, rewriteFloor: 256n, rewriteRatio: 8n, backpressureBytes: 8n << 20n};
const open = (store, name, epoch = 1n, options) => store.call('open', {name, epoch, options});
const row = (key, value = key) => [[key], [value]];

async function dir(name) {
  return (await navigator.storage.getDirectory()).getDirectoryHandle(storeName(name));
}
async function listing(name) {
  const out = [];
  for await (const entry of (await dir(name)).keys()) out.push(Number(entry));
  return out.sort((a, b) => a - b);
}
async function image(name) {
  const directory = await dir(name);
  const files = [];
  for (const number of await listing(name)) {
    const entry = await directory.getFileHandle(String(number));
    const bytes = await (await entry.getFile()).arrayBuffer();
    files.push([number, [...new Uint8Array(bytes)]]);
  }
  return files;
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
  const other = await dir(name);
  const debris = await other.getFileHandle('40', {create: true});
  const output = await debris.createWritable();
  await output.write(Uint8Array.of(7));
  await output.close();
  try {
    same((await store.send('open', {name, epoch: 0n})).refusal,
      {kind: 'Superseded', duringRepair: false, requested: 0n, recorded: 1n}, 'lower epoch refusal');
    same(await listing(name), [...before.map(([number]) => number), 40], 'lower epoch removed debris');
  } finally {
    await other.removeEntry('40');
  }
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
    const next = await store.call('needed');
    same(next.length, 2, 'first two file requests');
    for (let i = 1; i <= 25; i++) await commit(store, [row(i)]);
    const result = await settle(store, 'needed file was never opened', 100);
    const gone = await store.call('finished');
    if (!gone.includes(2)) throw Error('freeze did not finish its prior log');
    const names = await listing(name);
    if (names.includes(2) || !next.every(file => names.includes(file))) throw Error('finished file was never removed');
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
    const external = await (await dir(name)).getFileHandle('20', {create: true});
    const output = await external.createWritable();
    await output.write(Uint8Array.of(31));
    await output.close();
    await open(store, name);
    await store.call('maintain');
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
    // Without handles the first writer cannot read the recorded epoch: any refusal stands.
    const refusals = [];
    let created = [];
    for (const attempt of ['next', 'later']) {
      const reply = await first.send('commit', {bytes: batch(lost), strict: true});
      if (reply.ok) throw Error('a superseded writer was acknowledged');
      if (returned || twoHandles) {
        same(reply.refusal, {kind: 'Superseded', requested: 1n, recorded: 2n}, `the superseded writer's ${attempt} strict commit`);
      }
      refusals.push(reply.refusal.kind);
      // After its first refusal the worker asks again for the files its session still
      // needs, so the later attempt may bring back their names. They must hold no byte.
      const after = await image(name);
      created = after.filter(([number]) => !before.some(([held]) => held === number));
      if (attempt === 'next') same(created, [], 'the superseded writer created a file');
      same(created.filter(([, bytes]) => bytes.length), [], 'the superseded writer wrote a new file');
      same(after.filter(entry => !created.includes(entry)), before, `the superseded writer's ${attempt} commit changed a file`);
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
    return {twoHandles, refusals, created: created.map(([number]) => number), claims};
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
  await open(store, name);
  await commit(store, [row(1)]);
  await store.call('close');
  await directory.removeEntry('2');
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

async function changeFile(directory, number, change) {
  const handle = await directory.getFileHandle(String(number));
  const bytes = new Uint8Array(await (await handle.getFile()).arrayBuffer());
  const next = change(bytes, new DataView(bytes.buffer));
  const output = await handle.createWritable();
  await output.write(next);
  await output.truncate(next.byteLength);
  await output.close();
}

async function formatRefusal(store, name, shortSlots) {
  await open(store, name, 1n, small);
  await commit(store, Array.from({length: 40}, (_, i) => row(i + 1)));
  if (!shortSlots) await settle(store, 'format case never published its run');
  await store.call('close');
  const directory = await dir(name);
  const end = view => 64 + view.getUint32(52, true) * 4;
  if (shortSlots) {
    for (const slot of [0, 1]) {
      await changeFile(directory, slot, (bytes, view) => bytes.slice(0, end(view) + 4));
    }
  } else {
    const slots = (await image(name)).slice(0, 2).map(([slot, bytes]) =>
      [slot, new DataView(Uint8Array.from(bytes).buffer)]);
    const [slot, selected] = slots[Number(slots[1][1].getBigUint64(16, true) > slots[0][1].getBigUint64(16, true))];
    const run = selected.getUint32(36, true);
    if (run <= 1) throw Error('format case has no run to damage');
    let footerCrc;
    await changeFile(directory, run, (bytes, view) => {
      const footer = bytes.length - 32;
      view.setUint16(footer + 18, 0, true);
      footerCrc = crc32c(bytes.subarray(footer, footer + 28));
      view.setUint32(footer + 28, footerCrc, true);
      return bytes;
    });
    await changeFile(directory, slot, (bytes, view) => {
      view.setUint32(48, footerCrc, true);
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

async function seeded(action, reason) {
  try { await action(); }
  catch (error) {
    if (!String(error.message).includes(reason)) throw error;
    return reason;
  }
  throw Error(`seed survived: ${reason}`);
}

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
    await formatRefusal(store, 'short-slots', true);
    await formatRefusal(store, 'run-missing-longest-key', false);
    const batches = [];
    for (const size of [1000, 8000]) batches.push(await countMany(size, 'none'));
    return {faults, maintenance, writers, opfs, fallback, batches};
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
    await commit(store, edits(i, Math.min(1000, size - i), contents(41)), false);
  }
  await commit(store, []);
}

async function interruptedRewrite() {
  const first = worker(), second = worker();
  const name = 'interrupted-rewrite';
  try {
    await open(first, name);
    await populate(first, 4000);
    const [, run] = await first.call('needed');
    for (let step = 0; step < 40; step++) {
      same(await first.call('maintain'), true, 'rewrite still in progress');
    }
    same((await first.call('needed'))[0], run, 'replacement still unpublished');
    same(await first.call('finished'), [], 'unpublished rewrite retains its input');
    first.stop();
    await retryOpen(second, name, 2n);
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
    await open(store, `batch-law-${seed}-${size}`);
    await populate(store, size);
    await settle(store, 'batch law never published its run');
    const keys = Array.from({length: 100}, (_, i) => keyFor((i * 17) % 22));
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
  async function sample(call) {
    const times = [];
    for (let i = 0; i < samples; i++) {
      const start = performance.now();
      await call(i);
      times.push(performance.now() - start);
    }
    times.sort((a, b) => a - b);
    return {p50: (times[63] + times[64]) / 2, p99: times[Math.ceil(samples * .99) - 1]};
  }
  try {
    await open(store, 'readings', 1n);
    await populate(store, 64000);
    const coldRun = await settle(store, 'reading run never published');
    if (coldRun.steps < 2) throw Error('reading did not reach a run');
    const strictRow = await sample(i => commit(store, edits(i, 1, contents(18))));
    const strictBatch = await sample(i => commit(store, edits(1000 + i * 100, 100, contents(19))));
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
    if (churn.steps < 2) throw Error('reading did not enter a churn cycle');
    await store.call('close');
    const start = performance.now();
    await open(reopened, 'readings', 1n);
    const openMs = performance.now() - start;
    same(await get(reopened, keyFor(0)), contents(18), 'reading reopened retained state');
    await reopened.call('close');
    return {samples, strictRow, strictBatch, point, window, openMs, churn};
  } finally { store.stop(); reopened.stop(); }
}
