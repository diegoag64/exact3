// Semantic reference for disk structure and description changes; text is read independently.
import { afterAll, beforeAll, expect, test } from 'bun:test';
import { mkdtemp, readFile, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { basename, join } from 'node:path';
import { checkerBinary, resident } from '../checker.mjs';
import { Session } from '../session.mjs';
import { effectiveRows, parseValue, scene, saveLaw, lawCounts } from './save-law.mjs';
import { Conservation } from './conservation.mjs';

const block = process.env.TUNE_LOOK_BLOCKS ? 'looks' : 'table';
const initial = block + ' of Row\n  clear {guard: 7, p: {a: 1, b: 2}, extra: 5} // clear\n  other {guard: 8, p: {a: 1, b: 4}} // other\n';
const defaults = { Row: parseValue('{p: {a: 1, b: 1}, extra: 5}') };
const read = text => {
  const out = {};
  function visit(value, path) {
    if (value && typeof value === 'object') for (const [key, child] of Object.entries(value)) visit(child, `${path}/${key}`);
    else out[path] = value;
  }
  for (const [row, value] of Object.entries(effectiveRows(text, defaults))) visit(value, row);
  return out;
};
const readFiles = files => Object.assign({}, ...Object.values(files).map(read));
const unique = files => {
  const rows = Object.values(files).flatMap(text => Object.keys(scene(text)));
  return new Set(rows).size === rows.length && Object.values(files).flatMap(text => [...text.matchAll(/(?:table|looks) of Row/g)]).length <= 1;
};
const diskFiles = io => Object.fromEntries([...io.bytes].filter(([n]) => n.endsWith('.scene')).map(([n, b]) => [n, b.toString()]));
class Model {
  constructor() {
    this.disk = { 'row.scene': initial };
    this.seenDisk = JSON.stringify(this.disk);
    this.base = read(initial);
    this.values = { ...this.base };
    this.conflicts = new Set();
    this.written = ['Row/clear/p', 'Row/other/p'];
  }
  changes() { return Object.keys(this.values).filter(p => this.values[p] !== this.base[p]); }
  refresh() {
    if (JSON.stringify(this.disk) === this.seenDisk) return true;
    if (!unique(this.disk)) return false;
    const disk = readFiles(this.disk), pending = this.changes();
    if (pending.some(p => !(p in disk))) return false;
    const next = { ...disk };
    for (const path of pending) {
      if (disk[path] === this.values[path]) this.conflicts.delete(path);
      else {
        if (disk[path] !== this.base[path]) this.conflicts.add(path);
        next[path] = this.values[path];
      }
    }
    this.written = Object.values(this.disk).flatMap(text => Object.entries(scene(text))).filter(([, row]) => row.children.p).map(([p]) => `${p}/p`);
    for (const path of pending) if (path.includes('/p/')) this.written.push(path.slice(0, path.lastIndexOf('/')));
    this.base = disk; this.values = next; this.seenDisk = JSON.stringify(this.disk);
    return true;
  }
  set(path, value) {
    if (!this.refresh() || !(path in this.values)) return;
    if (path.includes('/p/') && !this.written.includes(path.slice(0, path.lastIndexOf('/')))) return;
    this.values[path] = value;
    this.conflicts.delete(path);
  }
  revert(path) {
    if (!this.refresh() && !this.changes().some(p => Object.values(this.disk).filter(text => p in read(text)).length !== 1)) return;
    const gone = this.changes().filter(p => !path || p === path);
    for (const p of gone) { this.values[p] = this.base[p]; this.conflicts.delete(p); }
    if (gone.length) { this.seenDisk = null; this.refresh(); }
  }
}
class Files {
  constructor() { this.bytes = new Map([['row.scene', Buffer.from(initial)]]); }
  async readdir() { return [...this.bytes.keys()].filter(n => n.endsWith('.scene')); }
  async readFile(path) {
    const bytes = this.bytes.get(basename(path));
    if (!bytes) throw Object.assign(new Error('missing file'), { code: 'ENOENT' });
    return bytes;
  }
  async writeFile(path, bytes) { this.bytes.set(basename(path), Buffer.from(bytes)); }
  async rename(a, b) { this.bytes.set(basename(b), this.bytes.get(basename(a))); this.bytes.delete(basename(a)); }
}
let root, checker, sequences = 0, comparisons = 0;
let lawStart;
const lawReading = () => Object.fromEntries(Object.entries(lawCounts).map(([k, n]) => [k, n - lawStart[k]]));
beforeAll(async () => {
  lawStart = { ...lawCounts };
  root = await mkdtemp(join(tmpdir(), 'tune-walks-'));
  const run = Bun.spawn(['cargo', 'test', '--manifest-path', 'game/Cargo.toml', '-p', 'exact-game-scene-text', '--lib', 'model_walk_descriptions', '--quiet'], {
    env: { ...process.env, TUNE_WALKS: root }, stdout: 'ignore', stderr: 'inherit',
  });
  expect(await run.exited).toBe(0);
  checker = resident(await checkerBinary());
}, 600_000);
afterAll(async () => {
  console.log(`structural model: ${sequences} sequences, ${comparisons} comparisons; save law ${JSON.stringify(lawReading())}`);
  await checker?.close(); await rm(root, { recursive: true, force: true });
});
const ops = ['set-a', 'back-spelled', 'set-b', 'set-extra', 'set-other', 'remove-field', 'remove-record', 'write-omitted', 'sibling', 'remove-row', 'rename-row', 'reorder', 'comment', 'revert', 'revert-a', 'save', 'move-row', 'empty-file', 'delete-file', 'duplicate-row'];
const state = session => Object.fromEntries(['disk', 'text', 'base', 'view', 'conflicts', 'touched', 'pathTouched', 'revision', 'last', 'broken', 'descriptionBytes'].map(k => [k, session[k] instanceof Map ? new Map(session[k]) : session[k]]));
async function step(op, model, session, io) {
  const setters = { 'back-spelled': ['Row/clear/p/a', 1], 'set-a': ['Row/clear/p/a', 3], 'set-b': ['Row/clear/p/b', 6], 'set-extra': ['Row/clear/extra', 9], 'set-other': ['Row/other/p/a', 7] };
  if (setters[op]) {
    model.set(...setters[op]);
    await session.changed();
    await session.set(setters[op][0], op === 'back-spelled' ? '1.00' : String(setters[op][1]), session.revision);
  } else if (op.startsWith('revert')) {
    const path = op === 'revert-a' ? 'Row/clear/p/a' : undefined;
    model.revert(path); await session.revert(path);
  } else if (op === 'save') {
    const before = { ...model.disk }, changed = model.changes();
    const expected = model.refresh() && !model.conflicts.size;
    const answer = await session.save();
    expect(answer.ok).toBe(expected);
    const saved = diskFiles(io);
    for (const file of new Set([...Object.keys(before), ...Object.keys(saved)])) {
      saveLaw(before[file] ?? '', saved[file] ?? '', answer.ok ? changed : [], defaults);
    }
    if (answer.ok) {
      expect(readFiles(saved)).toEqual(model.values);
      model.disk = saved; model.base = { ...model.values }; model.seenDisk = null; model.refresh();
    }
  } else {
    const file = Object.keys(model.disk).find(n => model.disk[n].includes('  clear ')) ?? 'row.scene';
    const lines = (model.disk[file] ?? '').split('\n');
    const i = lines.findIndex(s => s.startsWith('  clear '));
    if (i >= 0) {
      if (op === 'remove-field') lines[i] = lines[i].replace(/, extra: [\d.]+/, '');
      if (op === 'remove-record') lines[i] = lines[i].replace(/, p: \{[^}]*\}/, '');
      if (op === 'write-omitted' && !lines[i].includes('extra:')) lines[i] = lines[i].replace('guard: 7', 'guard: 7, extra: 8');
      if (op === 'sibling') lines[i] = lines[i].replace(/b: [\d.]+/, 'b: 10');
      if (op === 'remove-row') lines.splice(i, 1);
      if (op === 'rename-row') lines[i] = lines[i].replace('clear {', 'renamed {');
      if (op === 'duplicate-row') {
        const destination = file === 'row.scene' ? 'moved.scene' : 'row.scene';
        model.disk[destination] = block + ' of Row\n' + lines[i] + '\n';
      }
    }
    if (op === 'reorder') lines.splice(1, Math.max(0, lines.length - 2), ...lines.slice(1, -1).reverse());
    if (op === 'comment' && lines[0]) lines[0] = block + ' of Row // changed';
    model.disk[file] = lines.join('\n');
    if (op === 'move-row') {
      const destination = file === 'row.scene' ? 'moved.scene' : 'row.scene';
      model.disk[destination] = model.disk[file];
      model.disk[file] = '';
    }
    if (op === 'empty-file') model.disk['row.scene'] = '';
    if (op === 'delete-file') delete model.disk['row.scene'];
    io.bytes = new Map(Object.entries(model.disk).map(([n, text]) => [n, Buffer.from(text)]));
  }
  comparisons += 1;
  expect(readFiles(Object.fromEntries(session.text))).toEqual(model.values);
  expect(session.changes.map(c => c.path).sort()).toEqual(model.changes().sort());
  expect([...session.conflicts.keys()].sort()).toEqual([...model.conflicts].sort());
  expect(diskFiles(io)).toEqual(model.disk);
}
async function explore(first) {
  const model = new Model(), io = new Files();
  const session = await new Session({ checker, description: join(root, 'walk'), dir: root, io }).open();
  const judge = new Conservation(session, () => io.bytes, defaults);
  async function walk(order) {
    if (order.length === 4) { sequences += 1; return; }
    for (const op of order.length ? ops : [first]) {
      const held = state(session), reference = structuredClone(model), disk = new Map(io.bytes), edits = [...judge.pending];
      try { await step(op, model, session, io); await judge.check(op); await walk([...order, op]); }
      catch (e) { throw new Error(`${[...order, op].join(', ')}: ${e.message}`); }
      Object.assign(session, held); Object.assign(model, reference); io.bytes = disk; judge.pending = edits;
    }
  }
  await walk([]);
}
for (const op of ops) test(`structural model depth four: ${op}`, () => explore(op), 60_000);

