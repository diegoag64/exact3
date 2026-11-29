import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { test } from 'bun:test';

// Function addresses and symbol hashes are placement, not body length. Moving
// the driver into its module changes its path, not the function being compared.
export function clockFunctions(ledger) {
  const result = {};
  for (const { name, bytes } of ledger.functions) {
    if (!/exact_game_core::(present|read)::/.test(name)) continue;
    const key = name.replaceAll('present::driver::present', 'present::present')
      .replace(/::h[0-9a-f]{16}\b/g, '').replace(/\[\d+\]/g, '[]');
    (result[key] ??= []).push(bytes);
  }
  for (const bytes of Object.values(result)) bytes.sort((a, b) => a - b);
  return Object.fromEntries(Object.entries(result).sort(([a], [b]) => a.localeCompare(b)));
}
export function clockGrowth(base, head) {
  const before = clockFunctions(base);
  return Object.entries(clockFunctions(head)).flatMap(([name, lengths]) => lengths.flatMap((bytes, i) => {
    const was = before[name]?.[i] ?? 0;
    return bytes > was ? [{ name, before: was, after: bytes, growth: bytes - was }] : [];
  }));
}
const example = { functions: [{ name: 'exact_game_core::present::Present::targets', bytes: 120 }] };
test('the function comparison names every longer body and its bytes', () => {
  assert.deepEqual(clockGrowth(example, structuredClone(example)), []);
  const seeded = structuredClone(example);
  seeded.functions[0].bytes += 26;
  assert.deepEqual(clockGrowth(example, seeded), [{ name: example.functions[0].name, before: 120, after: 146, growth: 26 }]);
});
test('the driver move changes no normalized function', () => {
  assert.deepEqual(clockGrowth(
    { functions: [{ name: 'exact_game_core::present::present::h0123456789abcdef', bytes: 120 }] },
    { functions: [{ name: 'exact_game_core::present::driver::present::hfedcba9876543210', bytes: 120 }] },
  ), []);
});
// The paired build supplies both ledgers from the same build path and toolchain.
if (process.env.CLOCK_LEDGER_BASE && process.env.CLOCK_LEDGER_HEAD) {
  test('unused presentation functions report their remaining growth', async () => {
    console.log(JSON.stringify(clockGrowth(
      JSON.parse(await readFile(process.env.CLOCK_LEDGER_BASE, 'utf8')),
      JSON.parse(await readFile(process.env.CLOCK_LEDGER_HEAD, 'utf8')),
    )));
  });
}

for (const [game, path, used] of [
  ['drift', 'game/web/dist/ledger.json', false],
  ['lantern-field', 'game/fixtures/lantern-field/web/dist/ledger.json', false],
  ['plant-life', 'game/fixtures/plant-life/web/dist/ledger.json', true],
]) {
  test(`${game} links the threshold selector only if it calls before`, async () => {
    const ledger = JSON.parse(await readFile(path, 'utf8'));
    const linked = ledger.functions.some(f => f.name.includes('scopes::wake_due'));
    assert.equal(linked, used);
    if (!used) assert(!ledger.functions.some(f => f.name.includes('read::Read>::before')));
  });
}
