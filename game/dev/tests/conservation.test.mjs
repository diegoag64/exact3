import { afterAll, beforeAll, expect, test } from 'bun:test';
import { mkdtemp, readFile, readdir, writeFile, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { checkerBinary, resident } from '../checker.mjs';
import { Session } from '../session.mjs';
import { LIGHT, OTHER } from './model.mjs';
import { Conservation } from './conservation.mjs';
import { parseValue, saveLaw } from './save-law.mjs';

let root, checker;
beforeAll(async () => {
  root = await mkdtemp(join(tmpdir(), 'tune-conservation-'));
  const child = Bun.spawn(['cargo', 'test', '--manifest-path', 'game/Cargo.toml', '-p', 'exact-game-scene-text', '--lib', 'panel_descriptions_round_trip', '--quiet'], {
    env: { ...process.env, TUNE_DESCRIPTIONS: root }, stdout: 'ignore', stderr: 'inherit',
  });
  expect(await child.exited).toBe(0);
  checker = resident(await checkerBinary());
}, 600_000);
afterAll(async () => { await checker?.close(); await rm(root, { recursive: true, force: true }); });

async function open(Kind = Session) {
  const dir = await mkdtemp(join(root, 'files-'));
  await writeFile(join(dir, 'light.scene'), LIGHT);
  await writeFile(join(dir, 'a.scene'), OTHER);
  const session = await new Kind({ checker, description: join(root, 'light'), dir }).open();
  const disk = async () => new Map(await Promise.all((await readdir(dir)).filter(n => n.endsWith('.scene')).map(async n => [n, await readFile(join(dir, n), 'utf8')])));
  const judge = new Conservation(session, disk, { Light: parseValue('{fill: 0}') });
  return { session, dir, disk, judge };
}
async function moved(Kind = Session, deleted = false, blocked = false) {
  const { session, dir, disk, judge } = await open(Kind);
  if (blocked) await session.set('Light/clear/fill', '2', session.revision);
  await session.set('Other/clear/value', '6', session.revision);
  if (blocked) {
    session.description = join(root, 'removed');
    await judge.check('description');
    await session.changed();
  }
  await writeFile(join(dir, 'b.scene'), OTHER);
  await judge.check('file-added');
  await writeFile(join(dir, 'a.scene'), '');
  await judge.check('file-emptied');
  if (deleted) await rm(join(dir, 'a.scene'));
  await judge.check(deleted ? 'move-delete' : 'move-empty');
  const before = await disk();
  const held = Object.fromEntries(['disk', 'text', 'base', 'view', 'conflicts', 'revision', 'last'].map(k => [k, session[k] instanceof Map ? new Map(session[k]) : session[k]]));
  const answer = await session.save();
  if (blocked) {
    expect(answer).toMatchObject({ ok: false, refused: 'description', paths: ['Light/clear/fill'] });
    expect(await disk()).toEqual(before);
    for (const [key, value] of Object.entries(held)) expect(session[key]).toEqual(value);
    expect(answer.broken).toEqual(session.broken);
    expect((await session.set('Other/clear/value', '8', session.revision)).ok).toBe(false);
    expect((await session.revert('Light/clear/fill')).ok).toBe(true);
    expect(session.broken).toBeNull();
    expect((await session.save()).ok).toBe(true);
    expect(await readFile(join(dir, 'b.scene'), 'utf8')).toBe(OTHER.replace('4', '6'));
  } else {
    expect(answer.ok).toBe(true);
    expect(answer.saved).toEqual(['b.scene']);
    expect(await readFile(join(dir, 'b.scene'), 'utf8')).toBe(OTHER.replace('4', '6'));
    expect(session.changes).toEqual([]);
    expect(session.base.get('Other/clear/value').file).toBe('b.scene');
  }
}
test('a refused description refuses save and conserves both edits after a row moves', () => moved(Session, false, true));
for (const deleted of [false, true]) test(`ordinary save follows a moved row; source ${deleted ? 'deleted' : 'empty'}`, () => moved(Session, deleted));

test('the value judge distinguishes integers beyond the safe-number range', () => {
  const before = 'table of Row\n clear {}';
  const after = 'table of Row\n clear {p: {a: 2, b: 9007199254740993}}';
  expect(() => saveLaw(before, after, ['Row/clear/p/a'], { Row: parseValue('{p: {a: 1, b: 9007199254740992}}') })).toThrow('untouched value Row/clear/p/b');
});
test('the value judge refuses trailing input', () => {
  expect(() => parseValue('1 junk')).toThrow();
});

// These boundary mutations are judged only by conservation, before scenario assertions.
class PartialSaveLosesMovedRow extends Session {
  async save() {
    await this.refresh();
    if (!this.broken) return super.save();
    const change = this.changes.find(c => c.path === 'Other/clear/value');
    const candidate = new Map(await Promise.all((await readdir(this.dir)).filter(n => n.endsWith('.scene')).map(async n => [n, await readFile(join(this.dir, n), 'utf8')])));
    const done = await this.merge(candidate, { ...change, is: change.value });
    if (!done.ok) throw new Error('seed candidate did not splice');
    candidate.set(done.file, done.text);
    await writeFile(join(this.dir, change.file), candidate.get(change.file));
    this.text.set(change.file, candidate.get(change.file));
    for (const [path, value] of this.base) if (value.file === change.file) this.base.delete(path);
    this.view = new Map((await this.ask('inspect', this.text)).values.map(v => [v.path, v]));
    return { ok: true, broken: this.broken };
  }
}
class WritesOldFile extends Session {
  async save() {
    const oldFile = this.changes.find(c => c.path === 'Other/clear/value')?.file;
    const io = this.io;
    this.io = { ...io, rename: (from, to) => io.rename(from, oldFile ? join(this.dir, oldFile) : to) };
    try { return await super.save(); } finally { this.io = io; }
  }
}
class ClearsBeforeRename extends Session {
  async save() {
    const io = this.io;
    this.io = { ...io, rename: (from, to) => {
      this.base = new Map(this.view);
      return io.rename(from, to);
    } };
    try { return await super.save(); } finally { this.io = io; }
  }
}
async function interrupted(Kind) {
  const { session } = await open(Kind);
  await session.set('Other/clear/value', '6', session.revision);
  session.io = { ...session.io, rename: () => { throw new Error('interrupted before rename'); } };
  try { await session.save(); } catch (e) { if (e.message !== 'interrupted before rename') throw e; }
}
for (const [Kind, run] of [
  [PartialSaveLosesMovedRow, kind => moved(kind, false, true)],
  [WritesOldFile, kind => moved(kind)],
  [ClearsBeforeRename, interrupted],
]) test(`conservation alone refuses ${Kind.name}`, async () => {
  await run(Session);
  const failure = await run(Kind).then(() => '', e => e.message);
  expect(failure).toContain('edit conservation after save: Other/clear/value');
  console.log(`${Kind.name}: ${failure.split('\n')[0]}`);
});
