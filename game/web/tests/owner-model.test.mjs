import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { test } from 'bun:test';
import { Owner } from '../../scripts/check-owner.mjs';

// One tick to settle; two to refuse. These are logical work steps, never wall time.
class Clock {
  now = 0;
  next = 0;
  tasks = new Map();
  set = (fn, delay) => {
    const id = ++this.next;
    this.tasks.set(id, { at: this.now + delay, fn });
    return id;
  };
  clear = id => this.tasks.delete(id);
  outcome(kind) {
    return new Promise((resolve, reject) => {
      if (kind !== 'never') this.set(() => kind === 'throw' ? reject(Error('refused')) : resolve('resource'), 1);
    });
  }
  async drive(work) {
    let done = false, value, failure;
    work.then(result => { value = result; done = true; }, error => { failure = error; done = true; });
    for (let step = 0; step < 100 && !done; step++) {
      for (let turn = 0; turn < 24; turn++) await Promise.resolve();
      if (done) break;
      const next = [...this.tasks].sort((a, b) => a[1].at - b[1].at || a[0] - b[0])[0];
      assert(next, 'cleanup never settles within the sum of its bounds');
      this.now = next[1].at;
      this.tasks.delete(next[0]);
      next[1].fn();
    }
    assert(done, 'cleanup exceeds the finite schedule');
    if (failure) throw failure;
    return value;
  }
}

// The definition is a synchronous scan of the requested sequence. It owns no promises,
// timers, resource handles or production methods.
function reference(specs, signals) {
  const begun = [], released = [], forced = [], attempts = [];
  let stopped = false, status = 0, failed = false;
  const fire = point => {
    for (const [at, code] of signals) if (at === point) { status = code; stopped = true; }
  };
  fire('before');
  for (let i = 0; i < specs.length && !stopped; i++) {
    begun.push(i);
    fire(`begin:${i}`);
    if (specs[i][0] !== 'ok') { failed = true; stopped = true; }
    if (!stopped) fire(`between:${i}`);
  }
  if (!stopped) fire('all');
  for (const i of [...begun].reverse()) {
    const [acquire, release] = specs[i];
    if (acquire === 'throw') continue;
    if (acquire === 'ok') {
      attempts.push(i);
      fire(`release:${i}`);
      if (release === 'ok') { released.push(i); continue; }
      failed = true;
    }
    fire(`force:${i}`);
    forced.push(i);
  }
  return { begun, released, forced, attempts, status: status || (failed ? 1 : 0) };
}

async function compare(Implementation, specs, signals) {
  const clock = new Clock(), owner = new Implementation({ clock, limits: { acquire: 2, release: 2, force: 2 } });
  const observed = { begun: [], released: [], forced: [], attempts: [] };
  let cleanupAt;
  const fire = point => {
    for (const [at, code] of signals) if (at === point) {
      cleanupAt ??= clock.now;
      owner.signal(code === 143 ? 'SIGTERM' : 'SIGINT');
    }
  };
  const work = owner.run(async () => {
    fire('before');
    for (let i = 0; i < specs.length; i++) {
      const entry = owner.acquire({
        name: String(i),
        begin: () => { observed.begun.push(i); fire(`begin:${i}`); return clock.outcome(specs[i][0]); },
        release: async () => {
          observed.attempts.push(i);
          fire(`release:${i}`);
          await clock.outcome(specs[i][1]);
          observed.released.push(i);
        },
        force: async () => { fire(`force:${i}`); await clock.outcome('ok'); observed.forced.push(i); },
      });
      await entry.ready;
      fire(`between:${i}`);
    }
    if (!owner.closing) fire('all');
  }, { signals: false });
  const result = await clock.drive(work);
  observed.status = result.status;
  assert.deepEqual(observed, reference(specs, signals));
  assert.deepEqual(result.unreleased, []);
  assert(clock.now - (cleanupAt ?? 0) <= observed.begun.length * 6, 'cleanup stays within the sum of acquisition, release and force bounds');
}

