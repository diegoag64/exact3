import { afterAll, beforeAll, expect, test } from 'bun:test';
import { mkdtemp, readFile, writeFile, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { checkerBinary, resident } from '../checker.mjs';
import { Session } from '../session.mjs';
import { seeded, tidySeeds } from './seeded.mjs';
import { saveLaw } from './save-law.mjs';
import { Conservation } from './conservation.mjs';
let root, checker;
beforeAll(async () => {
  root = await mkdtemp(join(tmpdir(), 'tune-required-'));
  const child = Bun.spawn(['cargo', 'test', '--manifest-path', 'game/Cargo.toml', '-p', 'exact-game-scene-text', '--test', 'resident_looks', 'export_required_description', '--quiet'], { env: { ...process.env, TUNE_REQUIRED: join(root, 'description'), TUNE_SHARED_SPELLING: join(root, 'shared-description') }, stdout: 'ignore', stderr: 'inherit' });
  expect(await child.exited).toBe(0);
  checker = resident(await checkerBinary());
}, 600_000);
afterAll(async () => { await checker?.close(); await tidySeeds(); await rm(root, { recursive: true, force: true }); });

async function missingKey(Kind = Session) {
  const file = join(root, 'picture.scene'), original = 'looks of Light\n  clear { sun: 3.4, colour: [1, 0.5, 0] }\n';
  await writeFile(file, original);
  const session = await new Kind({ checker, description: join(root, 'description'), dir: root }).open();
  const part = session.last.part, revision = session.revision;
  await writeFile(file, 'looks of Light\n');
  const answer = await session.describe();
  expect(answer.broken?.message).toContain('clear');
  expect(session.last.part).toBe(part);
  expect(session.revision).toBe(revision);
  expect((await session.save()).ok).toBe(false);
  expect(await readFile(file, 'utf8')).toBe('looks of Light\n');
  await writeFile(file, original);
  expect((await session.describe()).broken).toBeUndefined();
  expect((await session.set('Light/clear/sun', '7', session.revision)).ok).toBe(true);
}


test('a declared row removed on disk refuses adoption and saving and the checker remains alive', () => missingKey());

test('seed: discarding the failed bake hides the missing declared row and is refused', async () => {
  const bad = await seeded('session.mjs', 'this.broken = baked;', 'this.broken = null;');
  await expect(missingKey(bad.Session)).rejects.toThrow();
});

test('generated mixed-role spellings refuse ambiguity and qualified edits obey both save laws', async () => {
  const description = join(root, 'shared-description'), file = join(root, 'picture.scene');
  for (const reverse of [false, true]) for (const qualified of [false, true]) {
    const table = qualified ? 'sim::T' : 'T', look = qualified ? 'art::T' : 'T';
    const blocks = [`table of ${table}\n  clear { n: 1 }\n`, `looks of ${look}\n  clear { n: 2 }\n`];
    const original = (reverse ? blocks.toReversed() : blocks).join('\n');
    await writeFile(file, original);
    const session = new Session({ checker, description, dir: root });
    if (!qualified) {
      let refusal;
      try { await session.open(); } catch (error) { refusal = error.message; }
      if (!refusal) {
        const edit = await session.set('T/clear/n', '3', session.revision);
        const pending = await session.changed();
        const saved = await session.save();
        console.log(JSON.stringify({ sharedSpelling: { edit: edit.ok, pending: pending.changed, saved: saved.ok, text: await readFile(file, 'utf8') } }));
      }
      expect(refusal).toContain('sim::T');
      expect(refusal).toContain('art::T');
      expect(await readFile(file, 'utf8')).toBe(original);
      continue;
    }
    await session.open();
    new Conservation(session, async () => new Map([['picture.scene', await readFile(file, 'utf8')]]));
    expect((await session.set(`${table}/clear/n`, '3', session.revision)).ok).toBe(true);
    expect((await session.set(`${look}/clear/n`, '4', session.revision)).ok).toBe(true);
    const changes = (await session.changed()).changed;
    expect(changes.map(c => c.path).sort()).toEqual([`${look}/clear/n`, `${table}/clear/n`].sort());
    expect((await session.save()).ok).toBe(true);
    const saved = await readFile(file, 'utf8');
    saveLaw(original, saved, changes);
    expect(saved).toBe(original.replace('n: 1', 'n: 3').replace('n: 2', 'n: 4'));
    expect((await session.changed()).changed).toEqual([]);
  }
});

async function descriptionCollision(Kind = Session) {
  for (const pending of [true, false]) {
    const dir = await mkdtemp(join(root, 'collision-')), file = join(dir, 'picture.scene');
    const description = join(dir, 'description');
    // The exported shared description with its look listing removed, encoded with its digest.
    const tableOnly = Buffer.from((await readFile(join(import.meta.dir, 'fixtures/table-description.hex'), 'utf8')).replace(/\s/g, ''), 'hex');
    await writeFile(description, tableOnly);
    const original = 'table of T\n  clear { n: 1 }\n';
    await writeFile(file, original);
    const session = await new Kind({ checker, description, dir }).open();
    new Conservation(session, async () => new Map([['picture.scene', await readFile(file, 'utf8')]]));
    if (pending) expect((await session.set('T/clear/n', '3', session.revision)).ok).toBe(true);
    const held = Object.fromEntries(['descriptionBytes', 'disk', 'text', 'base', 'view', 'last', 'revision'].map(k => [k, session[k]]));
    const collision = original + '\nlooks of T\n  clear { n: 2 }\n';
    await writeFile(description, await readFile(join(root, 'shared-description')));
    await writeFile(file, collision);
    const checked = await checker.ask({ op: 'inspect', description, files: [['picture.scene', collision]] });
    expect(checked.refused).toBe('path-ambiguous');
    for (const [op, args] of [['describe', []], ['changed', []], ['set', ['T/clear/n', '4', session.revision]], ['save', []], ['revert', []]]) {
      const answer = await session[op](...args), refusal = answer.broken ?? answer;
      expect(refusal.refused).toBe('path-ambiguous');
      expect(refusal.message).toBe(checked.message);
      expect(refusal.message).toContain('sim::T');
      expect(refusal.message).toContain('art::T');
      expect(refusal.paths ?? []).toEqual([]);
      for (const [key, value] of Object.entries(held)) expect(session[key]).toEqual(value);
      expect(await readFile(file, 'utf8')).toBe(collision);
    }
    const qualified = collision.replace('looks of T', 'looks of art::T');
    await writeFile(file, qualified);
    expect((await session.describe()).broken).toBeUndefined();
    const changes = (await session.changed()).changed;
    expect(changes).toEqual(pending ? [{ path: 'T/clear/n', was: '1', is: '3' }] : []);
    expect((await session.save()).ok).toBe(true);
    const saved = await readFile(file, 'utf8');
    saveLaw(qualified, saved, changes);
    expect(saved).toBe(pending ? qualified.replace('n: 1', 'n: 3') : qualified);
  }
}

test('named description walk: set, shared spelling, refused put back, qualify, save conserves the edit', () => descriptionCollision());

test('a held table edit follows either or both qualified spellings through recovery', async () => {
  for (const qualify of ['table', 'look', 'both']) {
    const dir = await mkdtemp(join(root, 'identity-')), file = join(dir, 'picture.scene');
    const description = join(dir, 'description');
    await writeFile(description, Buffer.from((await readFile(join(import.meta.dir, 'fixtures/table-description.hex'), 'utf8')).replace(/\s/g, ''), 'hex'));
    await writeFile(file, 'table of T\n  clear { n: 1 }\n');
    const session = await new Session({ checker, description, dir }).open();
    const seen = session.revision;
    expect((await session.set('T/clear/n', '3', seen)).ok).toBe(true);
    await writeFile(description, await readFile(join(root, 'shared-description')));
    const collision = 'table of T\n  clear { n: 1 }\nlooks of T\n  clear { n: 1 }\n';
    await writeFile(file, collision);
    expect((await session.save()).ok).toBe(false);
    const table = qualify === 'look' ? 'T' : 'sim::T', look = qualify === 'table' ? 'T' : 'art::T';
    const repaired = collision.replace('table of T', `table of ${table}`).replace('looks of T', `looks of ${look}`);
    await writeFile(file, repaired);
    expect((await session.changed()).changed).toEqual([{ path: `${table}/clear/n`, was: '1', is: '3' }]);
    expect((await session.set(`${table}/clear/n`, '4', seen)).refused).toBe('stale');
    expect((await session.save()).ok).toBe(true);
    expect(await readFile(file, 'utf8')).toBe(repaired.replace('n: 1', 'n: 3'));
  }
});


test('seed: classifying a spelling collision as a description failure is refused by the named walk', async () => {
  const bad = await seeded('session.mjs', 'this.broken = { ...checked, paths: [] };', "this.broken = { ...checked, refused: 'description', paths: [] };");
  await expect(descriptionCollision(bad.Session)).rejects.toThrow('path-ambiguous');
});
