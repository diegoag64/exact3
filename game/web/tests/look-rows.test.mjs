import assert from 'node:assert/strict';
import { test } from 'bun:test';
import { readFile } from 'node:fs/promises';
import { parseAst } from 'rolldown/parseAst';
import { pageSeams } from '../pages.mjs';

const worker = await readFile('game/web/worker.mjs', 'utf8');
async function held(source) {
  const node = parseAst(source).body.find(n => n.type === 'ExportNamedDeclaration' && n.declaration?.id?.name === 'serve').declaration.body.body.find(n => n.type === 'FunctionDeclaration' && n.id.name === 'dispatch');
  const calls = [], bytes = [1, 2, 3];
  const dispatch = new Function('put', 'invoke', 'draw', `const LOOKS = true, BRIDGE = false, SOUND = false, wasm = {}, current = () => {}; ${source.slice(node.start, node.end).replaceAll('import.meta.url', "'https://example.test/worker.mjs'")}; return dispatch;`)(b => calls.push(['bytes', [...b]]), n => calls.push(['call', n]), async phase => calls.push(['draw', phase]));
  await dispatch({ type: 'looks', bytes });
  assert.deepEqual(calls, [['bytes', bytes], ['call', 'looks'], ['draw', 1]], 'a held page installs and draws without any tick or clock call');
}
test('a held page installs look rows and draws again without a tick', () => held(worker));
test('look installation is absent from a page without look rows', async () => {
  const pair = { './host.mjs': await readFile('game/web/host.mjs', 'utf8'), './worker.mjs': worker };
  pageSeams(pair, { keys: {}, startText: '{}' });
  assert(!pair['./host.mjs'].includes('LOOKS') && !pair['./worker.mjs'].includes('LOOKS'));
});
test('seeds that skip the held draw or run a tick are refused', async () => {
  for (const replacement of ['', "invoke('advance');"]) {
    const changed = worker.replace('await draw(1, false); return; }\n  switch', `${replacement} return; }\n  switch`);
    assert.notEqual(changed, worker, 'seed changes the install path');
    await assert.rejects(held(changed));
  }
});

async function authoredLiterals(seed = false) {
  const pair = { './host.mjs': await readFile('game/web/host.mjs', 'utf8'), './worker.mjs': worker };
  pageSeams(pair, { keys: { KeyL: 'LOOKS' }, startText: "({ name: 'LOOKS' })" });
  if (seed) for (const id of Object.keys(pair)) pair[id] = pair[id].replace(/\bLOOKS\b/g, 'false');
  assert(pair['./host.mjs'].includes("KeyL: 'LOOKS'"));
  assert(pair['./worker.mjs'].includes("name: 'LOOKS'"));
}
test('the look gate preserves authored keys and argument text', () => authoredLiterals());
test('a seeded gate over authored text is refused', () => assert.rejects(authoredLiterals(true)));

async function beforeStart(source) {
  const { gameWorker, turns } = await import('./lifecycle-cases.mjs');
  const w = gameWorker(source, { flags: { LOOKS: true }, refusalSource: await readFile('game/web/refusal.mjs', 'utf8') });
  try {
    const id = w.send('looks', { bytes: [1, 2, 3] });
    await turns();
    assert.equal(w.reply(id)?.error, '', 'a part before start is retained');
    assert.equal(w.calls.length, 0, 'no module is called before startup');
    await w.start(true);
    const calls = w.calls.map(([name]) => name);
    assert(calls.indexOf('make') < calls.indexOf('looks'));
    assert(calls.indexOf('looks') < calls.indexOf('attach'));
    assert(calls.indexOf('looks') < calls.indexOf('frame'));
  } finally { await w.stop(); }
}
test('a part preceding start installs between make and the first present', () => beforeStart(worker));

test('discarding or reading a pre-start part is refused by the worker lifecycle', async () => {
  for (const changed of [worker.replace('pendingLooks = data.bytes;', ''), worker.replace(" || LOOKS && data.type === 'looks' && !looksReady", '')]) {
    assert.notEqual(changed, worker);
    await assert.rejects(beforeStart(changed));
  }
});

test('a part arriving during compilation precedes the first present', async () => {
  const { gameWorker, turns, deferred } = await import('./lifecycle-cases.mjs');
  const compiled = deferred(), w = gameWorker(worker, { compiled, flags: { LOOKS: true }, refusalSource: await readFile('game/web/refusal.mjs', 'utf8') });
  try {
    const start = w.send('start', { canvas: {}, facts: { width: 100, height: 100, ratio: 1 }, options: { held: true } });
    await turns();
    const pending = w.send('looks', { bytes: [1, 2, 3] });
    await turns();
    assert.equal(w.reply(pending)?.error, '');
    assert.equal(w.calls.length, 0);
    compiled.resolve({}); await turns();
    assert.equal(w.reply(start)?.error, '');
    const names = w.calls.map(([name]) => name);
    assert(names.indexOf('make') < names.indexOf('looks'));
    assert(names.indexOf('looks') < names.indexOf('frame'));
  } finally { await w.stop(); }
});