function* cases() {
  const modes = ['ok', 'throw', 'never'];
  for (let n = 0; n <= 3; n++) {
    const points = ['before', ...Array.from({ length: n }, (_, i) => [`begin:${i}`, `between:${i}`]).flat(), 'all',
      ...Array.from({ length: n }, (_, i) => [`release:${n - 1 - i}`, `force:${n - 1 - i}`]).flat()];
    for (let bits = 0; bits < 9 ** n; bits++) {
      let value = bits;
      const specs = Array.from({ length: n }, () => {
        const row = [modes[value % 3], modes[Math.floor(value / 3) % 3]];
        value = Math.floor(value / 9);
        return row;
      });
      yield [specs, []];
      for (let i = 0; i < points.length; i++) {
        yield [specs, [[points[i], 143]]];
        for (let j = i; j < points.length; j++) yield [specs, [[points[i], 143], [points[j], 130]]];
      }
    }
  }
}

export async function model(Implementation) {
  let count = 0;
  for (const [specs, signals] of cases()) {
    try { await compare(Implementation, specs, signals); }
    catch (cause) { throw Error(`sequence ${count}: ${JSON.stringify({ specs, signals })}: ${cause.message}`, { cause }); }
    count++;
  }
  return count;
}

test('the owner agrees with the plain model over every sequence through three resources', async () => {
  const count = await model(Owner);
  assert.equal(count, 93084);
  console.log(JSON.stringify({ model: 'owner', sequences: count }));
}, 60000);

const mutations = {
  'ownership after await': source => source.replace('this.resources.push(entry);', 'entry.acquired.then(() => this.resources.push(entry));'),
  'rejection skips remaining releases': source => source.replace('results.push(await this.release(entry));', "const row = await this.release(entry); results.push(row); if (row.release === 'throw') break;"),
  'unbounded release': source => source.replace("this.bounded(() => entry.release(entry.value, entry.state), entry.limits.release)", "Promise.resolve().then(() => entry.release(entry.value, entry.state)).then(value => ({ kind: 'ok', value }), error => ({ kind: 'throw', error }))"),
  'second signal cuts cleanup': source => source.replace('this.status = signal ===', 'if (this.closing) this.cut = true; this.status = signal ===').replace('results.push(await this.release(entry));', 'if (this.cut) break; results.push(await this.release(entry));'),
  'signal exits zero': source => source.replace("this.status = signal === 'SIGINT' ? 130 : 143;", 'this.status = 0;'),
};
for (const [seed, mutate] of Object.entries(mutations)) test(`the model refuses ${seed}`, async () => {
  const source = await readFile('game/scripts/check-owner.mjs', 'utf8'), changed = mutate(source);
  assert.notEqual(changed, source, 'seed changes the owner');
  const Broken = new Function(changed.replace('export class Owner', 'return class Owner'))();
  await assert.rejects(model(Broken), /sequence/);
  console.log(JSON.stringify({ seed, model: 'REFUSED' }));
}, 60000);

test('unreleased resources are named independently when forcing rejects or never settles', async () => {
  for (const kind of ['throw', 'never']) {
    const clock = new Clock(), owner = new Owner({ clock, limits: { acquire: 2, release: 2, force: 2 } });
    let released = false;
    const result = await clock.drive(owner.run(async () => {
      await owner.acquire({ name: 'later release', begin: () => 'held', release: () => { released = true; }, force: () => {} }).ready;
      await owner.acquire({ name: 'unreleased', begin: () => 'held', release: () => clock.outcome('never'), force: () => clock.outcome(kind) }).ready;
    }, { signals: false }));
    assert(released);
    assert.equal(result.status, 1);
    assert.deepEqual(result.unreleased.map(row => row.name), ['unreleased']);
  }
});

test('closed tickets cost one release at sizes eightfold apart, including final cleanup', async () => {
  const accepts = async Implementation => {
    for (const size of [8, 64]) {
      const owner = new Implementation(), counts = Array(size).fill(0);
      const result = await owner.run(async () => {
        for (let i = 0; i < size; i++) {
          const entry = owner.acquire({ name: String(i), begin: () => i, release: () => { counts[i]++; }, force: () => {} });
          await entry.ready;
          await owner.release(entry);
        }
      }, { signals: false });
      assert.equal(result.status, 0);
      assert.deepEqual(counts, Array(size).fill(1), 'one release per acquired resource');
    }
  };
  await accepts(Owner);
  const source = await readFile('game/scripts/check-owner.mjs', 'utf8');
  const doubled = source.replace('return entry.closed ??=', 'return');
  assert.notEqual(doubled, source);
  const Broken = new Function(doubled.replace('export class Owner', 'return class Owner'))();
  await assert.rejects(accepts(Broken), /one release per acquired resource/);
});
