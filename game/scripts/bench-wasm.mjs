import { assertBunVersion } from '../web/bun-pin.mjs';
assertBunVersion();
// Times the copies cells of the bench built for wasm32: the same worlds and ticks
// as the native table, timed from outside because wasm32 has no clock.
const bytes = await Bun.file(process.argv[2]).arrayBuffer();
const { instance } = await WebAssembly.instantiate(bytes, {});
const bench = instance.exports;
const ticks = 24;
const cadences = ["None", "EveryTick", "EightHeld"];
const cells = [];
for (let cell = 0; cell < bench.copies_cells(); cell++) {
  const [entities, percent, clustered, rows, cadence] = [0, 1, 2, 3, 4].map((which) => bench.copies_param(cell, which));
  const run = bench.copies_new(cell);
  let least = Infinity;
  for (let batch = 0; batch < 5; batch++) {
    const start = performance.now();
    bench.copies_ticks(run, ticks);
    least = Math.min(least, (performance.now() - start) / ticks);
  }
  bench.copies_free(run);
  cells.push({ entities, percent, clustered, rows, cadence, ms: least });
}
const base = (cell) => cells.find((c) => c.cadence === 0 && ["entities", "percent", "clustered", "rows"].every((k) => c[k] === cell[k])).ms;
console.log("## Copies as wasm32 under Bun " + Bun.version + "\n");
console.log("| entities | moving | rows a page | capture | tick ms | added ms |\n|---|---|---|---|---|---|");
for (const cell of cells) {
  const layout = cell.clustered ? "clustered" : "scattered";
  console.log(`| ${cell.entities} | ${cell.percent} % ${layout} | ${cell.rows} | ${cadences[cell.cadence]} | ${cell.ms.toFixed(4)} | ${(cell.ms - base(cell)).toFixed(4)} |`);
}
const big = Math.max(...cells.map((c) => c.entities));
const added = (rows) => {
  const cell = cells.find((c) => c.entities === big && c.percent === 1 && !c.clustered && c.rows === rows && c.cadence === 1);
  return cell.ms - base(cell);
};
const best = Math.min(added(512), added(64));
console.log(`\n- 1 % scattered at ${big} entities, a checkpoint every tick: 512-row pages add ${added(512).toFixed(4)} ms, 64-row pages add ${added(64).toFixed(4)} ms`);
console.log(`- at the better page size: ${best.toFixed(2)} against 3 ${best <= 3 ? "(met)" : "(MISSED)"}`);
