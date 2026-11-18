import { tool } from '../../tools/browser/paths.mjs';
// The corpus in Chrome: the published page, each shape's geometry as the
// browser reports it, and each svg's raster at a device scale and scheme.
import { spawnSync } from 'node:child_process';
import { mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { resolve } from 'node:path';
import { cdpBrowser } from '../../tools/browser/launch.mjs';

export const here = import.meta.dir;
const root = resolve(here, '../..');
const target = resolve(here, 'target');

// Tolerances, in user units of the shape (icons are 24 units across).
// Chrome measures length along chords of its own flattening (a 0.5-unit
// tolerance: a 2-unit corner is one chord), so length is bounded loosely and
// the stations are compared as points on each other's outline, not by arc
// position.
export const tolerance = {
  bbox: 0.01,           // each of x, y, width, height
  lengthRelative: 0.03, // Chrome's chord length against the record's curve length
  onChrome: 0.01,       // each record station from Chrome's outline, sampled every 0.005 units
  onRecord: 0.01,       // each Chrome station from the record's outline
  ctm: 1e-4,            // each matrix entry, relative, against the box
};

export function trial(...args) {
  const built = spawnSync('cargo', ['build', '-q', '--locked', '--manifest-path', resolve(here, 'Cargo.toml')],
    { env: { ...process.env, CARGO_TARGET_DIR: target }, stdio: ['ignore', 'inherit', 'inherit'] });
  if (built.status) throw Error('the trial did not build');
  const run = spawnSync(tool(here, 'vectors-trial', ['--locked', '--manifest-path', resolve(here, 'Cargo.toml'), '--target-dir', target]), args, { cwd: here, maxBuffer: 1 << 28 });
  if (run.status) throw Error(`vectors-trial ${args.join(' ')}: ${run.stderr}`);
  return String(run.stdout);
}

export function records(seed) {
  return JSON.parse(trial('corpus', 'corpus', ...(seed ? ['--seed', seed] : [])));
}

// The browser's page: the corpus as the web publishes it, with the page's
// scheme following the emulated preference.
export async function openCorpus() {
  const out = mkdtempSync(resolve(tmpdir(), 'exact-vectors-'));
  trial('web', 'corpus', resolve(out, 'web'));
  const html = readFileSync(resolve(out, 'web/index.html'), 'utf8')
    .replace('</head>', '<style>:root{color-scheme:light dark;background:light-dark(#fff,#000)}body{background:light-dark(#fff,#000)}</style></head>');
  const server = Bun.serve({ port: 0, fetch: () => new Response(html, { headers: { 'Content-Type': 'text/html' } }) });
  const browser = await cdpBrowser();
  const { sessionId } = await browser.page('about:blank');
  // The dense geometry read shares the acceptance hook's five-minute deadline.
  const send = (method, params = {}) => browser.cdp.send(method, params, sessionId, 300000);
  const evaluate = async expression => {
    const r = await send('Runtime.evaluate', { expression, returnByValue: true, awaitPromise: true });
    if (r.exceptionDetails) throw Error(JSON.stringify(r.exceptionDetails));
    return r.result.value;
  };
  const page = {
    send, evaluate,
    async scale(deviceScaleFactor, dark) {
      await send('Emulation.setDeviceMetricsOverride', { width: 400, height: 900, deviceScaleFactor, mobile: false });
      await send('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-color-scheme', value: dark ? 'dark' : 'light' }] });
      await send('Page.navigate', { url: `http://localhost:${server.port}/` });
      for (let i = 0; i < 500; i++) {
        if (await evaluate(`document.readyState==='complete'&&!!document.querySelector('[data-testid]')`).catch(() => false)) return;
        await Bun.sleep(10);
      }
      throw Error('the corpus page did not load');
    },
    async close() { await browser.close(); server.stop(true); rmSync(out, { recursive: true, force: true }); },
  };
  await page.scale(1, false);
  return page;
}

