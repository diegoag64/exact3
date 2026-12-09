// Check the optimized delivery, before the build strips its function names.
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { dirname, join } from 'node:path';

const json = async path => JSON.parse(await readFile(path));
const bodies = ({ rows }) => rows['code/exact-game-render-core'] + (rows['code/exact-game-post'] ?? 0);
const family = [
  /exact_game_render_core::renderer::Renderer>::(?:(?:plan|frame_with)(?:::)?<(?:false|true), true, false>|draw_schedule(?:::)?<(?:false|true), true>)/,
  /exact_game_render_core::(?:gpu::Gpu>::(?:prepare|make|describe|named|inputs)|renderer::Renderer>::prepare_upload|frame::check_depth|post::schedule)::<true>/,
  /exact_game_post::(?:RegisteredPost<true,|Post>::(?:draw_with|schedule_with)::<true(?:, (?:true|false))?>|Post>::register_with::<true,|Entry>::register::<true>)/,
];

async function compare(before, after) {
  const pages = await Promise.all([before, after].map(path => json(join(dirname(path), 'bytes.json'))));
  assert(['lantern-field', 'drift'].includes(pages[0].game) && pages[0].profile === 'release' && !pages[0].seed, 'build an ordinary reference delivery');
  for (const field of ['game', 'profile', 'toolchain']) assert.deepEqual(pages[0][field], pages[1][field], field);
  const [a, b] = await Promise.all([json(before), json(after)]);
  const old = bodies(a), now = bodies(b);
  assert(Number.isSafeInteger(old) && old > 0 && Number.isSafeInteger(now) && now > 0, 'both deliveries need a renderer ledger');
  assert(now <= old + 200, `renderer and post bodies grew by ${now - old} bytes (${old} to ${now}, allowance 200)`);
  const linked = b.functions.filter(({ name }) => family.some(pattern => pattern.test(name)));
  assert.deepEqual(linked, [], 'multi-pass specialization linked');
  await absent(dirname(after));
  console.log(`PASS ${after}: ${now} raw bytes, delta ${now - old}, no multi-pass specialization, bloom function or shader`);
}

async function absent(dist) {
  const { functions } = await json(join(dist, 'ledger.json'));
  assert(functions.length > 0, 'build a delivery page with its function ledger');
  const behavior = functions.filter(({ name }) =>
    name.startsWith('exact_game_post::steps::') || name.startsWith('<exact_game_post::steps::RegisteredSteps>::') ||
    (name.includes('exact_game_post::bloom::Bloom>') && /::(?:encoded|effect|new|named_look)::</.test(name)));
  const bytes = await readFile(join(dist, 'fixture.wasm'));
  assert.deepEqual(behavior, [], 'unused bloom function is linked');
  assert(!bytes.includes(Buffer.from('fn bloom_extract')), 'unused bloom shader is linked');
}

const [mode, ...args] = process.argv.slice(2);
if (mode === '--compare' || mode === '--seed') {
  assert.equal(args.length, 2, 'pass the reference and candidate ledger.json paths');
  const [before, after] = args;
  if (mode === '--seed') {
    const page = await json(join(dirname(after), 'bytes.json'));
    assert.equal(page.seed, 'bloom-linked');
    assert.equal(page.game, 'lantern-field');
    await assert.rejects(compare(before, after), /renderer and post bodies grew|multi-pass specialization linked/);
    console.log('PASS ordinary page with a multi-pass registration refused');
  } else {
    await compare(before, after);
  }
} else {
  assert(mode && args.length, 'pass the registered page and the pages without registration');
  const registered = await json(join(mode, 'ledger.json'));
  const frames = registered.functions.filter(({ name }) => /^<exact_game_render_core::renderer::Renderer>::frame_with::<[^>]+>$/.test(name));
  assert.equal(frames.length, 1, 'a registered page must link one frame body');
  assert.match(frames[0].name, /, true, false>$/, 'the registered frame must handle multi-pass effects');
  await assert.rejects(absent(mode), /unused bloom (function|shader) is linked/);
  for (const dist of args) await absent(dist);
}
