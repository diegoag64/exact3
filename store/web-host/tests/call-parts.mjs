// What one plain maintenance call of the published module costs in a browser, by part: an
// instrument, not a check (LLP 1172.026.004 §5). A plain call is a whole slice of a merge
// or of a flush that neither begins nor ends its job and flushes nothing. Its parts here are the file
// calls, the module's own work, and the worker's two readings around it; the module's own
// work by part is read natively (`store/web/tests/checks/parts.rs`), on the same history.
//
//   cargo build -p exact-store-web-host --profile web --target wasm32-unknown-unknown
//   bun store/web-host/tests/call-parts.mjs [chromium|firefox|webkit]
import { join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { suiteBrowser } from '../../../tools/browser/launch.mjs';

const root = fileURLToPath(new URL('../../..', import.meta.url));
const wasm = join(resolve(root, process.env.CARGO_TARGET_DIR ?? 'target'), 'wasm32-unknown-unknown', 'web', 'exact_store_web_host.wasm');
const scripts = new Set(['/worker.mjs', '/session.mjs', '/file-layer.mjs', '/tests/parts-worker.mjs']);
// An isolated page's clock reads 5 µs in Chromium, where it reads 100 µs otherwise.
const isolated = {'Cross-Origin-Opener-Policy': 'same-origin', 'Cross-Origin-Embedder-Policy': 'require-corp'};
const site = Bun.serve({hostname: '127.0.0.1', port: 0, fetch({url}) {
  const path = new URL(url).pathname;
  const reply = (body, type) => new Response(body, {headers: {'Content-Type': type, ...isolated}});
  if (path === '/') return reply('<!doctype html><title>Byte store</title>', 'text/html');
  if (path === '/store.wasm') return reply(Bun.file(wasm), 'application/wasm');
  if (scripts.has(path)) return reply(Bun.file(new URL(`..${path}`, import.meta.url)), 'text/javascript');
  return new Response(null, {status: 404});
}});

// In the page: the history of `parts.rs`, then the worker's calls grouped by the file each
// wrote. A job's kind is read from its inputs: three is the join, and of two the rewrite of
// the oldest run reads a file past the 16 MiB at which a run leaves the middle level.
async function history() {
  const port = new Worker('/tests/parts-worker.mjs', {type: 'module'});
  let id = 0;
  const send = message => new Promise((resolve, reject) => {
    port.onerror = ({message}) => reject(Error(message));
    port.onmessage = ({data}) => resolve(data);
    port.postMessage(message);
  });
  const call = async (op, fields = {}) => {
    const reply = await send({id: ++id, op, ...fields});
    if (!reply.ok || reply.preparation) throw Error(`${op}: ${JSON.stringify(reply.refusal ?? reply.preparation)}`);
    return reply.value;
  };
  const puts = (rows, mark) => {
    const bytes = new Uint8Array(4 + rows.length * 348), view = new DataView(bytes.buffer);
    view.setUint32(0, rows.length, true);
    rows.forEach((row, index) => {
      const at = 4 + index * 348;
      view.setUint32(at, 40, true);
      view.setUint32(at + 4, 300, true);
      view.setUint32(at + 8, row);
      bytes[at + 12] = mark;
      bytes.fill(mark, at + 48, at + 348);
    });
    return bytes;
  };
  const rest = async () => { while (await call('maintain')); };
  await call('destroy', {name: 'call-parts'});
  await call('open', {name: 'call-parts', epoch: 1n, options: {sliceBytes: 32768, freezeBytes: 1n << 20n, levelRatio: 2n, backpressureBytes: 8n << 20n}});
  const all = Array.from({length: 64000}, (_, row) => row);
  for (let start = 0; start < 64000; start += 1000) {
    await call('commit', {bytes: puts(all.slice(start, start + 1000), 0), strict: false});
    await rest();
  }
  await send({parts: true});
  for (let round = 0; round < 6; round++) {
    await call('commit', {bytes: puts(all.filter(row => row % 7 === round), 1 + round), strict: true});
    await rest();
  }
  const {parts, isolated} = await send({parts: true});
  await call('close');
  await call('destroy', {name: 'call-parts'});
  port.terminate();
  // A job is the calls that write one pool file onward from where the last one stopped.
  const jobs = [];
  let job;
  for (const made of parts) {
    if (made.out === undefined) continue;
    if (made.out !== job?.out || made.at < job.at) jobs.push(job = {out: made.out, inputs: {}, calls: []});
    job.at = made.at;
    for (const [file, end] of Object.entries(made.inputs)) job.inputs[file] = Math.max(job.inputs[file] ?? 0, end);
    if (made.wrote === 32768 && !made.flush && !made.truncate) job.calls.push(made);
  }
  const kinds = {'a join of three runs': [], 'a merge between levels': [], 'a rewrite of the oldest run': [],
    'a flush of the frozen memtable to a run of its own': []};
  for (const {inputs, calls} of jobs) {
    const ends = Object.values(inputs);
    const kind = ends.length === 3 ? 'a join of three runs' : ends.length === 0 ? 'a flush of the frozen memtable to a run of its own' :
      ends.length !== 2 ? null : Math.max(...ends) >= 16 << 20 ? 'a rewrite of the oldest run' : 'a merge between levels';
    // A merge's first slice descends into its inputs, and the slices after the last that
    // read an input write the index.
    const last = calls.findLastIndex(made => Object.keys(made.inputs).length);
    if (kind) kinds[kind].push(...(ends.length ? calls.slice(1, last + 1) : calls));
  }
  return {isolated, kinds: Object.fromEntries(Object.entries(kinds).map(([kind, calls]) => [kind, calls.slice(0, 300)]))};
}

const engine = process.argv[2] ?? 'chromium';
const browser = await suiteBrowser(engine);
let failed = false;
try {
  const page = await browser.newPage();
  await page.goto(site.url.href);
  const {isolated, kinds} = await page.evaluate(history);
  const at = (values, part) => values.toSorted((a, b) => a - b)[Math.min(values.length - 1, Math.floor(values.length * part / 100))];
  const micro = (calls, field) => [50, 95].map(part => (at(calls.map(field), part) * 1000).toFixed(0).padStart(6)).join(' ');
  console.log(`${engine}, the published module: one plain call of maintenance, in microseconds at the median and the 95th` +
    ` (the page's clock is ${isolated ? 'isolated' : 'not isolated, so coarse'})`);
  for (const [kind, calls] of Object.entries(kinds)) {
    if (calls.length < 300) throw Error(`${kind}: ${calls.length} plain calls, where the table is of 300`);
    const count = name => at(calls.map(made => made[name]), 50);
    const share = field => (100 * calls.reduce((sum, made) => sum + field(made), 0) / calls.reduce((sum, made) => sum + made.whole + made.served + made.debt, 0)).toFixed(1).padStart(5);
    console.log(`${kind}: ${calls.length} calls; ${count('read')} reads, ${count('write')} writes and ${count('len')} lengths`);
    const each = name => made => (made.ms[name] ?? 0) / Math.max(1, made[name]);
    const rows = [['whole', made => made.whole + made.served + made.debt], ['files', made => made.files],
      ['module', made => made.whole - made.files], ['worker', made => made.served + made.debt]];
    for (const [name, field] of rows) console.log(`  ${name.padEnd(8)} ${micro(calls, field)}   ${share(field)} in 100`);
    for (const name of ['read', 'write', 'len']) console.log(`  one ${name.padEnd(5)}${micro(calls, each(name))}`);
  }
} catch (error) {
  failed = true;
  console.error(error);
} finally {
  await browser.close();
  site.stop(true);
}
process.exit(failed ? 1 : 0);
