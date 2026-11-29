import './bun-pin.mjs';
// One byte scan for any delivery artifact, including native binaries and wasm modules.
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';

export function assertNoDevelopment(file, code, markers) {
  const bytes = Buffer.from(code);
  for (const [index, spelling] of markers.entries()) {
    const fix = index === 0
      ? 'compile the handler only in development and use the development reader'
      : `rename the development command ${JSON.stringify(spelling)} so its name does not occur in delivery text`;
    assert(!bytes.includes(Buffer.from(spelling)), `${file} holds development command text ${spelling}; fix: ${fix}`);
  }
}

if (import.meta.main) {
  const [file, ...markers] = process.argv.slice(2);
  assert(file && markers.length, 'usage: development-scan.mjs ARTIFACT PREFIX [COMMAND ...]');
  assertNoDevelopment(file, await readFile(file), markers);
  console.log(`${file}: no development command text`);
}
