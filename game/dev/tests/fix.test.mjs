import { afterAll, beforeAll, expect, test } from 'bun:test';
import { mkdtemp, readFile, writeFile, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { checkerBinary, resident } from '../checker.mjs';
import { Session } from '../session.mjs';
import { Model, leaves, put } from './model.mjs';

let root, checker;
beforeAll(async () => {
  root = await mkdtemp(join(tmpdir(), 'tune-model-'));
  const child = Bun.spawn(['cargo', 'test', '--manifest-path', 'game/Cargo.toml', '-p', 'exact-game-scene-text', '--lib', 'panel_descriptions_round_trip', '--quiet'], {
    env: { ...process.env, TUNE_DESCRIPTIONS: root }, stdout: 'ignore', stderr: 'inherit',
  });
  expect(await child.exited).toBe(0);
  checker = resident(await checkerBinary());
}, 600_000);
afterAll(async () => {
  await checker?.close();
  await rm(root, { recursive: true, force: true });
});

async function scenario(steps) {
  const dir = await mkdtemp(join(root, 'files-'));
  const description = join(dir, 'description');
  await writeFile(description, await readFile(join(root, 'light')));
  const model = new Model();
  for (const [file, text] of Object.entries(model.disk)) await writeFile(join(dir, file), text);
  const session = await new Session({ checker, description, dir }).open();
  for (const step of steps) {
    if (step === 'list') {
      model.set('Light/clear/colour', '[0, 0, 0]');
      await session.set('Light/clear/colour', '[0, 0, 0]', session.revision);
    } else if (step === 'back') {
      model.set('Light/clear/colour/0', '1');
      await session.set('Light/clear/colour/0', '1', session.revision);
    } else if (step === 'set') {
      model.set('Light/clear/sun', '9.5');
      await session.set('Light/clear/sun', '9.5', session.revision);
    } else if (step === 'shape') {
      model.integer = true;
      await writeFile(description, await readFile(join(root, 'integer')));
    } else if (step === 'save') {
      model.save();
      await session.save();
    } else {
      if (step === 'comment') model.disk['light.scene'] += '// changed\n';
      if (step === 'invalid') model.disk['light.scene'] = put(model.disk['light.scene'], 'Light/clear/sun', 'true');
      if (step === 'utf8') model.disk['light.scene'] += '// \ufffd\n';
      const bytes = step === 'utf8' ? Buffer.concat([Buffer.from(model.disk['light.scene'].replace('\ufffd\n', '')), Buffer.from([255, 10])]) : model.disk['light.scene'];
      await writeFile(join(dir, 'light.scene'), bytes);
    }
    const disk = await readFile(join(dir, 'light.scene'));
    model.refresh();
    const actual = await session.changed();
    if (process.env.TUNE_SEEDS) console.log(`compare ${steps.join(', ')} after ${step}`);
    expect(Object.fromEntries(session.text)).toEqual(model.text);
    expect(leaves(actual.changed).toSorted((a, b) => a.path.localeCompare(b.path))).toEqual(model.changed().toSorted((a, b) => a.path.localeCompare(b.path)));
    expect(actual.conflicts.map(({ identity, ...c }) => c)).toEqual(model.conflicts);
    expect(await readFile(join(dir, 'light.scene'))).toEqual(disk);
    if (step === 'save') expect((await readFile(join(dir, 'light.scene'))).toString()).toBe(model.disk['light.scene']);
  }
}

// Every operation leaves the session in the state the independent model specifies.
for (const steps of [['list', 'back', 'comment'], ['set', 'invalid', 'set', 'save'], ['set', 'shape', 'save'], ['utf8', 'set', 'save']]) {
  test(`model comparison: ${steps.join(', ')}`, () => scenario(steps), 60_000);
}