test('model description walks remove, revert, change type and change back', async () => {
  for (const mode of ['removed', 'integer']) for (const other of [false, true]) for (const recovery of ['revert', 'all', 'back']) {
    const io = new Files();
    const session = await new Session({ checker, description: join(root, 'walk'), dir: root, io }).open();
    const judge = new Conservation(session, () => io.bytes, defaults);
    const before = await session.describe();
    await session.set('Row/clear/p/a', '3.5', session.revision);
    if (other) await session.set('Row/other/guard', '9', session.revision);
    session.description = join(root, mode);
    await judge.check('description');
    const blocked = await session.describe();
    expect(blocked.description).toBe(before.description);
    expect(blocked.broken.paths).toEqual(['Row/clear/p/a']);
    expect(blocked.types.Row[0].fields.find(f => f.name === 'p').fields[0].shape.kind).toBe('f32');
    const values = readFiles(Object.fromEntries(session.text));
    expect(values['Row/clear/p/a']).toBe(3.5);
    if (mode === 'removed') {
      // The new description's disk no longer writes its removed field.
      io.bytes.set('row.scene', Buffer.from(initial.replaceAll(/, p: \{[^}]*\}/g, '')));
      await judge.check('disk-remove-record');
    }
    if (recovery === 'back') {
      session.description = join(root, 'walk');
      await judge.check('description-back');
      io.bytes.set('row.scene', Buffer.from(initial));
      await judge.check('disk-restore');
    } else expect((await session.revert(recovery === 'all' ? undefined : 'Row/clear/p/a')).ok).toBe(true);
    const adopted = await session.describe();
    expect(adopted.broken).toBeUndefined();
    const changed = (await session.changed()).changed;
    expect(changed.map(c => c.path).sort()).toEqual([...(recovery === 'back' ? ['Row/clear/p/a'] : []), ...(other && recovery !== 'all' ? ['Row/other/guard'] : [])].sort());
    const disk = io.bytes.get('row.scene').toString();
    expect((await session.save()).ok).toBe(true);
    saveLaw(disk, io.bytes.get('row.scene').toString(), changed, defaults);
  }
  console.log('model description walks: 12 (removed/type × second edit × revert path/all/change back)');
});

