import { test } from 'bun:test';
import assert from 'node:assert/strict';
import { mkdir, readFile, writeFile } from 'node:fs/promises';
import { fixture, implementation } from './upload-fixture.mjs';

// The refusal corpus the shared validator, the reference and Metal answer
// (`gpu/wgpu/tests/fixtures/refusals.rs`): a release ring, with no
// validator, refuses each malformed frame by the same name before any GPU
// call, its first write included, and its reader and preflight pass the
// frames the others accept.
globalThis.GPUTextureUsage = { COPY_SRC: 1, COPY_DST: 2, TEXTURE_BINDING: 4, RENDER_ATTACHMENT: 16 };
const cases = (await readFile(new URL('./refusal-cases.hex', import.meta.url), 'utf8')).trim().split('\n').map(line => {
  const [refusal, name, hex] = line.split('\t');
  return { refusal, name, bytes: Uint8Array.from(hex.match(/../g), h => parseInt(h, 16)) };
});
const named = reason => String(reason).replace(/^Error: /, '').split(';')[0];

async function answers(api) {
  const s = await fixture(api);
  let calls = 0;
  for (const owner of [s.raw, s.raw.queue]) for (const key of Object.keys(owner)) {
    const f = owner[key];
    if (typeof f === 'function' && key !== 'pushErrorScope' && key !== 'popErrorScope') owner[key] = (...args) => { calls++; return f.apply(owner, args); };
  }
  const wrong = [];
  try {
    for (const [i, c] of cases.entries()) {
      if (c.refusal === 'accepted') {
        try { s.access.preflight(s.access.scan(c.bytes)); } catch (e) { wrong.push(`${c.name}: ${e}`); }
        continue;
      }
      const before = calls, id = BigInt(i + 1);
      s.device.submit_bytes(id, c.bytes);
      await s.microtasks();
      const reply = s.replies().find(r => r.submission === id);
      const reason = reply?.body.refusal?.reason;
      if (reply?.body.name !== 'Refused' || named(reason) !== c.refusal) wrong.push(`${c.name}: ${reply?.body.name} ${reason}`);
      if (calls !== before) wrong.push(`${c.name}: ${calls - before} GPU calls before the refusal`);
    }
  } finally { s.device.free(); }
  return wrong;
}

test('the ring refuses each malformed frame as the validator does', async () => {
  assert(cases.filter(c => c.refusal !== 'accepted').length >= 30, 'the corpus holds its refusals');
  assert.deepEqual(await answers(), []);
});
for (const [name, from, to] of [
  ['depth copies whole', "if(a.format.name==='Depth32Float'", "if(false&&a.format.name==='Depth32Float'"],
  ['constant reset a pass', 's.pass=true;s.constant=s.reads=false;', 's.pass=true;'],
]) test(`seed: ${name}`, async () => {
  const wrong = await answers(await implementation(`refusals-${name.replaceAll(' ', '-')}`, from, to));
  assert(wrong.length > 0, 'the seeded ring met every refusal');
});

// A reader built before tags 29 and 30 refuses a frame holding either as an
// unknown command, without naming it (LLP 1187 D2): a producer sends them only
// to a reader of this revision.
test('a reader without the blend constant and the copy refuses them as unknown', async () => {
  const reader = await readFile(new URL('../command-reader.mjs', import.meta.url), 'utf8');
  for (const tag of [29, 30]) assert.equal(reader.split(`commandReaders[${tag}]=`).length, 2, `one registration of tag ${tag}`);
  const built = new URL('../../target/upload-fixes/', import.meta.url);
  await mkdir(built, { recursive: true });
  await writeFile(new URL('old-command-reader.mjs', built), reader.replace(/commandReaders\[(29|30)\]=\w+;/g, ''));
  const api = await implementation('old-reader', "from './command-reader.mjs'", "from '../upload-fixes/old-command-reader.mjs'");
  const s = await fixture(api);
  try {
    const constant = cases.find(c => c.name === 'constant at its bounds'), copy = cases.find(c => c.name === 'copy of a region');
    for (const [i, c] of [constant, copy].entries()) {
      s.device.submit_bytes(BigInt(i + 1), c.bytes);
      await s.microtasks();
      const reply = s.replies().find(r => r.submission === BigInt(i + 1));
      assert.equal(reply.body.name, 'Refused');
      assert.equal(named(reply.body.refusal.reason), 'unknown wire tag', c.name);
    }
  } finally { s.device.free(); }
});
