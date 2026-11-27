// Every order of three operations of two writers (a panel's `set`, another caller's `set`,
// an edit of the file on disk, a save), over one path and over two, each step held to the
// states LLP 1183.012's laws 7 to 10 allow.
import { afterAll, beforeAll, expect, setDefaultTimeout, test } from 'bun:test';
import { Session } from '../session.mjs';
import { bakes, open, shared_, tidy } from './harness.mjs';

setDefaultTimeout(60_000); // a watchdog for a hang, and no bound on work
beforeAll(shared_, 600_000); // builds the checker and the description
afterAll(tidy);

const FIELDS = { 'Tuning/default/bell_radius': 'bell_radius', 'Tuning/default/sense_radius': 'sense_radius' };
const KINDS = ['panel', 'other', 'disk', 'save'];
/** The value a field of the default row holds in a text. */
const valueIn = (text, path) => text.match(new RegExp(`default \\{[^}]*${FIELDS[path]}: ([^,}\\s]+)`))[1];

/** Runs one order of operations, refusing the first step whose state a law does not allow. */
async function run(kind, order, paths) {
  const { session, dir, disk, edit } = await open(kind);
  const [a, b] = paths;
  const writer = { panel: { rev: (await session.describe()).revision, path: a }, other: { rev: session.revision, path: b } };
  let expected = await disk('tuning.scene'), last = -1, n = 0;
  const accepted = new Map(); // a path → its last accepted value
  const edits = new Map(); // a path → the value an edit on disk wrote, when the session took it, and whether a set since saw it
  const touched = new Map(); // a path → the revision of its last accepted change
  const held = async () => (await session.changed()).changed;
  for (const step of order) {
    n += 1;
    const before = { revision: session.revision, changed: JSON.stringify(await held()) };
    let answer;
    if (step === 'disk') {
      const value = `${30 + n}.5`;
      await edit('tuning.scene', new RegExp(`(default \\{[^}]*${FIELDS[b]}: )[^,}\\s]+`), `$1${value}`);
      expected = await disk('tuning.scene');
      edits.set(b, { value, taken: null, seen: false });
      continue;
    }
    if (step === 'save') answer = await session.save();
    else {
      const w = writer[step], value = `${(step === 'panel' ? 10 : 20) + n}.5`;
      answer = await session.set(w.path, value, w.rev);
      const lastChange = Math.max(touched.get(w.path) ?? 0, edits.get(w.path)?.taken ?? 0);
      if (answer.ok) {
        expect(w.rev >= lastChange || lastChange === 0).toBe(true); // law 7: no stale set is applied
        accepted.set(w.path, value);
        touched.set(w.path, answer.revision);
        const e = edits.get(w.path);
        if (e && w.rev >= (e.taken ?? Infinity)) e.seen = true;
      } else {
        expect(answer.message).toBeString(); // law 10: a refused set says why and changes nothing
        expect([session.revision, JSON.stringify(await held())]).toEqual([answer.revision, before.changed]);
        if (answer.refused === 'stale') expect(answer.value).toBe(valueIn(session.text.get('tuning.scene'), w.path));
      }
      w.rev = answer.revision;
    }
    for (const e of edits.values()) e.taken ??= answer.revision;
    expect(answer.revision).toBeGreaterThanOrEqual(last); // law 7: a later answer has no older revision
    last = answer.revision;
    const now = await disk('tuning.scene');
    if (step === 'save' && answer.ok) {
      expect(await bakes(dir)).toBe(answer.digest); // law 8: what is saved bakes to the digest answered
      expect(now).toBe(session.text.get('tuning.scene'));
      for (const [path, e] of edits) if (!e.seen) expect(valueIn(now, path)).toBe(e.value); // law 9: nothing changed underneath is overwritten
      expected = now;
    }
    expect(now).toBe(expected); // law 8: no file's bytes change but by an edit or a save
    const changed = await held();
    for (const [path, value] of accepted) {
      const kept = changed.some(c => c.path === path && c.is === value) || valueIn(now, path) === value;
      expect(kept).toBe(true); // law 9: no session value is discarded
    }
  }
}

function orders() {
  const out = [];
  for (const x of KINDS) for (const y of KINDS) for (const z of KINDS) out.push([x, y, z]);
  return out;
}

async function every(kind) {
  let ran = 0;
  for (const paths of [['Tuning/default/bell_radius', 'Tuning/default/bell_radius'], ['Tuning/default/bell_radius', 'Tuning/default/sense_radius']]) {
    for (const order of orders()) {
      try {
        await run(kind, order, paths);
      } catch (e) {
        throw new Error(`${order.join(', ')} over ${new Set(paths).size} path(s): ${e.message}`);
      }
      ran += 1;
    }
  }
  return ran;
}

class NoStale extends Session {
  stale() {
    return false;
  }
}
class IgnoresConflicts extends Session {
  async save() {
    await this.refresh();
    this.conflicts.clear();
    return super.save();
  }
}

test('every order of two writers over one path and two ends in a state the laws allow', async () => {
  expect(await every(Session)).toBe(128);
});

class DropsSessionValue extends Session {
  async refresh() {
    await super.refresh();
    if (this.conflicts.size) {
      this.text = this.disks();
      this.view = new Map(this.base);
    }
  }
}
for (const seeded of [NoStale, IgnoresConflicts, DropsSessionValue]) {
  test(`seed ${seeded.name}: some order of two writers is refused`, async () => {
    const refusal = await every(seeded).then(() => null, e => e.message);
    if (process.env.TUNE_SEEDS) console.log(`${seeded.name} refused at ${refusal?.split("\n").slice(0, 4).join(" | ")}`);
    expect(refusal).toBeString();
  });
}