test('a description refused by saved text keeps recovery available with no blocking pending path', async () => {
  const io = new Files();
  const session = await new Session({ checker, description: join(root, 'walk'), dir: root, io }).open();
  const judge = new Conservation(session, () => io.bytes, defaults);
  await session.set('Row/clear/p/a', '3.5', session.revision);
  let disk = io.bytes.get('row.scene').toString();
  let changed = (await session.changed()).changed;
  expect((await session.save()).ok).toBe(true);
  saveLaw(disk, io.bytes.get('row.scene').toString(), changed, defaults);
  await session.set('Row/other/guard', '9', session.revision);
  session.description = join(root, 'integer');
  await judge.check('description');
  expect((await session.describe()).broken.paths).toEqual([]);
  disk = io.bytes.get('row.scene').toString();
  changed = (await session.changed()).changed;
  expect((await session.save()).ok).toBe(false);
  saveLaw(disk, io.bytes.get('row.scene').toString(), [], defaults);
  expect((await session.revert()).ok).toBe(true);
  expect((await session.describe()).broken.paths).toEqual([]);
  io.bytes.set('row.scene', Buffer.from(io.bytes.get('row.scene').toString().replace('a: 3.5', 'a: 3')));
  await judge.check('disk-repair');
  expect((await session.describe()).broken).toBeUndefined();
});
