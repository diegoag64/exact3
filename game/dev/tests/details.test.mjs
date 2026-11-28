import { afterAll, beforeAll, expect, test } from 'bun:test';
import { mkdtemp, readFile, writeFile, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { checkerBinary, resident, requestBytes } from '../checker.mjs';
import { Session } from '../session.mjs';
import { LIGHT, OTHER } from './model.mjs';
import { seeded, tidySeeds } from './seeded.mjs';
let root, checker, binary;
beforeAll(async () => {
  root = await mkdtemp(join(tmpdir(), 'tune-details-'));
  const child = Bun.spawn(['cargo', 'test', '--manifest-path', 'game/Cargo.toml', '-p', 'exact-game-scene-text', '--lib', 'panel_descriptions_round_trip', '--quiet'], { env: { ...process.env, TUNE_DESCRIPTIONS: root }, stdout: 'ignore', stderr: 'inherit' });
  expect(await child.exited).toBe(0);
  binary = await checkerBinary();
  checker = resident(binary);
}, 600_000); // Building fixtures may wait for another Cargo command.
afterAll(async () => { await checker?.close(); await tidySeeds(); await rm(root, { recursive: true, force: true }); });
const ask = (op, more = {}) => checker.ask({ op, description: join(root, 'light'), files: [['light.scene', LIGHT], ['other.scene', OTHER]], ...more });
async function open(rows = 1, agent = checker) {
  const dir = await mkdtemp(join(root, 'files-'));
  const text = LIGHT + Array.from({ length: rows - 1 }, (_, i) => LIGHT.split('\n')[1].replace('clear', `row${i}`) + '\n').join('');
  await writeFile(join(dir, 'light.scene'), text);
  return new Session({ checker: agent, description: join(root, 'light'), dir }).open();
}

async function pathLaw(session) {
  const seen = session.revision;
  const answer = await session.set('Light/clear/colour/00', '2', seen);
  expect(answer.path).toBe('Light/clear/colour/0');
  expect((await session.set('Light/clear/colour/0', '3', seen)).refused).toBe('stale');
  const injected = await session.set('Light/clear/fill: 1, fade', '2s', session.revision);
  expect(injected.refused).toBe('path');
}
test('paths have one spelling and refuse field injection', async () => pathLaw(await open()));
async function prefixPaths(Kind = Session) {
  const session = await open();
  Object.setPrototypeOf(session, Kind.prototype);
  for (const path of ['Light/clear/', 'Light/', '/']) {
    const expected = await session.ask('rewrite', session.text, { path, value: null });
    expect(expected.ok).toBe(false);
    expect((await session.set(path, '4', 0)).refused).toBe(expected.refused);
    expect((await session.revert(path, 0)).refused).toBe(expected.refused);
  }
}
test('revision index prefixes do not become request paths', () => prefixPaths());
test('seed: accepting a prefix index key as a former request path is refused', async () => {
  const bad = await seeded('session.mjs', "!path.endsWith('/') && ", '');
  await expect(prefixPaths(bad.Session)).rejects.toThrow('toBe');
});

test('a stale indexed request answers with its canonical path and current value', async () => {
  const session = await open(), seen = session.revision;
  await session.set('Light/clear/colour', '[2, 1, 1]', seen);
  const answer = await session.set('Light/clear/colour/00', '3', seen);
  expect([answer.refused, answer.path, answer.value]).toEqual(['stale', 'Light/clear/colour/0', '2']);
});
test('a removed sequence element retains its last change until it returns', async () => {
  const session = await open(), seen = session.revision, path = 'Light/clear/steps/1';
  expect((await session.set('Light/clear/steps', '[1]', seen)).ok).toBe(true);
  expect((await session.set(path, '3', seen)).refused).toBe('stale');
  expect((await session.revert(path, seen)).refused).toBe('stale');
  const vacant = session.revision;
  expect((await session.set('Light/clear/steps', '[1, 2]', vacant)).ok).toBe(true);
  expect((await session.set(path, '3', vacant)).refused).toBe('stale');
});

async function noOpLaw(session) {
  const seen = session.revision;
  expect((await session.set('Light/clear/sun', '3.00', seen)).revision).toBe(seen);
  expect((await session.set('Light/clear/sun', '4', seen)).ok).toBe(true);
}
test('a no-op set changes no revision and does no bake', async () => noOpLaw(await open()));

function descriptionLaw(answer) {
  const fields = answer.rows[0].fields;
  expect(fields.find(f => f.name === 'fill')).toMatchObject({ value: '0.0', written: null, shape: { kind: 'f32' } });
  expect(fields.find(f => f.name === 'near').fields.map(f => [f.name, f.value])).toEqual([['x', '0.0'], ['y', '0.0']]);
  expect(fields.find(f => f.name === 'colour').shape).toEqual({ kind: 'array', length: 3, item: { kind: 'f32' } });
  expect(fields.find(f => f.name === 'fade').value).toBe('0t');
  expect(fields.find(f => f.name === 'tint').value).toBe('#000000');
  expect(fields.find(f => f.name === 'at').fields.map(f => [f.value, f.written])).toEqual([['0.0', null], ['0.0', null]]);
}
test('describe includes effective defaults, nested fields and structured shapes', async () => descriptionLaw(await ask('describe')));
test('the description check refuses missing defaults, fields and shapes', async () => {
  const answer = await ask('describe');
  for (const key of ['value', 'fields', 'shape']) {
    const seeded = structuredClone(answer);
    for (const row of seeded.rows) for (const f of row.fields) delete f[key];
    expect(() => descriptionLaw(seeded)).toThrow();
  }
});

test('a dead checker refuses later requests and a session retains its text through restart', async () => {
  const child = resident(binary);
  const session = await open(1, child);
  await session.set('Light/clear/sun', '9', session.revision);
  await child.close();
  expect(child.failure).toBeInstanceOf(Error);
  await expect(child.ask({})).rejects.toThrow('ended');
  session.checker = checker;
  expect((await session.changed()).changed).toEqual([{ path: 'Light/clear/sun', was: '3', is: '9' }]);
  expect((await session.save()).ok).toBe(true);
});

test('a malformed byte request is refused and the next request is answered', async () => {
  const child = Bun.spawn([binary, '--resident'], { stdin: 'pipe', stdout: 'pipe', stderr: 'inherit' });
  const text = Buffer.from([255, 10]);
  child.stdin.write(text);
  child.stdin.write('check\n');
  child.stdin.end();
  const output = await new Response(child.stdout).text();
  await child.exited;
  expect(output.trim().split('\n').map(s => JSON.parse(s).refused)).toEqual(['request', 'request']);
});

async function workLaw(repeated = false) {
  for (const rows of [40, 320]) {
    const counts = { rewrite: 0, check: 0, bake: 0 };
    let requests = 0;
    const counted = { ask: async request => {
      requests += 1;
      const answers = [];
      for (let i = 0; i < (repeated && request.op === 'edit' ? 2 : 1); i += 1) {
        const answer = await checker.ask(request);
        for (const k of Object.keys(counts)) counts[k] += answer.work?.[k] ?? 0;
        answers.push(answer);
      }
      return answers[0];
    } };
    const session = await open(rows, counted);
    for (let history = 0; history < 64; history += 1) {
      Object.keys(counts).forEach(k => counts[k] = 0);
      requests = 0;
      const result = await session.set('Light/clear/sun', `${history + 10}`, session.revision);
      expect(result.ok).toBe(true);
      expect(counts).toEqual({ rewrite: 1, check: 1, bake: 1 });
      expect(requests).toBe(2); // One path read and one checked edit, independent of history.
    }
    Object.keys(counts).forEach(k => counts[k] = 0);
    const seen = session.revision;
    await session.set('Light/clear/sun', '73.00', seen);
    expect([session.revision, counts.check, counts.bake]).toEqual([seen, 0, 0]);
    console.log(`set work: ${rows} rows, histories 0..63: rewrite=1 check=1 bake=1 requests=2; no-op check=0 bake=0`);
  }
}
test('a set has bounded work at 40 and 320 rows regardless of history', () => workLaw(), 60_000);
test('the same work law refuses a checker that repeats an edit', async () => {
  await expect(workLaw(true)).rejects.toThrow();
}, 60_000);

async function historyWork(Kind = Session) {
  const readings = [];
  for (const vacated of [10, 1000]) {
    const session = await open(vacated + 1);
    Object.setPrototypeOf(session, Kind.prototype);
    await writeFile(join(session.dir, 'light.scene'), LIGHT);
    await session.changed();
    let visits = 0;
    class Counted extends Map {
      get(key) { visits += 1; return super.get(key); }
      *[Symbol.iterator]() { for (const entry of super.entries()) { visits += 1; yield entry; } }
    }
    session.touched = new Counted(session.touched);
    session.pathTouched = new Counted(session.pathTouched);
    const path = 'Light/clear/sun', bound = 2 * (path.split('/').length + 1);
    for (const op of ['set', 'revert']) {
      visits = 0;
      const answer = op === 'set' ? await session.set(path, '4', session.revision) : await session.revert(path, session.revision);
      expect(answer.ok).toBe(true);
      readings.push({ vacated, op, visits, bound });
    }
  }
  console.log(`revision history work: ${JSON.stringify(readings)}`);
  for (const { visits, bound } of readings) expect(visits).toBeLessThanOrEqual(bound);
}
test('revision lookup visits only its prefixes at 10 and 1000 vacated spellings', () => historyWork(), 60_000);
test('seed: scanning lifetime spelling history exceeds the same work bound', async () => {
  const bad = await seeded('session.mjs', 'const value = this.view.get(path), key =', '[...this.pathTouched];\n    const value = this.view.get(path), key =');
  await expect(historyWork(bad.Session)).rejects.toThrow('toBeLessThanOrEqual');
}, 60_000);

test('the JSON writer round trips every control and escape through the platform parser', async () => {
  const characters = [...Array.from({ length: 32 }, (_, i) => String.fromCodePoint(i)), '"', '\\', '/', 'é', '🌙', String.fromCodePoint(0x10000), String.fromCodePoint(0x10ffff)];
  for (const c of characters) {
    const name = `file${c}.scene`;
    const answer = await ask('rewrite', { files: [[name, LIGHT]], path: 'Light/clear/sun', value: '4' });
    expect(answer.ok).toBe(true);
    expect(answer.file).toBe(name);
    expect(answer.text).toBe(LIGHT.replace('sun: 3', 'sun: 4'));
  }
  console.log(`JSON writer: ${characters.length} control, escape and Unicode strings parsed by the platform`);
});

test('UTF-8 refusals keep original bytes and report their first invalid offset', async () => {
  for (const invalid of [[255], [192, 128], [237, 160, 128], [244, 144, 128, 128], [226, 130]]) {
    const session = await open();
    await session.set('Light/clear/sun', '9', session.revision);
    const file = join(session.dir, 'light.scene');
    const bytes = Buffer.concat([Buffer.from(LIGHT + '// '), Buffer.from(invalid)]);
    await writeFile(file, bytes);
    const answer = await session.save();
    expect(answer).toMatchObject({ ok: false, refused: 'utf8' });
    expect(answer.message).toContain(`byte ${Buffer.byteLength(LIGHT + '// ')}`);
    expect(await readFile(file)).toEqual(bytes);
    expect(session.text.get('light.scene')).toBe(LIGHT.replace('sun: 3', 'sun: 9'));
  }
});

test('numeric spellings and disk comments do not stale controls', async () => {
  const session = await open(), seen = session.revision;
  await writeFile(join(session.dir, 'light.scene'), LIGHT.replace('sun: 3', 'sun: 3.00') + '// disk comment\n');
  expect((await session.set('Light/clear/sun', '4', seen)).ok).toBe(true);
  expect(session.text.get('light.scene')).toContain('// disk comment');
});

test('interruption after a real temporary write retains changed values for retry', async () => {
  const session = await open();
  await session.set('Light/clear/sun', '9', session.revision);
  const original = session.io;
  let temporary;
  session.io = { ...original, rename: async from => {
    temporary = from;
    expect(await readFile(from, 'utf8')).toBe(LIGHT.replace('sun: 3', 'sun: 9'));
    throw new Error('interrupted before rename');
  } };
  await expect(session.save()).rejects.toThrow('interrupted before rename');
  expect(await readFile(join(session.dir, 'light.scene'), 'utf8')).toBe(LIGHT);
  expect((await session.changed()).changed).toEqual([{ path: 'Light/clear/sun', was: '3', is: '9' }]);
  session.io = original;
  expect((await session.save()).ok).toBe(true);
  expect(await readFile(join(session.dir, 'light.scene'), 'utf8')).toBe(LIGHT.replace('sun: 3', 'sun: 9'));
  await expect(readFile(temporary)).rejects.toThrow();
});

test('a checker terminated by signal keeps its cause for later requests', async () => {
  const child = resident(binary);
  const session = await open(1, child);
  await session.set('Light/clear/sun', '9', session.revision);
  process.kill(child.pid, 'SIGTERM');
  await child.close();
  await expect(child.ask({ op: 'check' })).rejects.toThrow('ended');
  expect(child.failure.message).toContain('signal');
  session.checker = checker;
  expect((await session.changed()).changed[0].is).toBe('9');
});

test('reverting an inserted field restores its absence and keeps another edit', async () => {
  const session = await open();
  await session.set('Light/clear/fill', '2', session.revision);
  await session.set('Light/clear/sun', '9', session.revision);
  await session.revert('Light/clear/fill');
  expect(session.text.get('light.scene')).toBe(LIGHT.replace('sun: 3', 'sun: 9'));
  const described = await session.describe();
  expect(described.types.Light[0].fields.find(f => f.name === 'near').fields[0]).toMatchObject({ path: 'Light/clear/near/x', value: '0.0', saved: '0.0' });
});

async function wireStrings(corrupt = false) {
  const name = 'file' + String.fromCodePoint(...Array.from({ length: 32 }, (_, i) => i)) + '"\\🌙.scene';
  const request = { op: 'rewrite', description: join(root, 'light'), files: [[name, LIGHT]], path: 'Light/clear/sun', value: '4' };
  const child = Bun.spawn([binary, '--resident'], { stdin: 'pipe', stdout: 'pipe', stderr: 'inherit' });
  child.stdin.write(requestBytes(request));
  child.stdin.end();
  let output = await new Response(child.stdout).text();
  expect(await child.exited).toBe(0);
  if (corrupt) output = output.replace('\\u0000', '\0');
  expect(JSON.parse(output).file).toBe(name);
}
test('the platform parser refuses a writer that emits an unescaped control', async () => {
  await wireStrings();
  await expect(wireStrings(true)).rejects.toThrow();
});

test('invalid UTF-8 payloads and malformed counts answer once and preserve the next frame', async () => {
  const good = requestBytes({ op: 'check', description: join(root, 'light'), files: [['light.scene', LIGHT]] });
  const bad = [Buffer.from([255, 10]), Buffer.from('check nope 0 -\n'), Buffer.from('check 18446744073709551616 0 -\n'), Buffer.from('check 1 0 -\n\xff\n.\n', 'latin1')];
  const child = Bun.spawn([binary, '--resident'], { stdin: 'pipe', stdout: 'pipe', stderr: 'inherit' });
  for (const frame of bad) { child.stdin.write(frame); child.stdin.write(good); }
  child.stdin.write('check 9 0 -\nshort');
  child.stdin.end();
  const answers = (await new Response(child.stdout).text()).trim().split('\n').map(s => JSON.parse(s));
  expect(await child.exited).toBe(0);
  expect(answers.map(a => a.ok)).toEqual([false, true, false, true, false, true, false, true, false]);
  expect(answers[6].message).toContain('payload byte 0');
  expect(answers[8].message).toContain('ended early');
});

test('canonical-path and no-op checks refuse boundary mutations', async () => {
  const aliased = await open(1, { ask: async request => {
    const answer = await checker.ask(request);
    if (request.op === 'rewrite') answer.path = request.path;
    return answer;
  } });
  await expect(pathLaw(aliased)).rejects.toThrow('expect(received)');
  const session = await open(), set = session.set.bind(session);
  session.set = async (...args) => {
    const answer = await set(...args);
    session.revision += 1;
    return { ...answer, revision: session.revision };
  };
  await expect(noOpLaw(session)).rejects.toThrow('expect(received)');
});

test('saving a shorter sequence removes its old child projections', async () => {
  const session = await open();
  await session.set('Light/clear/steps', '[1]', session.revision);
  await session.save();
  await session.set('Light/clear/steps/0', '3', session.revision);
  expect((await session.changed()).changed).toEqual([{ path: 'Light/clear/steps/0', was: '1', is: '3' }]);
});

test('a refused client encoding leaves the resident checker available', async () => {
  await expect(checker.ask({ op: 'bad verb' })).rejects.toThrow();
  expect((await ask('check')).ok).toBe(true);
});
