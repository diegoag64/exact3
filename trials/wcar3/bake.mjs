import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { mkdirSync, readFileSync, statSync, writeFileSync } from 'node:fs';
import { seeds } from './calls.mjs';
import { brotli, out, tool } from './module.mjs';
import { oracle } from './oracle.mjs';
import { decode, encode, plain, record } from './value.mjs';

const { input, bytes } = oracle();
const names = Object.keys(seeds);
assert.equal(names.length, 7, 'five sources, two boards, and seed location');
const files = names.map(name => input + name);
const module = out + 'home.wasm';
const moduleInfo = JSON.parse(tool('inspect', 'inspect', module));
assert.deepEqual(moduleInfo.imports, []);
assert.equal(moduleInfo.start, null);

const timings = [];
for (const [engine, executable, args] of [
  ['native', 'native', ['native']], ['wasm', 'bake', ['bake', module]],
]) {
  for (let pass = 1; pass <= 2; pass++) {
    const destination = out + 'bake-' + engine + '-' + pass + '/';
    const start = performance.now();
    tool(executable, ...args, destination, ...files);
    const elapsed = performance.now() - start;
    for (const name of names) {
      assert.deepEqual(readFileSync(destination + name), bytes[name], engine + ' ' + name);
    }
    timings.push({ engine, pass, elapsed: +elapsed.toFixed(2), answers: names.length });
  }
}

const seedDir = out + 'bake-seeds/';
mkdirSync(seedDir, { recursive: true });
const refusals = [];
for (const [seed, hex, diagnostic] of [
  ['clock-import', '0061736d01000000010401600000020e0104686f737405636c6f636b0000', /bake has imports/],
  ['start', '0061736d01000000010401600000030201000801000a040102000b', /UnexpectedStartFn/],
]) {
  const path = seedDir + seed + '.wasm';
  writeFileSync(path, Buffer.from(hex, 'hex'));
  assert.equal(WebAssembly.validate(readFileSync(path)), true, 'a valid module must reach admission');
  assert.throws(() => tool('bake', 'bake', path, seedDir + seed, files[0]), diagnostic);
  refusals.push(seed + ' refused');
}

const totals = data => ({ raw: data.length, brotli: brotli(data).length });
const json = data => Buffer.from(JSON.stringify(data).replaceAll('<', '\\u003c'));
const individual = names.map(name => [name, {
  planValue: totals(bytes[name]),
  content: totals(json(plain(decode(bytes[name])))),
}]);
const values = names.map(name => decode(bytes[name]));
const content = json(Object.fromEntries(names.map((name, i) => [name, plain(values[i])])));
const argsAndAnswers = json(names.map((name, i) => [name, plain(seeds[name]), plain(values[i])]));
const baseline = statSync(out + 'answers-tool').size;
const programs = Object.fromEntries(['answers', 'native', 'bake', 'inspect'].map(name => [
  name, { elfBytes: statSync(out + name + '-tool').size, deltaFromDriver: statSync(out + name + '-tool').size - baseline },
]));

console.log(JSON.stringify({
  timings, refusals, perAnswer: Object.fromEntries(individual),
  answersOnly: { content: totals(content), planValues: totals(encode(record(...values))) },
  includingSeedLocationAndArgIdentity: totals(argsAndAnswers),
  fiveSourcesOnly: totals(json(Object.fromEntries(names.slice(1).map((name, i) => [name, plain(values[i + 1])])))),
  contentDigest: createHash('sha256').update(content).digest('hex'), programs,
}, null, 2));