// Every shape's getBBox, getTotalLength, getPointAtLength at 16 stations and
// its matrix from user units to its svg's box, by testId.
export function geometry(page) {
  return page.evaluate(`(() => {
    const out = {};
    for (const svg of document.querySelectorAll('svg[data-testid]')) {
      const box = svg.getBoundingClientRect();
      const toBox = new DOMMatrix().translate(-box.left, -box.top);
      for (const e of svg.querySelectorAll('path,circle,ellipse,rect,line,polyline,polygon')) {
        const b = e.getBBox(), length = e.getTotalLength();
        const points = [];
        for (let k = 0; k < 16; k++) { const p = e.getPointAtLength(length * k / 15); points.push([p.x, p.y]); }
        // Chrome's outline, densely: getPointAtLength evaluates the curve itself.
        const n = Math.min(40000, Math.ceil(length / 0.005)), dense = [];
        for (let k = 0; k <= n; k++) { const p = e.getPointAtLength(length * k / n); dense.push(p.x, p.y); }
        const m = toBox.multiply(e.getScreenCTM());
        out[e.dataset.testid] = { bbox: [b.x, b.y, b.width, b.height], length, points, ctm: [m.a, m.b, m.c, m.d, m.e, m.f], dense };
      }
    }
    return out;
  })()`);
}

// Each difference past tolerance, as one line; also the largest error per measure.
export function compare(corpus, chrome) {
  const failures = [], worst = { bbox: 0, lengthRelative: 0, onChrome: 0, onRecord: 0, ctm: 0 };
  let compared = 0;
  const note = (kind, id, err, detail) => {
    worst[kind] = Math.max(worst[kind], err);
    if (!(err <= tolerance[kind])) failures.push(`${id}: ${kind} off by ${err.toPrecision(3)} (${detail})`);
  };
  const seen = new Set();
  for (const r of corpus.records) {
    r.measures.forEach((m, i) => {
      if (!m) return;
      const id = r.nodeIds[i], c = chrome[id];
      seen.add(id);
      if (!c) return failures.push(`${id}: no element in Chrome`);
      compared++;
      m.bbox.forEach((v, k) => note('bbox', id, Math.abs(v - c.bbox[k]), `record ${m.bbox.map(x => x.toFixed(3))} chrome ${c.bbox.map(x => x.toFixed(3))}`));
      note('lengthRelative', id, Math.abs(m.length - c.length) / Math.max(c.length, 1e-9), `record ${m.length.toFixed(4)} chrome ${c.length.toFixed(4)}`);
      c.points.forEach((p, k) => note('onRecord', id, distance(m.outline, p), `Chrome's station ${k} at ${p.map(x => x.toFixed(3))}`));
      const outline = [];
      for (let k = 2; k < c.dense.length; k += 2) {
        // A jump between subpaths is not outline.
        if (Math.hypot(c.dense[k] - c.dense[k - 2], c.dense[k + 1] - c.dense[k - 1]) < 0.05) outline.push([c.dense[k - 2], c.dense[k - 1], c.dense[k], c.dense[k + 1]]);
      }
      if (outline.length === 0) outline.push([c.dense[0], c.dense[1], c.dense[0], c.dense[1]]);
      m.points.forEach((p, k) => note('onChrome', id, distance(outline, p), `the record's station ${k} at ${p.map(x => x.toFixed(3))}`));
      m.ctm.forEach((v, k) => note('ctm', id, Math.abs(v - c.ctm[k]) / Math.max(1, Math.abs(c.ctm[k])), `record ${m.ctm.map(x => x.toFixed(4))} chrome ${c.ctm.map(x => x.toFixed(4))}`));
    });
  }
  for (const id of Object.keys(chrome)) if (!seen.has(id) && chrome[id].length > 0) failures.push(`${id}: drawn by Chrome, absent from the record`);
  return { compared, failures, worst };
}

function distance(outline, [x, y]) {
  let best = Infinity;
  for (const [ax, ay, bx, by] of outline) {
    const dx = bx - ax, dy = by - ay, l = dx * dx + dy * dy;
    const t = l ? Math.max(0, Math.min(1, ((x - ax) * dx + (y - ay) * dy) / l)) : 0;
    best = Math.min(best, Math.hypot(ax + t * dx - x, ay + t * dy - y));
  }
  return outline.length ? best : Math.hypot(x, y);
}

// One svg's pixels at the page's scale: RGBA rows, from a screenshot clip.
export async function raster(page, testId) {
  const r = await page.evaluate(`(() => { const b = document.querySelector('[data-testid="${testId}"]').getBoundingClientRect(); return [b.left + scrollX, b.top + scrollY, b.width, b.height]; })()`);
  const shot = await page.send('Page.captureScreenshot', { format: 'png', captureBeyondViewport: true, clip: { x: r[0], y: r[1], width: r[2], height: r[3], scale: 1 } });
  return Buffer.from(shot.data, 'base64');
}

export { root };
