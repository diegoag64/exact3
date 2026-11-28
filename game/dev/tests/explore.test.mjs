// Every prefix through five operations is compared without an observing request
// refreshing the session. File operations are a byte-preserving boundary double.
import { afterAll, beforeAll, expect, test } from 'bun:test';
import { mkdtemp, readFile, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, basename } from 'node:path';
import { checkerBinary, resident } from '../checker.mjs';
import { Session } from '../session.mjs';
import { saveLaw, parseValue, lawCounts } from './save-law.mjs';
import { Model, fields, leaves, put, read } from './model.mjs';
import { Conservation } from './conservation.mjs';
const defaults = { Light: parseValue('{near: {x: 0, y: 0}, far: {x: 0, y: 0}, fill: 0, fade: 0t, tint: #000000, glow: none, at: (0, 0)}') };

let root, checker, comparisons = 0, mainComparisons = 0;
let lawStart;
const lawReading = () => Object.fromEntries(Object.entries(lawCounts).map(([k, n]) => [k, n - lawStart[k]]));
beforeAll(async () => {
  lawStart = { ...lawCounts };
  root = await mkdtemp(join(tmpdir(), 'tune-explore-'));
  const child = Bun.spawn(['cargo', 'test', '--manifest-path', 'game/Cargo.toml', '-p', 'exact-game-scene-text', '--lib', 'panel_descriptions_round_trip', '--quiet'], {
    env: { ...process.env, TUNE_DESCRIPTIONS: root }, stdout: 'ignore', stderr: 'inherit',
  });
  expect(await child.exited).toBe(0);
  checker = resident(await checkerBinary());
}, 600_000); // Building fixtures may wait for another Cargo command.
afterAll(async () => {
  console.log(`model save law: ${JSON.stringify(lawReading())}`);
  console.log(`model exploration: ${mainComparisons} prefix comparisons, depth 5, 15 operations, two files; ${comparisons - mainComparisons} seed comparisons`);
  await checker?.close();
  await rm(root, { recursive: true, force: true });
});

export const operations = ['set', 'list', 'element', 'back', 'revert', 'disk', 'comment', 'invalid', 'shape', 'save', 'interrupt', 'other', 'disk-element', 'disk-other', 'field-back'];
class Files {
  constructor(disk) { this.bytes = new Map(Object.entries(disk).map(([n, s]) => [n, Buffer.from(s)])); }
  async readdir() { return [...this.bytes.keys()]; }
  async readFile(p) { return Buffer.from(this.bytes.get(basename(p))); }
  async writeFile(p, b) { this.bytes.set(basename(p), Buffer.from(b)); }
  async rename(a, b) {
    if (this.interrupted) throw new Error('interrupted before rename');
    this.bytes.set(basename(b), this.bytes.get(basename(a)));
    this.bytes.delete(basename(a));
  }
}
function state(session) {
  return Object.fromEntries(['disk', 'text', 'base', 'view', 'conflicts', 'touched', 'pathTouched', 'revision', 'last', 'broken', 'description', 'descriptionBytes'].map(k => [k, session[k] instanceof Map ? new Map(session[k]) : session[k]]));
}
const sorted = rows => rows.toSorted((a, b) => a.path.localeCompare(b.path));
function compare(session, model, io, order) {
  comparisons += 1;
  try {
    expect(Object.fromEntries(session.text)).toEqual(model.text);
    expect(sorted(leaves(session.changes.map(({ path, was, value }) => ({ path, was, is: value }))))).toEqual(sorted(model.changed()));
    expect(sorted([...session.conflicts.values()].map(({ identity, ...c }) => c))).toEqual(sorted(model.conflicts));
    for (const [name, text] of Object.entries(model.disk)) expect(io.bytes.get(name)).toEqual(model.rawDisk?.[name] ?? Buffer.from(text));
  } catch (e) { throw new Error(`${order.join(', ')}: ${e.message}`); }
}
async function step(session, model, io, op) {
  const setters = { set: [fields[0], '9.5'], list: ['Light/clear/colour', '[0, 0, 0]'], element: [fields[1], '2'], back: [fields[1], read(model.base['light.scene'], fields[1])], other: [fields[4], '6'], 'field-back': [fields[0], read(model.base['light.scene'], fields[0])] };
  if (setters[op]) {
    model.set(...setters[op]);
    // Refresh can advance the revision; this caller has not seen that disk edit.
    await session.changed();
    await session.set(...setters[op], session.revision);
  } else if (op === 'revert') {
    model.revert();
    await session.revert();
  } else if (op === 'save' || op === 'interrupt') {
    const before = new Map(io.bytes), pending = model.changed();
    model.save(op === 'interrupt');
    io.interrupted = op === 'interrupt';
    try { await session.save(); } catch (e) { if (e.message !== 'interrupted before rename') throw e; }
    io.interrupted = false;
    for (const [file, bytes] of before) if (file.endsWith('.scene')) saveLaw(bytes.toString(), io.bytes.get(file).toString(), pending, defaults);
  } else if (op === 'shape') {
    model.integer = true;
    session.description = join(root, 'integer');
  } else {
    const file = op === 'disk-other' ? 'other.scene' : 'light.scene';
    let text = model.disk[file];
    if (op === 'disk') text = put(text, fields[0], '7');
    if (op === 'disk-element') text = put(text, fields[1], '5');
    if (op === 'disk-other') text = put(text, fields[4], '8');
    if (op === 'invalid') text = put(text, fields[0], 'true');
    if (op === 'comment') text += '// changed\n';
    model.disk[file] = text;
    io.bytes.set(file, Buffer.from(text));
  }
}
async function explore(prefix, kind = Session, depth = 5) {
  const model = new Model(), io = new Files(model.disk);
  const session = await new kind({ checker, description: join(root, 'light'), dir: root, io }).open();
  const judge = new Conservation(session, () => io.bytes, defaults);
  async function walk(order) {
    if (order.length === depth) return;
    const choices = order.length < prefix.length ? [prefix[order.length]] : operations;
    for (const op of choices) {
      const before = state(session), reference = structuredClone(model), bytes = new Map(io.bytes), edits = [...judge.pending];
      const next = [...order, op];
      await step(session, model, io, op);
      await judge.check(op);
      compare(session, model, io, next);
      if (depth === 5 && prefix.length === 2) mainComparisons += 1;
      await walk(next);
      Object.assign(session, before);
      Object.assign(model, reference);
      io.bytes = bytes;
      judge.pending = edits;
    }
  }
  await walk([]);
}

