import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
const hex = name => Uint8Array.from(Buffer.from(readFileSync(new URL(`fixtures/${name}.hex`, import.meta.url), 'utf8').replace(/\s/g, ''), 'hex'));
const path = process.argv[2];
assert(path, 'pass the compiled wasm_drive.wasm path');
const module = await WebAssembly.compile(readFileSync(path));
for (const [save, drive, tick, hash] of [
  [hex('second-bell.save'), hex('summit.drive'), 541n, 0xcf3302d9358b7e23n],
  [hex('historical-264.save'), hex('historical-324.drive'), 324n, 0x179cdd40c0c62163n],
]) {
  const instance = await WebAssembly.instantiate(module, {}), e = instance.exports;
  const input = new Uint8Array(8 + save.length + drive.length);
  input.set(new TextEncoder().encode('SAVE'));
  new DataView(input.buffer).setUint32(4, save.length, true);
  input.set(save, 8);
  input.set(drive, 8 + save.length);
  const session = e.session_new(0, 1n);
  assert.notEqual(session, 0, 'one session per Wasm instance');
  const at = e.drive_alloc(session, input.length);
  new Uint8Array(e.memory.buffer, at, input.length).set(input);
  const status = e.drive_run(session), bytes = new Uint8Array(e.memory.buffer, e.drive_output(session), e.drive_output_len(session));
  assert.equal(status, 0, new TextDecoder().decode(bytes));
  const result = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  assert.equal(result.byteLength, 24);
  assert.equal(result.getBigUint64(0, true), tick);
  assert.equal(result.getBigUint64(8, true), hash);
  console.log(`Belfry save: tick=${tick} hash=${result.getBigUint64(8, true).toString(16)} wasm32`);

  e.session_free(session);
}
