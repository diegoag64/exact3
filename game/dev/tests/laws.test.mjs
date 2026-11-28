// LLP 1183.012 laws 7 to 10 over a tuning session, each with the seeds it refuses.
import { afterAll, beforeAll, expect, setDefaultTimeout, test } from 'bun:test';
import { writeFile } from 'node:fs/promises';
import { join } from 'node:path';
import { newer, Session } from '../session.mjs';
import { TUNING, bakes, open, refuses, shared_, tidy } from './harness.mjs';

setDefaultTimeout(60_000); // a watchdog for a hang, and no bound on work
beforeAll(shared_, 600_000); // builds the checker and the description
afterAll(tidy);

const RADIUS = 'Tuning/default/bell_radius', SENSE = 'Tuning/default/sense_radius';

// Law 7: a set older than its path's last change is refused with the newer value.
async function stale(kind) {
  const { session } = await open(kind);
  const seen = (await session.describe()).revision;
  const other = await session.set(RADIUS, '9', seen);
  expect(other.ok).toBe(true);
  const late = await session.set(RADIUS, '10', seen);
  expect([late.ok, late.refused, late.value, late.revision]).toEqual([false, 'stale', '9', other.revision]);
  expect((await session.set(SENSE, '14', seen)).ok).toBe(true);
  expect((await session.set(RADIUS, '10', late.revision)).ok).toBe(true);
  expect((await session.changed()).changed.map(c => [c.path, c.is])).toEqual([[RADIUS, '10'], [SENSE, '14']]);
}

class NoStale extends Session {
  stale() {
    return false;
  }
}

test('law 7: a stale set is refused and the answer holds the newer value', () => stale(Session));
test('law 7 seed: a session that applies a stale set is refused', () => refuses(NoStale, stale));

// Law 7: a part is installed only over an older revision, so answers that cross change nothing.
async function late(installs) {
  const { session } = await open();
  const seen = (await session.describe()).revision;
  const first = session.set(RADIUS, '9', seen), second = session.set(SENSE, '14', seen + 1);
  const [a, b] = await Promise.all([first, second]);
  expect(b.revision).toBeGreaterThan(a.revision);
  let installed = null;
  for (const answer of [b, a]) if (installs(installed, answer)) installed = answer;
  expect(installed).toBe(b);
}

test('law 7: a late answer is known by its revision and not installed', () => late(newer));
test('law 7 seed: installing every answer that arrives is refused', async () => {
  await late(newer);
  await expect(late((_, answer) => answer.ok)).rejects.toThrow();
});

// Law 8: before a save no file's bytes change; after one the file bakes to the digest last
// answered, and outside the changed values it is byte for byte the old one.
async function saving(kind) {
  const { session, dir, disk } = await open(kind);
  let seen = (await session.describe()).revision, answer;
  for (const v of ['9', '9.5', '10.75']) seen = (answer = await session.set(RADIUS, v, seen)).revision;
  answer = await session.set('Tuning/storm/round', '95s', seen);
  expect(await disk('tuning.scene')).toBe(TUNING);
  const saved = await session.save();
  expect(saved.ok).toBe(true);
  expect(saved.digest).toBe(answer.digest);
  expect(await bakes(dir)).toBe(saved.digest);
  expect(await disk('tuning.scene')).toBe(TUNING.replace('bell_radius: 8.25', 'bell_radius: 10.75').replace('round: 90s', 'round: 95s'));
  expect((await session.changed()).changed).toEqual([]);
}

class WritesOnSet extends Session {
  async set(...request) {
    const answer = await super.set(...request);
    await writeFile(join(this.dir, 'tuning.scene'), this.text.get('tuning.scene'));
    return answer;
  }
}
class DropsComments extends Session {
  async save() {
    const io = this.io;
    this.io = { ...io, writeFile: (file, text) => io.writeFile(file, text.replace(/ *\/\/[^\n]*/g, '')) };
    try { return await super.save(); } finally { this.io = io; }
  }
}
class AnswersOldPart extends Session {
  async open() {
    await super.open();
    this.opened = this.last;
    return this;
  }
  async save() {
    return { ...(await super.save()), digest: this.opened.digest };
  }
}

test('law 8: a save writes only the changed values and bakes to the digest answered', () => saving(Session));
test('law 8 seed: a session that writes on set is refused', () => refuses(WritesOnSet, saving));
test('law 8 seed: a save that rewrites the text outside its values is refused', () => refuses(DropsComments, saving));
test('law 8 seed: a save that answers another part is refused', () => refuses(AnswersOldPart, saving));