// Shards keep each hang watchdog at 60 seconds; no assertion reads elapsed time.
for (const a of operations) for (const b of operations) {
  test(`model depth five: ${a}, ${b}`, () => explore([a, b]), 60_000);
}

class ReplaysOldList extends Session {
  async refresh() {
    const changed = this.disk.size && [...this.disk].some(([n, d]) => !this.io.bytes.get(n).equals(d.bytes));
    if (changed && this.text.get('light.scene')?.includes('colour: [1, 0, 0]')) {
      this.text.set('light.scene', this.text.get('light.scene').replace('[1, 0, 0]', '[0, 0, 0]'));
      this.view = new Map((await this.ask('inspect', this.text)).values.map(v => [v.path, v]));
    }
    return super.refresh();
  }
}
class RepairsInvalidDisk extends Session {
  async refresh() {
    const bytes = this.io.bytes.get('light.scene');
    if (bytes?.includes('sun: true')) this.io.bytes.set('light.scene', Buffer.from(bytes.toString().replace('sun: true', 'sun: 9.5')));
    return super.refresh();
  }
}
class WritesBeforeBake extends Session {
  async save() {
    for (const [file, text] of this.text) await this.io.writeFile(join(this.dir, file), text);
    return super.save();
  }
}
for (const [kind, order] of [[ReplaysOldList, ['list', 'back', 'comment', 'save']], [RepairsInvalidDisk, ['set', 'invalid', 'save']], [WritesBeforeBake, ['set', 'shape', 'save']]]) {
  test(`model refuses ${kind.name}`, async () => {
    await explore(order, Session, order.length);
    const failure = await explore(order, kind, order.length).then(() => '', e => e.message);
    expect(failure).toMatch(/expect\(received\)|untouched value|bytes outside changed|edit conservation/);
    console.log(`${kind.name} comparison refusal: ${failure.split(': expect')[0]}`);
  });
}

class LossyDecode extends Session {
  async refresh() {
    const bytes = this.io.bytes.get('light.scene');
    if (bytes) this.io.bytes.set('light.scene', Buffer.from(bytes.toString('utf8')));
    return super.refresh();
  }
}
test('the model comparison refuses lossy UTF-8 decoding', async () => {
  async function run(kind) {
    const model = new Model(), io = new Files(model.disk);
    const session = await new kind({ checker, description: join(root, 'light'), dir: root, io }).open();
  const judge = new Conservation(session, () => io.bytes, defaults);
    model.disk['light.scene'] += '// \ufffd\n';
    model.rawDisk = { 'light.scene': Buffer.concat([Buffer.from(model.disk['light.scene'].replace('\ufffd\n', '')), Buffer.from([255, 10])]) };
    io.bytes.set('light.scene', model.rawDisk['light.scene']);
    await session.changed();
    model.refresh();
    compare(session, model, io, ['utf8']);
  }
  await run(Session);
  const failure = await run(LossyDecode).then(() => '', e => e.message);
  expect(failure).toContain('utf8: expect(received)');
  console.log('LossyDecode comparison refusal: utf8');
});
