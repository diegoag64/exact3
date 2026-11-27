import { assertBunVersion } from '../../../game/web/bun-pin.mjs';
assertBunVersion();
import assert from 'node:assert/strict';
export function adaptersIn(value) {
  return Object.entries(value ?? {}).flatMap(([key, item]) => key === 'adapter' ? [item] : key === 'adapters' ? item : item && typeof item === 'object' ? adaptersIn(item) : []);
}
export function qualify(adapters, safari, allowSoftware = false) {
  assert(adapters.length && adapters.every(a => typeof a?.isFallbackAdapter === 'boolean'), 'creating adapter fallback flag missing');
  const classification = adapters.some(a => a.isFallbackAdapter) ? 'software' : 'hardware';
  assert(classification !== 'software' || allowSoftware, 'software adapter; fix: use hardware or pass --allow-software');
  assert(safari?.status !== 'fail', 'Safari executed and failed; fix: repair its reported failure');
  return classification;
}
if (import.meta.main) {
  const hardware = [{ isFallbackAdapter: false }], software = [{ isFallbackAdapter: true }];
  assert.equal(qualify(hardware, { status: 'not run' }), 'hardware');
  assert.equal(qualify(software, { status: 'not run' }, true), 'software');
  assert.throws(() => qualify(software, { status: 'not run' }), /software/);
  assert.throws(() => qualify(hardware, { status: 'fail' }), /Safari executed/);
  assert.throws(() => qualify([{}]), /fallback flag/);
  console.log('qualification: 2 positive cases; software, missing flag and executed Safari failure refused');
}