// Law 9: a value changed underneath is never overwritten, an open conflict saves nothing, and
// text that does not check is never written over.
async function underneath(kind) {
  const { session, disk, edit } = await open(kind);
  const seen = (await session.describe()).revision;
  expect((await session.set(RADIUS, '9', seen)).ok).toBe(true);
  await edit('tuning.scene', 'bell_radius: 8.25', 'bell_radius: 7');
  const refused = await session.save();
  expect(await disk('tuning.scene')).toBe(TUNING.replace('bell_radius: 8.25', 'bell_radius: 7'));
  expect([refused.ok, refused.refused]).toEqual([false, 'conflict']);
  expect(refused.conflicts.map(({ identity, ...c }) => c)).toEqual([{ path: RADIUS, file: 'tuning.scene', saved: '8.25', theirs: '7', ours: '9' }]);
  expect((await session.changed()).changed).toEqual([{ path: RADIUS, was: '7', is: '9' }]);
  expect((await session.set(RADIUS, '9', refused.revision)).ok).toBe(true);
  await edit('tuning.scene', 'sense_radius: 9.75', 'sense_radius: 8');
  expect((await session.save()).ok).toBe(true);
  expect(await disk('tuning.scene')).toBe(TUNING.replace('bell_radius: 8.25', 'bell_radius: 9').replace('sense_radius: 9.75', 'sense_radius: 8'));
}

async function broken(kind) {
  const { session, disk, edit } = await open(kind);
  const seen = (await session.describe()).revision;
  const set = await session.set(RADIUS, '9', seen);
  await edit('tuning.scene', 'sense_radius: 13', 'sense_radius: "near"');
  const refused = await session.save();
  expect(await disk('tuning.scene')).toBe(TUNING.replace('sense_radius: 13', 'sense_radius: "near"'));
  expect([refused.ok, refused.refused]).toEqual([false, 'refused']);
  expect(refused.diagnostics[0].id).toBe('K-value-kind');
  expect([session.last.digest, (await session.changed()).changed.length]).toEqual([set.digest, 1]);
}

class IgnoresConflicts extends Session {
  async save() {
    await this.refresh();
    this.conflicts.clear();
    return super.save();
  }
}
class Blind extends Session {
  async save() {
    for (const file of new Set(this.changes.map(c => c.file))) await writeFile(join(this.dir, file), this.text.get(file));
    this.base = new Map(this.view);
    return { ok: true, revision: this.revision };
  }
}
class TakesBroken extends Session {
  async ask(op, files, more) {
    const answer = await super.ask(op, files, more);
    return ['inspect', 'bake'].includes(op) && !answer.ok ? { ok: true, part: '', digest: 'none' } : answer;
  }
}

test('law 9: a value changed underneath is a conflict, and nothing is saved while it is open', () => underneath(Session));
test('law 9 seed: a save that ignores an open conflict is refused', () => refuses(IgnoresConflicts, underneath));
test('law 9 seed: a save that writes the session text unseen is refused', async () => {
  await refuses(Blind, underneath);
  await refuses(Blind, broken);
});
test('law 9: text on disk that does not check is never written over', () => broken(Session));
test('law 9 seed: a session that takes text that does not check is refused', () => refuses(TakesBroken, broken));

// Law 10: a refused value changes neither the session nor the text, and the answer holds the
// checker's sentence.
async function refusedValue(kind) {
  const { session, disk } = await open(kind);
  const before = await session.describe();
  const answer = await session.set(RADIUS, 'true', before.revision);
  expect([answer.ok, answer.refused, answer.revision]).toEqual([false, 'refused', before.revision]);
  expect(answer.diagnostics[0].message).toBe('a word or a number where a decimal stands');
  expect(answer.message).toContain(RADIUS);
  for (const bad of ['9, sense_radius: 1', '9 // x', '']) expect((await session.set(RADIUS, bad, before.revision)).refused).toBe('value');
  expect(await session.describe()).toEqual(before);
  expect((await session.changed()).changed).toEqual([]);
  expect(await disk('tuning.scene')).toBe(TUNING);
}

class KeepsRefused extends Session {
  async set(path, value, revision) {
    const answer = await super.set(path, value, revision);
    if (answer.refused === 'refused') {
      this.text.set('tuning.scene', this.text.get('tuning.scene').replace('bell_radius: 8.25', `bell_radius: ${value}`));
      this.view = new Map((await this.ask('inspect', this.text)).values.map(v => [v.path, v]));
    }
    return answer;
  }
}

test('law 10: a refused value changes nothing and answers the checker sentence', () => refusedValue(Session));
test('law 10 seed: a session that keeps a refused value is refused', () => refuses(KeepsRefused, refusedValue));
