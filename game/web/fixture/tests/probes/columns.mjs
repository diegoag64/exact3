// Run on the refusal fixture's stable release and development Wasm modules.
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { assertNoNames } from '../../../build.mjs';
import { stripNames } from '../../../build-ledger.mjs';

export async function checkColumns(profile, path) {
  const wasm = stripNames(await readFile(path));
  for (const [mode, component, code] of [[104, 'WrongColumn', 'E1201'], [105, 'ReceiptColumn', 'E1202']]) {
    const { instance: { exports: w } } = await WebAssembly.instantiate(wasm);
    const session = w.session_new(0, 1n);
    const args = new Uint8Array(w.memory.buffer, w.allocate(session, 21), 21);
    new DataView(args.buffer, args.byteOffset).setBigUint64(5, BigInt(mode), true);
    assert.throws(() => w.make(session), WebAssembly.RuntimeError);
    const receipt = Buffer.from(w.memory.buffer, w.panic_message(), w.panic_len());
    if (profile === 'development') {
      assert(receipt.toString().includes(component), receipt.toString());
    } else {
      assert.equal(receipt.subarray(0, 6).toString(), '\0' + code);
      assert.equal(receipt.length, 15);
      assert.equal(receipt[6], 1);
      assert.equal(receipt.readBigUInt64LE(7), 1n);
      assertNoNames(wasm, { component }, []);
      assert.throws(() => assertNoNames(Buffer.concat([wasm, Buffer.from(component)]), { component }, []), /holds names/);
    }
    console.log(profile, component, profile === 'development' ? receipt.toString() : receipt.toString('hex'));
  }
}

if (import.meta.main) {
  await checkColumns('stable', process.argv[2]);
  await checkColumns('development', process.argv[3]);
}
