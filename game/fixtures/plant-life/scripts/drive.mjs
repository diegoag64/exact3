import { assertBunVersion } from '../../../web/bun-pin.mjs';
assertBunVersion();
// Runs the played session's encoded drive in a wasm build of `examples/wasm_drive.rs`
// and prints each pin as the native example does: tick, world hash, emitted digest.
// Usage: bun drive.mjs <wasm> <drive-file>
import { readFileSync } from 'node:fs';
if (process.argv.length !== 4) {
  console.error('usage: drive.mjs <wasm> <drive-file>');
  process.exit(2);
}
const drive = new Uint8Array(readFileSync(process.argv[3]));
const { instance } = await WebAssembly.instantiate(readFileSync(process.argv[2]), {});
const e = instance.exports;
const session = e.session_new(0, 1n);
if (session === 0) throw new Error('no session: one session per wasm instance');
const at = e.drive_alloc(session, drive.length);
new Uint8Array(e.memory.buffer, at, drive.length).set(drive);
const status = e.drive_run(session);
const bytes = new Uint8Array(e.memory.buffer, e.drive_output(session), e.drive_output_len(session)).slice();
if (status !== 0) throw new Error(new TextDecoder().decode(bytes));
const view = new DataView(bytes.buffer);
const hex = value => `0x${value.toString(16).padStart(16, '0')}`;
for (let offset = 0; offset < bytes.length; offset += 24) {
  console.log(`${view.getBigUint64(offset, true)} ${hex(view.getBigUint64(offset + 8, true))} ${hex(view.getBigUint64(offset + 16, true))}`);
}
