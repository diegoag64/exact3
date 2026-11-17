// The UIKit leg: the harness built for the simulator, the corpus drawn by
// VectorView at 2x and 3x in light and dark, compared with Chrome's raster of
// the same svg and with a hand-built UIKit view.
//
//   bun simulator.mjs                       every comparison, then each seed
//   bun simulator.mjs measure               first draw, footprint, colour change
//   bun simulator.mjs bytes                 a device release link with and without vectors
//
// It creates its own simulators and deletes them after.
import { execFileSync, spawnSync } from 'node:child_process';
import { existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { decodePng, encodePng } from '../../tools/browser/png.mjs';
import { here, openCorpus, raster, records, trial } from './browser.mjs';

const env = { ...process.env, DEVELOPER_DIR: '/Applications/Xcode.app/Contents/Developer' };
const app = resolve(here, 'target/app/Vectors.app');
const id = 'org.exact.trial.vectors';
const run = (cmd, args, opts = {}) => execFileSync(cmd, args, { env, encoding: 'utf8', maxBuffer: 1 << 28, ...opts });

// Antialiasing tolerance: a pixel differs when a channel is off by more than
// 64 of 255; a cell passes when at most 1% of its pixels differ and its mean
// channel difference is at most 4.
export const pixelTolerance = { channel: 64, fraction: 0.01, mean: 4 };

export function build() {
  mkdirSync(app, { recursive: true });
  trial('bundle', 'corpus', resolve(app, 'corpus.bin'));
  run('xcrun', ['-sdk', 'iphonesimulator', 'swiftc', '-O', '-D', 'VECTOR_SEEDS', '-target', 'arm64-apple-ios17.0-simulator',
    '-module-name', 'Harness', '-parse-as-library', '../../apple/vectors/swift/VectorRecord.swift', '../../apple/vectors/swift/VectorView.swift', 'swift/Harness.swift',
    '-o', resolve(app, 'Vectors')], { cwd: here });
  writeFileSync(resolve(app, 'Info.plist'), `<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>${id}</string><key>CFBundleExecutable</key><string>Vectors</string>
<key>CFBundleName</key><string>Vectors</string><key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleVersion</key><string>1</string><key>CFBundleShortVersionString</key><string>1</string>
<key>MinimumOSVersion</key><string>17.0</string><key>LSRequiresIPhoneOS</key><true/>
<key>CFBundleSupportedPlatforms</key><array><string>iPhoneSimulator</string></array>
<key>UIDeviceFamily</key><array><integer>1</integer></array><key>UILaunchScreen</key><dict/>
<key>UIApplicationSceneManifest</key><dict><key>UIApplicationSupportsMultipleScenes</key><false/></dict>
</dict></plist>`);
  run('codesign', ['--force', '--sign', '-', app]);
}

// The newest available iOS runtime that supports the device type.
const runtime = type => JSON.parse(run('xcrun', ['simctl', 'list', 'runtimes', '-j'])).runtimes
  .filter(r => (!process.env.VECTORS_RUNTIME || r.identifier === process.env.VECTORS_RUNTIME) && r.isAvailable && r.platform === 'iOS' && (r.supportedDeviceTypes ?? []).some(d => d.identifier === type)).at(-1).identifier;

export async function simulator(type, name, body) {
  const udid = run('xcrun', ['simctl', 'create', name, type, runtime(type)]).trim();
  try {
    run('xcrun', ['simctl', 'boot', udid]);
    run('xcrun', ['simctl', 'bootstatus', udid, '-b']);
    // A new simulator posts its setup notification over the first app's pixels.
    await Bun.sleep(10000);
    run('xcrun', ['simctl', 'install', udid, app]);
    return await body(udid);
  } finally {
    spawnSync('xcrun', ['simctl', 'shutdown', udid], { env });
    spawnSync('xcrun', ['simctl', 'delete', udid], { env });
  }
}

// Launch the harness with `args`, wait for `ready`, and return its Documents.
export async function launch(udid, args, seed = '') {
  spawnSync('xcrun', ['simctl', 'terminate', udid, id], { env });
  const data = run('xcrun', ['simctl', 'get_app_container', udid, id, 'data']).trim();
  const docs = resolve(data, 'Documents');
  rmSync(resolve(docs, 'ready'), { force: true });
  run('xcrun', ['simctl', 'launch', udid, id, ...args], { env: { ...env, SIMCTL_CHILD_VECTOR_SEED: seed } });
  for (let i = 0; i < 3000 && !existsSync(resolve(docs, 'ready')); i++) await Bun.sleep(20);
  if (!existsSync(resolve(docs, 'ready'))) throw Error(`the harness did not finish: ${args.join(' ')}`);
  return docs;
}

// Every cell of the corpus, page by page: its frame, shapes, and pixels.
async function cells(udid, { dark, hand, seed }) {
  const out = {};
  let from = 0, accessibility = [];
  for (;;) {
    const docs = await launch(udid, ['cells', ...(dark ? ['--dark'] : []), ...(hand ? ['--hand'] : []), '--from', String(from)], seed);
    const frames = JSON.parse(readFileSync(resolve(docs, 'frames.json'), 'utf8'));
    mkdirSync(resolve(here, 'target/shots'), { recursive: true });
    const shot = resolve(here, `target/shots/${udid.slice(0, 8)}-${dark ? 'dark' : 'light'}-${hand ? 'hand' : 'view'}-${seed || 'none'}-${from}.png`);
    // The screen is still once two screenshots in a row are identical (a
    // launch animation moves every cell).
    let image, last, stableSince = 0;
    for (let k = 0; k < 20; k++) {
      run('xcrun', ['simctl', 'io', udid, 'screenshot', '--type=png', shot], { stdio: ['ignore', 'pipe', 'pipe'] });
      const bytes = readFileSync(shot);
      if (last && bytes.equals(last)) { if (stableSince && Date.now() - stableSince >= 1000) { image = decodePng(bytes); break; } } else { stableSince = Date.now(); }
      last = bytes;
      await Bun.sleep(250);
    }
    if (!image) throw Error('the screen did not settle');
    for (const p of frames.placed) out[p.id] = { ...p, pixels: p.hand === false ? null : crop(image, p.frame, frames.scale) };
    accessibility.push(...frames.accessibility);
    if (frames.next === null || frames.next === undefined) return { cells: out, scale: frames.scale, accessibility };
    from = frames.next;
  }
}

function crop(image, [x, y, w, h], scale) {
  const [px, py, pw, ph] = [x, y, w, h].map(v => Math.round(v * scale));
  const data = new Uint8Array(pw * ph * 4);
  for (let r = 0; r < ph; r++) data.set(image.data.subarray(((py + r) * image.width + px) * 4, ((py + r) * image.width + px + pw) * 4), r * pw * 4);
  return { width: pw, height: ph, data };
}

export function difference(a, b) {
  if (!a || !b || a.width !== b.width || a.height !== b.height) return { fraction: 1, mean: 255, size: [a?.width, a?.height, b?.width, b?.height] };
  let differ = 0, sum = 0;
  for (let i = 0; i < a.data.length; i += 4) {
    let worst = 0;
    for (let c = 0; c < 3; c++) { const d = Math.abs(a.data[i + c] - b.data[i + c]); worst = Math.max(worst, d); sum += d; }
    if (worst > pixelTolerance.channel) differ++;
  }
  const n = a.data.length / 4;
  return { fraction: differ / n, mean: sum / (3 * n) };
}

// A failing cell as one image: the view, Chrome, and their difference.
function keep(name, a, b) {
  if (!a || !b || a.width !== b.width || a.height !== b.height) return;
  const { width: w, height: h } = a, out = { width: w * 3, height: h, data: new Uint8Array(w * 3 * h * 4) };
  for (let i = 0; i < w * h; i++) {
    const r = Math.floor(i / w), c = i % w, o = (r * w * 3 + c) * 4;
    out.data.set(a.data.subarray(i * 4, i * 4 + 4), o);
    out.data.set(b.data.subarray(i * 4, i * 4 + 4), o + w * 4);
    const d = Math.max(...[0, 1, 2].map(k => Math.abs(a.data[i * 4 + k] - b.data[i * 4 + k])));
    out.data.set([255, 255 - d, 255 - d, 255], o + 2 * w * 4);
  }
  mkdirSync(resolve(here, 'target/diff'), { recursive: true });
  writeFileSync(resolve(here, `target/diff/${name}.png`), encodePng(out));
}

const passes = d => d.fraction <= pixelTolerance.fraction && d.mean <= pixelTolerance.mean;

// The device types: one at 2x and one at 3x.
const devices = (process.env.VECTORS_SCALES ?? '2,3').split(',').map(Number).map(s => [{ 2: 'com.apple.CoreSimulator.SimDeviceType.iPhone-SE-3rd-generation', 3: 'com.apple.CoreSimulator.SimDeviceType.iPhone-17' }[s], s]);

async function compareAll(seeds) {
  build();
  const page = await openCorpus();
  const report = { legs: [], seeds: {} };
  try {
    for (const [type, scale] of devices) {
      await simulator(type, `vectors-trial-${scale}x`, async udid => {
        // First activation can display the simulator's setup notification over the app.
        await launch(udid, ['cells']);
        await Bun.sleep(12000);
        for (const dark of [false, true]) {
          await page.scale(scale, dark);
          const view = await cells(udid, { dark });
          const hand = await cells(udid, { dark, hand: true });
          const leg = { scale, dark, compared: 0, failures: [], worst: { fraction: 0, mean: 0 }, hand: { compared: 0, failures: [], skipped: 0 } };
          for (const [testId, cell] of Object.entries(view.cells)) {
            const chrome = decodePng(await raster(page, testId));
            const d = difference(cell.pixels, chrome);
            leg.compared++;
            leg.worst = { fraction: Math.max(leg.worst.fraction, d.fraction), mean: Math.max(leg.worst.mean, d.mean) };
            if (!passes(d)) { leg.failures.push(`${testId}: ${JSON.stringify(d)}`); keep(`${scale}x-${dark ? 'dark' : 'light'}-${testId}`, cell.pixels, chrome); }
            const h = hand.cells[testId];
            if (!h || h.hand === false) { leg.hand.skipped++; continue; }
            leg.hand.compared++;
            const dh = difference(cell.pixels, h.pixels);
            const framesEqual = JSON.stringify(h.frame) === JSON.stringify(cell.frame) && h.shapes.length === cell.shapes.length
              && h.shapes.every((s, i) => s.every((v, k) => Math.abs(v - cell.shapes[i][k]) < 1e-3));
            if (dh.fraction > 0 || !framesEqual) leg.hand.failures.push(`${testId}: frames ${framesEqual ? 'equal' : 'differ'}, pixels ${JSON.stringify(dh)}`);
          }
          // A labelled svg is an image with its label; any other is hidden.
          const labels = Object.fromEntries(records().records.map(r => [r.testId, r.record.label]));
          for (const a of view.accessibility) {
            const want = labels[a.id] ?? null;
            const ok = want === null ? !a.element && a.hidden : a.element && a.image && !a.hidden && a.label === want;
            if (!ok) leg.failures.push(`${a.id}: accessibility ${JSON.stringify(a)}, record label ${JSON.stringify(want)}`);
          }
          leg.accessibility = { views: view.accessibility.length, labelled: view.accessibility.filter(a => a.element).length };
          report.legs.push(leg);
          console.log(JSON.stringify({ scale, dark, compared: leg.compared, failures: leg.failures.length, worst: leg.worst, accessibility: leg.accessibility, hand: { compared: leg.hand.compared, skipped: leg.hand.skipped, failures: leg.hand.failures.length } }));
        }
        if (scale === 3) {
          for (const [seed, dark, cell] of seeds) {
            await page.scale(scale, dark);
            const seeded = await cells(udid, { dark, seed });
            const d = difference(seeded.cells[cell].pixels, decodePng(await raster(page, cell)));
            report.seeds[seed] = { cell, dark, ...d, refused: !passes(d) };
            console.log(JSON.stringify({ seed, ...report.seeds[seed] }));
          }
        }
      });
    }
  } finally { await page.close(); }
  return report;
}

async function measure() {
  build();
  const rows = [];
  await simulator(devices.at(-1)[0], 'vectors-trial-measure', async udid => {
    for (const count of [15, 200]) for (const renderer of ['layers', 'draw']) for (let k = 0; k < 5; k++) {
      const docs = await launch(udid, ['measure', '--count', String(count), '--renderer', renderer]);
      rows.push(JSON.parse(readFileSync(resolve(docs, 'measure.json'), 'utf8')));
    }
  });
  return rows;
}

// The trial product linked for a device, as the Apple build compiles Swift
// (-Osize, whole module, no reflection metadata), with and without vectors.
function bytes() {
  const out = resolve(here, 'target/bytes');
  mkdirSync(out, { recursive: true });
  const link = (name, files, flags) => {
    const exe = resolve(out, name), map = resolve(out, `${name}.map`);
    run('xcrun', ['-sdk', 'iphoneos', 'swiftc', '-parse-as-library', '-Osize', '-whole-module-optimization', '-num-threads', '4',
      '-swift-version', '5', '-module-name', 'Product', '-target', 'arm64-apple-ios17.0', '-Xfrontend', '-disable-reflection-metadata',
      '-Xlinker', '-no_function_starts', '-Xlinker', '-dead_strip', '-Xlinker', '-map', '-Xlinker', map, ...flags, ...files, '-o', exe], { cwd: here });
    run('strip', ['-x', '-o', `${exe}.stripped`, exe]);
    const segments = Object.fromEntries(run('size', ['-m', exe]).split('\n').filter(l => /^Segment __TEXT|^\tSection __text|^\tSection __const|^Segment __DATA_CONST|^Segment __DATA:/.test(l))
      .map(l => { const m = l.trim().match(/^(Segment|Section) (\S+): (\d+)/); return [m[2], Number(m[3])]; }));
    const objects = {}, files2 = [];
    const text = readFileSync(map, 'utf8');
    for (const line of text.split('\n')) {
      const o = line.match(/^\[\s*(\d+)\] (.*)$/); if (o) files2[Number(o[1])] = o[2].split('/').at(-1);
      const sym = line.match(/^0x[0-9A-F]+\s+0x([0-9A-F]+)\s+\[\s*(\d+)\]/); if (sym) objects[files2[Number(sym[2])]] = (objects[files2[Number(sym[2])]] ?? 0) + parseInt(sym[1], 16);
    }
    return { file: readFileSync(exe).length, stripped: readFileSync(`${exe}.stripped`).length, segments, objects };
  };
  const base = link('base', ['swift/Product.swift'], []);
  const vectors = link('vectors', ['swift/Product.swift', '../../apple/vectors/swift/VectorRecord.swift', '../../apple/vectors/swift/VectorView.swift'], ['-D', 'VECTORS']);
  const corpus = records();
  const icons = corpus.records.filter(r => r.testId.startsWith('icon-'));
  const tree = corpus.records.filter(r => r.testId.startsWith('tree-'));
  return {
    base, vectors, delta: { stripped: vectors.stripped - base.stripped, file: vectors.file - base.file },
    records: { icons: icons.length, iconBytes: icons.reduce((a, r) => a + r.bytes, 0), iconShapes: icons.reduce((a, r) => a + r.record.nodes.length, 0),
      tree: tree.map(r => [r.testId, r.bytes]), corpus: corpus.records.reduce((a, r) => a + r.bytes, 0), corpusRecords: corpus.records.length },
  };
}

if (import.meta.main) {
  if (process.argv[2] === 'bytes') {
    const b = bytes();
    writeFileSync(resolve(here, 'target/bytes.json'), JSON.stringify(b, null, 1));
    console.log(JSON.stringify({ delta: b.delta, base: { stripped: b.base.stripped, segments: b.base.segments }, vectors: { stripped: b.vectors.stripped, segments: b.vectors.segments },
      objects: Object.fromEntries(Object.entries(b.vectors.objects).filter(([k]) => /Vector|Product/.test(k))), baseObjects: Object.fromEntries(Object.entries(b.base.objects).filter(([k]) => /Product/.test(k))), records: b.records }, null, 1));
  } else if (process.argv[2] === 'measure') {
    const rows = await measure();
    writeFileSync(resolve(here, 'target/measure.json'), JSON.stringify(rows, null, 1));
    console.log(JSON.stringify(rows));
  } else {
    const seeds = [['butt', false, 'case-cap-round'], ['nonzero', false, 'case-star-evenodd'], ['stroke-twice', false, 'icon-plus'], ['current-light', true, 'icon-check']];
    const report = await compareAll(seeds);
    writeFileSync(resolve(here, 'target/pixels.json'), JSON.stringify(report, null, 1));
    const failed = report.legs.some(l => l.failures.length || l.hand.failures.length) || Object.values(report.seeds).some(s => !s.refused);
    process.exit(failed ? 1 : 0);
  }
}
