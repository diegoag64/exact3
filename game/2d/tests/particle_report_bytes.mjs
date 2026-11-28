// A page with ordinary reports carries only the single-place walk.
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
const path = process.argv.includes('--read') ? process.argv[process.argv.indexOf('--read') + 1] : 'game/web/dist/ledger.json';
const reading = JSON.parse(await readFile(path, 'utf8'));
function ordinary(functions) {
  assert(!functions.some(f => f.name.includes('Sprites as exact_game_render_core::producer::Producer>::pending') || f.name.includes('exact_game_render_core::arrival::sync_pending')), 'ordinary producer retains particle readiness callback');
  assert(!functions.some(f => f.name === 'exact_game_2d::pending::resolve' || f.name.includes('exact_game_render_core::arrival::Shelves') || f.name === '<exact_game_render_core::renderer::Renderer>::read_ready'), 'page without pictures retains pending resolution');
  assert(!functions.some(f => f.name.includes('Reported>::each_many')), 'ordinary page retains the many-place walk');
}
ordinary(reading.functions);
const walkCeiling = 2057;
function code(functions) {
  const bytes = functions.filter(f => f.name.startsWith('<exact_game_render_core::report::Reported>::each')).reduce((n, f) => n + f.bytes, 0);
  assert(bytes > 0 && bytes <= walkCeiling, `ordinary report walk is ${bytes} raw bytes; ceiling ${walkCeiling}`);
  return bytes;
}
if (process.argv.includes('--ordinary')) {
  const page = JSON.parse(await readFile('game/web/dist/bytes.json', 'utf8'));
  assert(page.toolchain.name.startsWith('nightly-'), 'build the nightly drift page before checking its report code');
  const bytes = code(reading.functions);
  console.log(JSON.stringify({ ordinaryReportWalk: bytes }));
  const broken = reading.functions.map(f => ({ ...f }));
  broken.find(f => f.name.startsWith('<exact_game_render_core::report::Reported>::each')).bytes += walkCeiling - bytes + 1;
  assert.throws(() => code(broken), /ordinary report walk/);
}

assert.throws(() => ordinary([...reading.functions, { name: '<Reported>::each_many' }]), /many-place walk/);

if (process.argv.includes('--scheduled')) {
  const scheduledCeiling = 1_100;
  function scheduled(functions) {
    const bytes = functions.find(f => f.name === '<exact_game_render_core::renderer::Renderer>::report_scheduled').bytes;
    assert(bytes <= scheduledCeiling, `ordinary report_scheduled is ${bytes} raw bytes; ceiling ${scheduledCeiling}`);
    return bytes;
  }
  console.log(JSON.stringify({ ordinaryReportScheduled: scheduled(reading.functions) }));
  const broken = reading.functions.map(f => ({ ...f }));
  broken.find(f => f.name === '<exact_game_render_core::renderer::Renderer>::report_scheduled').bytes = scheduledCeiling + 1;
  assert.throws(() => scheduled(broken), /ordinary report_scheduled/);
}

assert.throws(() => ordinary([...reading.functions, { name: 'exact_game_2d::pending::resolve' }]), /pending resolution/);
assert.throws(() => ordinary([...reading.functions, { name: '<exact_game_render_core::renderer::Renderer>::read_ready' }]), /pending resolution/);
assert.throws(() => ordinary([...reading.functions, { name: '<exact_game_render_core::arrival::Shelves as Waits>::sync' }]), /pending resolution/);

assert.throws(() => ordinary([...reading.functions, { name: '<exact_game_2d::Sprites as exact_game_render_core::producer::Producer>::pending' }]), /particle readiness callback/);
assert.throws(() => ordinary([...reading.functions, { name: 'exact_game_render_core::arrival::sync_pending' }]), /particle readiness callback/);
