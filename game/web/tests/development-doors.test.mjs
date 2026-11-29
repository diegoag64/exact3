import assert from 'node:assert/strict';
import { test } from 'bun:test';
import { readFile } from 'node:fs/promises';
import { parseAst } from 'rolldown/parseAst';

const source = await readFile('game/web/worker.mjs', 'utf8');
const node = parseAst(source).body.find(n => n.type === 'ExportNamedDeclaration' && n.declaration?.id?.name === 'serve').declaration.body.body.find(n => n.type === 'FunctionDeclaration' && n.id.name === 'dispatch');

test('page host messages return declaration or engine admission refusals without scheduling', async () => {
  for (const code of ['E0760', 'E0761']) for (const declared of [false, true]) {
    const calls = [], topic = 'exact.dev/fixture';
    const dispatch = new Function('put', 'invoke', 'encode', 'decode', 'messagesIn', `
      const current = () => {};
      const BRIDGE = true, LOOKS = false, inputCount = 0, inputBytes = 0, input = {};
      const wasm = { next_tick: () => 0n }, pointer = 1;
      const schedule = () => { throw Error('refused input scheduled'); };
      ${source.slice(node.start, node.end).replaceAll('import.meta.url', "'https://example.test/worker.mjs'")}
      return dispatch;
    `)(bytes => calls.push(bytes), name => { throw Error(code); }, () => [1], () => {}, declared ? { [topic]: {} } : {});
    await assert.rejects(dispatch({ type: 'input', kind: { name: 'Message', 0: { topic, payload: [] } } }), declared ? new RegExp(code) : /declare its shape/);
    assert.equal(calls.length, Number(declared));
  }
});
