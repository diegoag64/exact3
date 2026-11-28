import { afterAll, beforeAll, expect, test } from 'bun:test';
import { mkdir, mkdtemp, readFile, writeFile, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { checkerBinary, resident } from '../checker.mjs';
import { Session } from '../session.mjs';
import { saveLaw, parseValue, effectiveRows, lawCounts } from './save-law.mjs';
import { Conservation } from './conservation.mjs';

let root, checker, cases;
let lawStart;
const lawReading = () => Object.fromEntries(Object.entries(lawCounts).map(([k, n]) => [k, n - lawStart[k]]));
beforeAll(async () => {
  lawStart = { ...lawCounts };
  root = await mkdtemp(join(tmpdir(), 'tune-shapes-'));
  await mkdir(join(root, 'work'));
  const child = Bun.spawn(['cargo', 'test', '--manifest-path', 'game/Cargo.toml', '-p', 'exact-game-scene-text', '--lib', 'generated_row_descriptions', '--quiet'], {
    env: { ...process.env, TUNE_SHAPES: root }, stdout: 'ignore', stderr: 'inherit',
  });
  expect(await child.exited).toBe(0);
  checker = resident(await checkerBinary());
  cases = (await readFile(join(root, 'manifest'), 'utf8')).trim().split('\n').map(JSON.parse);
}, 600_000);
afterAll(async () => { await checker?.close(); await rm(root, { recursive: true, force: true }); });

// Values and replacements are built without asking the implementation for its paths or spans.
function recipeValue([scalar, ...constructors]) {
  const old = scalar === 16 ? JSON.stringify('x//"\n') : scalar === 17 ? '-1' : scalar === 18 ? '0x10' : scalar === 19 ? '1_000' : scalar === 0 ? 'false' : scalar === 11 ? '"x"' : scalar === 12 ? 'Off' : '1';
  const next = scalar === 16 ? JSON.stringify('y//\\') : scalar === 17 ? '-2' : scalar === 18 ? '0x20' : scalar === 19 ? '2_000' : scalar === 0 ? 'true' : scalar === 11 ? '"y"' : scalar === 12 ? 'On' : '2';
  let v = scalar >= 13 && scalar <= 15 ? { text: scalar === 15 ? '()' : '{}', edits: [] }
    : { text: old, edits: [{ path: '', start: 0, end: old.length, value: next }] };
  function combine(prefix, separator, suffix, names) {
    const text = prefix + names.map(([, label]) => label + v.text).join(separator) + suffix;
    let at = prefix.length;
    const edits = names.flatMap(([name, label]) => {
      const offset = at + label.length;
      at = offset + v.text.length + separator.length;
      return v.edits.map(e => ({ ...e, path: `/${name}${e.path}`, start: offset + e.start, end: offset + e.end }));
    });
    return { text, edits };
  }
  for (const kind of constructors) {
    switch (kind) {
      case 0: case 1: v = combine('[', ', ', ']', [['0', ''], ['1', '']]); break;
      case 2: v = combine('{', ', ', '}', [['a', 'a: '], ['b', 'b: ']]); break;
      case 3: v = combine('(', ', ', ')', [['0', ''], ['1', '']]); break;
      case 9: case 10: {
        const start = 4, suffix = kind === 9 ? ', b: "x"}' : ', b: "x", c: false}';
        const text = `{a: ${v.text}${suffix}`;
        const b = text.indexOf('"x"', start + v.text.length);
        v = { text, edits: [...v.edits.map(e => ({ ...e, path: `/a${e.path}`, start: start + e.start, end: start + e.end })),
          { path: '/b', start: b, end: b + 3, value: '"y"' },
          ...(kind === 10 ? [{ path: '/c', start: text.length - 6, end: text.length - 1, value: 'true' }] : [])] };
        break;
      }
      case 4: break; // Positional one-member records are transparent in scene text.
      case 5: case 6: case 7: case 8: {
        const payload = kind === 7 ? combine('One {', ', ', '}', [['a', 'a: '], ['b', 'b: ']])
          : combine(kind === 8 ? 'some(' : 'One(', ', ', ')', kind === 6 ? [['0', ''], ['1', '']] : [['0', '']]);
        // V7 treats calls as a single editable value, including each payload-leaf mutation.
        v = { text: payload.text, edits: payload.edits.map(e => ({ path: '', start: 0, end: payload.text.length, value: payload.text.slice(0, e.start) + e.value + payload.text.slice(e.end) })) };
        break;
      }
      default: throw new Error(`no recipe for constructor ${kind}`);
    }
  }
  return v;
}
const singleRow = value => `${process.env.TUNE_LOOK_BLOCKS ? 'looks' : 'table'} of Row\n  clear { guard: 7, // inside the row\n    ${value === null ? '' : `p: ${value}, `}// same line\n  }\n`;
const row = value => singleRow(value) + singleRow(value).split('\n').slice(1).join('\n').replace('clear {', 'other {');
const commented = text => text.replaceAll('// inside the row', '// inside changed').replaceAll('// same line', '// same line changed');

async function property(c, mode, edit, mutate = x => x, phases = ['edit', 'save', 'remove'], Kind = Session) {
  const dir = join(root, 'work');
  const description = join(root, 'active');
  const bytes = await readFile(join(root, `${c.id}-${mode === 'required' ? 'required' : 'default'}`));
  await writeFile(description, bytes);
  const v = recipeValue(c.recipe), original = row(mode === 'omitted' ? null : v.text);
  await writeFile(join(dir, 'row.scene'), original);
  const agent = mutate(checker);
  const session = await new Kind({ checker: agent, description, dir }).open();
  const judge = new Conservation(session, async () => new Map([['row.scene', await readFile(join(dir, 'row.scene'), 'utf8')]]), { Row: parseValue(`{p: ${v.text}}`) });
  if (!edit) {
    expect((await session.set('Row/clear/p', v.text, session.revision)).ok).toBe(true);
    expect((await session.changed()).changed).toEqual([]);
    await writeFile(join(dir, 'row.scene'), commented(original));
    await judge.check('disk-comment');
    expect((await session.save()).ok).toBe(true);
    saveLaw(commented(original), await readFile(join(dir, 'row.scene'), 'utf8'), [], { Row: parseValue(`{p: ${v.text}}`) });
    expect(await readFile(join(dir, 'row.scene'), 'utf8')).toBe(commented(original));
    return;
  }
  const expectedValue = v.text.slice(0, edit.start) + edit.value + v.text.slice(edit.end);
  const path = `Row/clear/p${edit.path}`;
  // A left-out record is materialized by setting its field, V7's one insertion.
  const answer = await session.set(mode === 'omitted' ? 'Row/clear/p' : path, mode === 'omitted' ? expectedValue : edit.value, session.revision);
  expect(answer.ok).toBe(true);
  const changed = await session.changed();
  if (phases.includes('edit')) expect(changed.changed.map(c => c.path)).toEqual([path]);
  if (phases.includes('save')) {
    const disk = commented(original);
    await writeFile(join(dir, 'row.scene'), disk);
    await judge.check('disk-comment');
    expect((await session.save()).ok).toBe(true);
    const expected = mode === 'omitted' ? disk.replace('guard: 7', `guard: 7, p: ${expectedValue}`) : commented(singleRow(expectedValue)) + commented(singleRow(v.text)).split('\n').slice(1).join('\n').replace('clear {', 'other {');
    saveLaw(disk, await readFile(join(dir, 'row.scene'), 'utf8'), changed.changed, { Row: parseValue(`{p: ${v.text}}`) });
    const savedText = await readFile(join(dir, 'row.scene'), 'utf8');
    if (mode === 'omitted') expect(effectiveRows(savedText, { Row: parseValue(`{p: ${v.text}}`) })).toEqual(effectiveRows(expected, { Row: parseValue(`{p: ${v.text}}`) }));
    else expect(savedText).toBe(expected);
    expect((await session.changed()).changed).toEqual([]);
    // Put the same edit pending again against its original saved bytes.
    await writeFile(join(dir, 'row.scene'), original);
    await judge.check('disk-restore');
    await session.changed();
    expect((await session.set(mode === 'omitted' ? 'Row/clear/p' : path, mode === 'omitted' ? expectedValue : edit.value, session.revision)).ok).toBe(true);
  }
  if (phases.includes('remove')) {
    const held = { text: new Map(session.text), base: new Map(session.base), view: new Map(session.view) };
    await writeFile(description, await readFile(join(root, `${c.id}-removed`)));
    await judge.check('description-remove');
    await writeFile(join(dir, 'row.scene'), row(null));
    await judge.check('disk-remove');
    const refreshed = await session.changed();
    expect(!refreshed.ok || refreshed.conflicts.length > 0).toBe(true);
    expect(session.text).toEqual(held.text);
    expect(session.base).toEqual(held.base);
    expect(session.view).toEqual(held.view);
    expect(refreshed.changed.map(c => c.path)).toEqual([null]);
    expect(refreshed.broken.unplaced.map(c => c.path)).toEqual([path]);
    expect((await session.save()).ok).toBe(false);
    saveLaw(row(null), await readFile(join(dir, 'row.scene'), 'utf8'), []);
  }
}

let counts = { types: 0, leaves: 0, noops: 0, removals: 0 };
for (let scalar = 0; scalar < 20; scalar += 1) {
  test(`generated shapes through row depth three: scalar ${scalar}`, async () => {
    for (const c of cases.filter(c => c.recipe[0] === scalar)) {
      const v = recipeValue(c.recipe);
      for (const mode of ['required', 'default', 'omitted']) {
        counts.types += 1;
        // The default's text must check and encode to the same row as its absence.
        if (mode === 'omitted') {
          const description = join(root, `${c.id}-default`);
          const files = [['row.scene', row(null)]];
          const described = await checker.ask({ op: 'describe', description, files });
          const text = described.rows[0].fields.find(f => f.name === 'p').value;
          const absent = await checker.ask({ op: 'bake', description, files });
          const present = await checker.ask({ op: 'bake', description, files: [['row.scene', row(text)]] });
          expect(present.ok).toBe(true);
          expect(present.digest).toBe(absent.digest);
        }
        if (!v.edits.length) {
          await property(c, mode, null);
          counts.noops += 1;
        }
        for (const edit of v.edits) {
          try { await property(c, mode, edit); }
          catch (e) { throw new Error(`type ${c.id} recipe ${c.recipe} ${mode} leaf p${edit.path}: ${e.message}`); }
          if (mode === 'default' && v.edits.some(e => e.path !== edit.path)) await removalProperty(c, edit);
          counts.leaves += 1;
        }
      }
    }
    console.log(`generated shape totals: ${JSON.stringify(counts)}; save law ${JSON.stringify(lawReading())}`);
  }, 60_000);
}

// Boundary seeds replay the three lost-value projections through this property alone.
const seeds = {
  WrappedFirst: delegate => ({ ask: async request => {
    const a = await delegate.ask(request);
    if (a.values) a.values = a.values.filter(v => v.path !== 'Row/clear/p/1');
    return a;
  } }),
  DefaultPayload: delegate => ({ ask: async request => {
    const a = await delegate.ask(request);
    if (a.values && request.files[0][1].includes('p:') === false) a.values = a.values.filter(v => !v.path.startsWith('Row/clear/p'));
    return a;
  } }),
};
class FailedProjection extends Session {
  async refresh() {
    await super.refresh();
    if (this.broken?.refused !== 'description') return;
    const current = await this.ask('inspect', this.text);
    // The seeded adopter publishes failed inspections and loses the missing field.
    this.base = new Map(current.values.map(v => [v.path, v]));
    this.view = new Map(this.base);
    this.broken = null;
  }
}
for (const [name, seed] of [...Object.entries(seeds), ['FailedProjection', x => x]]) {
  test(`generated property refuses ${name}`, async () => {
    const recipe = name === 'WrappedFirst' ? [9, 3, 4] : name === 'DefaultPayload' ? [9, 5] : [9];
    const c = cases.find(c => String(c.recipe) === String(recipe));
    const v = recipeValue(recipe), edit = v.edits.at(-1);
    const mode = name === 'DefaultPayload' ? 'omitted' : 'required';
    await property(c, mode, edit);
    await expect(property(c, mode, edit, seed, undefined, name === 'FailedProjection' ? FailedProjection : Session)).rejects.toThrow();
  });
}

test('a valid reprojection that collapses a pending default is refused until the description is restored', async () => {
  const c = cases.find(c => String(c.recipe) === '9');
  const description = join(root, 'active'), dir = join(root, 'work');
  const original = await readFile(join(root, `${c.id}-default`));
  await writeFile(description, original);
  await writeFile(join(dir, 'row.scene'), row(null));
  const session = await new Session({ checker, description, dir }).open();
  expect((await session.set('Row/clear/p', '2', session.revision)).ok).toBe(true);
  const held = { text: new Map(session.text), base: new Map(session.base), view: new Map(session.view) };
  await writeFile(description, await readFile(join(root, 'collapsed')));
  expect((await session.changed()).broken.refused).toBe('description');
  expect(session.text).toEqual(held.text);
  expect(session.base).toEqual(held.base);
  expect(session.view).toEqual(held.view);
  await writeFile(description, original);
  expect((await session.save()).ok).toBe(true);
});

async function partialRevert(Kind = Session) {
  const c = cases.find(c => String(c.recipe) === '9,2');
  const description = join(root, 'active'), dir = join(root, 'work');
  await writeFile(description, await readFile(join(root, `${c.id}-default`)));
  await writeFile(join(dir, 'row.scene'), row(null));
  const session = await new Kind({ checker, description, dir }).open();
  await session.set('Row/clear/p', '{a: 2, b: 3}', session.revision);
  expect((await session.revert('Row/clear/p/a')).ok).toBe(true);
  expect((await session.changed()).changed.map(c => c.path)).toEqual(['Row/clear/p/b']);
  const pending = (await session.changed()).changed;
  expect((await session.save()).ok).toBe(true);
  const saved = await readFile(join(dir, 'row.scene'), 'utf8');
  expect(saved).toBe(row(null).replace('guard: 7', 'guard: 7, p: {a: 1.0, b: 3}'));
  saveLaw(row(null), saved, pending, { Row: parseValue('{p: {a: 1, b: 1}}') });
}

test('reverting one leaf of an inserted record keeps only the other pending leaf', () => partialRevert());
test('the partial revert check refuses materializing the unreverted record', async () => {
  class Unreverted extends Session {
    async merge(files, change) {
      const done = await this.ask('splice', files, { path: change.path, value: change.is });
      return done.refused === 'left-out' ? this.ask('splice', files, { path: 'Row/clear/p', value: this.view.get('Row/clear/p').value }) : done;
    }
  }
  await expect(partialRevert(Unreverted)).rejects.toThrow();
});

async function removedRecord(Kind = Session) {
  const c = cases.find(c => String(c.recipe) === '9,2');
  const description = join(root, 'active'), dir = join(root, 'work');
  await writeFile(description, await readFile(join(root, `${c.id}-default`)));
  await writeFile(join(dir, 'row.scene'), row('{a: 1, b: 2}'));
  const session = await new Kind({ checker, description, dir }).open();
  expect((await session.set('Row/clear/p/a', '3', session.revision)).ok).toBe(true);
  const changed = (await session.changed()).changed;
  const disk = commented(row(null));
  await writeFile(join(dir, 'row.scene'), disk);
  expect((await session.save()).ok).toBe(true);
  saveLaw(disk, await readFile(join(dir, 'row.scene'), 'utf8'), changed, { Row: parseValue('{p: {a: 1, b: 1}}') });
}
test('save law: set p/a, remove written p on disk, save', () => removedRecord());

class OldRecord extends Session {
  async merge(files, change) {
    const done = await this.ask('splice', files, { path: change.path, value: change.is });
    return done.refused === 'left-out' ? this.ask('splice', files, { path: 'Row/clear/p', value: this.view.get('Row/clear/p').value }) : done;
  }
}
class OldSibling extends Session {
  async save() {
    const io = this.io;
    this.io = { ...io, writeFile: (file, text) => io.writeFile(file, text.replace('b: 1.0', 'b: 2')) };
    try { return await super.save(); } finally { this.io = io; }
  }
}
class ChangedLine extends Session {
  async save() {
    const io = this.io;
    this.io = { ...io, writeFile: (file, text) => io.writeFile(file, text.replace('// same line changed', '// rewritten')) };
    try { return await super.save(); } finally { this.io = io; }
  }
}
for (const Kind of [OldRecord, OldSibling, ChangedLine]) {
  test(`save law alone refuses ${Kind.name}`, async () => {
    await removedRecord();
    const failure = await removedRecord(Kind).then(() => '', e => e.message);
    expect(failure).toMatch(/untouched value|bytes outside changed/);
    console.log(`${Kind.name} save law refusal: ${failure.split('\n')[0]}`);
  });
}

async function descriptionWalks(Kind = Session) {
  const c = cases.find(c => String(c.recipe) === '9');
  const dir = join(root, 'work'), description = join(root, 'active');
  const original = await readFile(join(root, `${c.id}-default`));
  const removed = await readFile(join(root, `${c.id}-removed`));
  for (const other of [false, true]) for (const all of [false, true]) {
    await writeFile(description, original);
    await writeFile(join(dir, 'row.scene'), row(null));
    const session = await new Kind({ checker, description, dir }).open();
    const held = await session.describe();
    await session.set('Row/clear/p', '2', session.revision);
    if (other) await session.set('Row/other/guard', '8', session.revision);
    await writeFile(description, removed);
    const refused = await session.describe();
    expect(refused.description).toBe(held.description);
    expect(refused.types.Row[0].fields.map(f => f.name)).toEqual(['guard', 'p']);
    expect(refused.broken).toMatchObject({ refused: 'description', paths: ['Row/clear/p'] });
    const disk = await readFile(join(dir, 'row.scene'), 'utf8');
    const answer = await session.save();
    expect(answer.ok).toBe(false);
    saveLaw(disk, await readFile(join(dir, 'row.scene'), 'utf8'), [], { Row: parseValue('{p: 1}') });
    expect((await session.changed()).changed.map(c => c.path)).toEqual([null, ...(other ? ['Row/other/guard'] : [])]);
    const reverted = await session.revert(all ? undefined : 'Row/clear/p');
    expect(reverted.ok).toBe(true);
    const adopted = await session.describe();
    expect(adopted.broken).toBeUndefined();
    expect(reverted.digest).toBe(adopted.digest);
    expect(adopted.description).not.toBe(held.description);
    expect(adopted.types.Row[0].fields.map(f => f.name)).toEqual(['guard']);
  }
  console.log('description walks: removed pending field, another row pending, revert path/all, refused save: 4 walks');
}
test('description walks retain the held fields, permit recovery and refuse saves until adoption', () => descriptionWalks());

async function removalProperty(c, edit) {
  const v = recipeValue(c.recipe), sibling = v.edits.find(e => e.path !== edit.path);
  const initial = v.text.slice(0, sibling.start) + sibling.value + v.text.slice(sibling.end);
  const dir = join(root, 'work'), description = join(root, 'active');
  await writeFile(description, await readFile(join(root, `${c.id}-default`)));
  await writeFile(join(dir, 'row.scene'), row(initial));
  const session = await new Session({ checker, description, dir }).open();
  const judge = new Conservation(session, async () => new Map([['row.scene', await readFile(join(dir, 'row.scene'), 'utf8')]]), { Row: parseValue(`{p: ${v.text}}`) });
  const path = `Row/clear/p${edit.path}`;
  expect((await session.set(path, edit.value, session.revision)).ok).toBe(true);
  const changed = (await session.changed()).changed;
  expect(changed.map(c => c.path)).toEqual([path]);
  const disk = commented(row(null));
  await writeFile(join(dir, 'row.scene'), disk);
  await judge.check('disk-remove-record');
  expect((await session.save()).ok).toBe(true);
  saveLaw(disk, await readFile(join(dir, 'row.scene'), 'utf8'), changed, { Row: parseValue(`{p: ${v.text}}`) });
  counts.removals += 1;
}

class DescribesCandidate extends Session {
  async ask(op, files, more) {
    return super.ask(op, files, op === 'describe' && this.broken ? { ...more, descriptionBytes: await readFile(this.description) } : more);
  }
}
class FreezesRevert extends Session {
  async revert(path) {
    await this.refresh();
    return this.broken ?? super.revert(path);
  }
}
for (const Kind of [DescribesCandidate, FreezesRevert]) {
  test(`description walks refuse ${Kind.name}`, async () => {
    await expect(descriptionWalks(Kind)).rejects.toThrow();
    console.log(`${Kind.name} refused by the description walks`);
  });
}

test('a refused materialization inspection retains the pending text for retry', async () => {
  const c = cases.find(c => String(c.recipe) === '9,2');
  const dir = join(root, 'work'), description = join(root, 'active');
  await writeFile(description, await readFile(join(root, `${c.id}-default`)));
  await writeFile(join(dir, 'row.scene'), row('{a: 1, b: 2}'));
  const session = await new Session({ checker, description, dir }).open();
  await session.set('Row/clear/p/a', '3', session.revision);
  const pending = (await session.changed()).changed, held = new Map(session.text);
  const disk = row(null), ask = session.ask.bind(session);
  await writeFile(join(dir, 'row.scene'), disk);
  let inspections = 0;
  session.ask = (op, files, more) => op === 'inspect' && ++inspections === 2
    ? Promise.resolve({ ok: false, refused: 'checker', message: 'the checker was replaced: retry with the retained texts' })
    : ask(op, files, more);
  expect(await session.save()).toMatchObject({ ok: false, refused: 'checker', message: 'the checker was replaced: retry with the retained texts' });
  expect(session.text).toEqual(held);
  saveLaw(disk, await readFile(join(dir, 'row.scene'), 'utf8'), [], { Row: parseValue('{p: {a: 1, b: 1}}') });
  session.ask = ask;
  expect((await session.save()).ok).toBe(true);
  saveLaw(disk, await readFile(join(dir, 'row.scene'), 'utf8'), pending, { Row: parseValue('{p: {a: 1, b: 1}}') });
});
