import { test, expect } from 'bun:test';
import { readFile } from 'node:fs/promises';
import { ordinaryWorker, stationaryAcceptance } from './ordinary.mjs';

async function reading(seed = '') {
  const source = await readFile(new URL('../../../web/worker.mjs', import.meta.url), 'utf8');
  const code = ordinaryWorker(source, seed);
  const { ordinary } = await import('data:text/javascript;base64,' + Buffer.from(code).toString('base64'));
  const output = new Uint8Array(9); output[0] = 2;
  let submitted = 0, scheduled;
  const turn = ordinary({ output: () => output, invoke() {}, draw() { submitted++; } });
  for (let n = 0; n < 120; n++) scheduled = await turn(n * 1000 / 60);
  return { frames: 120, submitted, scheduled, cameraBefore: 'fixed', cameraAfter: 'fixed' };
}
test('ordinary worker rests through 120 stationary turns', async () => stationaryAcceptance(await reading()));
test('an unnecessary draw seed fails the stationary acceptance', async () => {
  const awaited = await reading('force-draw');
  expect(() => stationaryAcceptance(awaited)).toThrow('ordinary worker submits no frame at rest');
});
