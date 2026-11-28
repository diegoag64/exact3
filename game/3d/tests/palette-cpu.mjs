import { assertBunVersion } from '../../web/bun-pin.mjs';
assertBunVersion();
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { loadavg } from 'node:os';

// The optimized delivery module is supplied by the browser build. Process CPU
// includes encoding and staging writes, not device execution or transfer.
const path = process.argv[2];
assert(path, 'supply the optimized animation module');
const { instance } = await WebAssembly.instantiate(await readFile(path), {});
const run = instance.exports.palette_stage;
assert.equal(typeof run, 'function');
for (const [stage, name] of ['sample', 'compose', 'write'].entries()) {
  run(stage, 10000);
  const readings = [];
  for (let pair = 0; pair < 6; pair++) {
    const cpu = frames => {
      const before = process.cpuUsage();
      run(stage, frames);
      const used = process.cpuUsage(before);
      return used.user + used.system;
    };
    const short = cpu(2000), long = cpu(10000);
    readings.push((long - short) / 8000);
  }
  readings.sort((a,b) => a-b);
  console.log(JSON.stringify({ stage: name, characters: 64, entries: 64, cpu_us_per_frame: (readings[2] + readings[3]) / 2, range: [readings[0], readings[5]], pairs: readings, load: loadavg()[0] }));
}
