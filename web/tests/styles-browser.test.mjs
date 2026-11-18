// The style table against Chrome (web/src/styles.rs). The cases come from the
// table: every printed row at each representative value of its printer, lowered
// by the real build from one Contract fixture. In one page each generated element
// stands beside a literal reference rule, in identical containers; every computed
// property of both and of their children, and their boxes, must agree. One run
// reports every case that differs. EXACT_STYLES_RECORD=1 writes the verdicts to
// web/tests/styles-chrome.json, which the blocking slice holds the build to.
import { afterAll, beforeAll, expect, test } from 'bun:test';
import { mkdtempSync, rmSync, readFileSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { resolve } from 'node:path';

const root = resolve(import.meta.dir, '../..');
let browser, session, temp, data, version, comparedEffects;

const send = (method, params = {}) => browser.cdp.send(method, params, session);
const evaluate = async expression => {
  const result = await send('Runtime.evaluate', { expression, returnByValue: true, awaitPromise: true });
  if (result.exceptionDetails) throw new Error(JSON.stringify(result.exceptionDetails));
  return result.result.value;
};

beforeAll(async () => {
  temp = mkdtempSync(resolve(tmpdir(), 'exact-styles-'));
  const out = resolve(temp, 'cases.json');
  const cargo = Bun.spawnSync(['cargo', 'test', '-q', '-p', 'exact-static-web', '--lib', 'styles_cases_for_the_browser', '--', '--ignored'],
    { cwd: root, env: { ...process.env, EXACT_STYLES_CASES: out }, stdout: 'inherit', stderr: 'inherit' });
  if (cargo.exitCode !== 0) throw new Error('the style cases did not build');
  data = JSON.parse(readFileSync(out, 'utf8'));
  if (!process.env.CHROME && process.platform === 'darwin') process.env.CHROME = '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome';
  const { cdpBrowser } = await import('../../tools/browser/launch.mjs');
  browser = await cdpBrowser();
  ({ sessionId: session } = await browser.page('about:blank'));
  version = (await browser.cdp.send('Browser.getVersion')).product;
  console.info('clamp support: ' + JSON.stringify(await evaluate(`({standard:CSS.supports('line-clamp','2'),legacy:CSS.supports('-webkit-line-clamp','2')})`)));
  await send('Emulation.setDeviceMetricsOverride', { width: 1200, height: 800, deviceScaleFactor: 1, mobile: false });
  await evaluate(`document.open();document.write(${JSON.stringify(data.page)});document.close();true`);
  expect(await evaluate('document.scripts.length'), 'constant styles ship no script').toBe(0);
}, 120000);

afterAll(async () => {
  await browser?.close();
  if (temp) rmSync(temp, { recursive: true, force: true });
});

// In the page: each generated element (styled by `mutate[testid]` where a seed
// names it) beside its reference and a baseline of the shared declarations alone.
async function compare(cases, mutate) {
  const svgNS = 'http://www.w3.org/2000/svg';
  const pixelRows = /^(fill|stroke|stop|paint_order|clip_rule|vector_effect|marker_|svg_mask|mask_type|flood|lighting|color_interpolation_filters)/;
  const geometry = new Set(['cx', 'cy', 'r', 'x', 'y', 'rx', 'ry']);
  const read = e => {
    const s = getComputedStyle(e), values = {};
    for (const p of s) values[p] = s.getPropertyValue(p);
    const b = e.getBoundingClientRect(), c = e.closest('[data-box]').getBoundingClientRect();
    values.box = e.getClientRects().length ? [b.x - c.x, b.y - c.y, b.width, b.height].join(' ') : 'none';
    return values;
  };
  const tree = e => [e, ...e.querySelectorAll('*')].map(read);
  const pixels = async root => {
    const img = new Image();
    img.src = 'data:image/svg+xml,' + encodeURIComponent(new XMLSerializer().serializeToString(root));
    await img.decode();
    const canvas = document.createElement('canvas'); canvas.width = 200; canvas.height = 120;
    const ctx = canvas.getContext('2d'); ctx.drawImage(img, 0, 0);
    let hash = 2166136261;
    for (const n of ctx.getImageData(0, 0, 200, 120).data) hash = Math.imul(hash ^ n, 16777619);
    return hash >>> 0;
  };
  const box = (e, c, parentStyle) => {
    const holder = document.createElement('div'); holder.dataset.box = '';
    holder.style.cssText = 'position:fixed;left:0;top:0;display:flex;width:240px;height:160px;background:white;color:black;font:16px serif;z-index:100000';
    if (e.namespaceURI === svgNS) {
      const root = document.createElementNS(svgNS, 'svg');
      root.setAttribute('width', '200'); root.setAttribute('height', '120');
      root.innerHTML = '<defs><marker id="target" markerWidth="10" markerHeight="10" refX="5" refY="5"><circle cx="5" cy="5" r="4" fill="red"/></marker></defs>';
      if (c.style === 'svg_mask' || c.style === 'mask_type') root.innerHTML = '<defs><mask id="target"><rect width="120" height="100" fill="gray"/></mask></defs>';
      const group = document.createElementNS(svgNS, 'g');
      group.setAttribute('style', parentStyle); group.append(e); root.append(group); holder.append(root);
      if (e.localName === 'circle') for (const [p, v] of Object.entries({cx:60, cy:50, r:20})) e.setAttribute(p, v);
      if (e.localName === 'rect') for (const [p, v] of Object.entries({x:30, y:20, width:80, height:60})) e.setAttribute(p, v);
      if (c.style === 'clip_rule') {
        const clip = document.createElementNS(svgNS, 'clipPath'); clip.id = 'paint'; clip.setAttribute('style', parentStyle); clip.append(e); root.querySelector('defs').append(clip);
        const rect = document.createElementNS(svgNS, 'rect'); rect.setAttribute('width', '160'); rect.setAttribute('height', '100'); rect.setAttribute('fill', 'red'); rect.setAttribute('clip-path', 'url(#paint)'); root.append(rect);
      }
      if (c.style === 'stroke_dashoffset') e.setAttribute('stroke-dasharray', '5 7');
      if (e.localName === 'mask') {
        e.id = 'paint'; e.innerHTML = '<rect width="120" height="100" fill="gray"/>';
        root.querySelector('defs').append(e);
        const rect = document.createElementNS(svgNS, 'rect'); rect.setAttribute('width', '160'); rect.setAttribute('height', '100'); rect.setAttribute('fill', 'red'); rect.setAttribute('mask', 'url(#paint)'); root.append(rect);
      }
      if (e.localName === 'stop') {
        const gradient = document.createElementNS(svgNS, 'linearGradient'); gradient.id = 'paint'; gradient.append(e); root.querySelector('defs').append(gradient);
        const rect = document.createElementNS(svgNS, 'rect'); rect.setAttribute('width', '160'); rect.setAttribute('height', '100'); rect.setAttribute('fill', 'url(#paint)'); root.append(rect);
      }
      if (/^(stroke|paint_order|vector_effect)/.test(c.style)) {
        if (c.css !== 'stroke') e.setAttribute('stroke', 'blue');
        if (c.css !== 'stroke-width') e.setAttribute('stroke-width', '8');
        if (c.css !== 'fill') e.setAttribute('fill', 'red');
        if (c.style === 'vector_effect') group.setAttribute('transform', 'scale(1.5)');
      }
    } else {
      const parent = document.createElement('div'); parent.style.cssText = 'display:flex;align-items:flex-start;width:240px;height:160px;' + parentStyle;
      parent.append(e); holder.append(parent);
    }
    document.body.append(holder);
    return holder;
  };
  const setup = (e, c) => {
    if (c.style === 'line_clamp') {
      e.textContent = 'one two three four five six seven eight nine ten eleven twelve thirteen fourteen';
      e.style.width = '110px'; e.style.font = '16px/20px monospace'; e.style.flexShrink = '0';
    }
    if (/^grid_(template|auto|column|row)/.test(c.style)) {
      e.style.display = 'grid'; e.style.width = '200px'; e.style.height = '100px';
    }
    if (c.style === 'pointer_events') { e.style.width = '80px'; e.style.height = '60px'; }
    if (c.style === 'scroll_snap_type' || c.style === 'scroll_snap_align') {
      e.innerHTML = ''; e.style.width = '120px'; e.style.height = '60px'; e.style.overflow = 'scroll'; e.style.display = 'block'; e.style.flexShrink = '0';
      const track = document.createElement('div'); track.style.cssText = 'display:flex;width:600px;height:300px';
      for (let i = 0; i < 5; i++) {
        const item = document.createElement('div'); item.style.cssText = 'flex:none;width:120px;height:300px;scroll-snap-align:start';
        if (c.style === 'scroll_snap_align') item.style.scrollSnapAlign = e.style.scrollSnapAlign;
        track.append(item);
      }
      if (c.style === 'scroll_snap_align') e.style.scrollSnapType = 'both mandatory';
      e.append(track);
    }
  };
  const effects = async (e, c) => {
    const out = {};
    if (typeof e.getBBox === 'function') {
      const b = e.getBBox(); out.svgBox = [b.x, b.y, b.width, b.height];
    }
    if (/^(flood|lighting|color_interpolation_filters)/.test(c.style)) {
      // Filter primitives are a native paint probe for the emitted values;
      // this does not claim the node table projects a filter primitive.
      const probe = document.createElementNS(svgNS, 'svg'); probe.setAttribute('width', '200'); probe.setAttribute('height', '120');
      probe.style.color = getComputedStyle(e).color;
      const defs = document.createElementNS(svgNS, 'defs'), filter = document.createElementNS(svgNS, 'filter');
      filter.id = 'paint'; filter.setAttribute('filterUnits', 'userSpaceOnUse');
      for (const [p, v] of Object.entries({x:0, y:0, width:200, height:120})) filter.setAttribute(p, v);
      const primitive = document.createElementNS(svgNS, c.style.startsWith('flood') ? 'feFlood' : c.style === 'lighting_color' ? 'feDiffuseLighting' : 'feGaussianBlur');
      if (c.style === 'lighting_color') {
        const light = document.createElementNS(svgNS, 'feDistantLight'); light.setAttribute('azimuth', '45'); light.setAttribute('elevation', '60'); primitive.append(light);
      }
      if (c.style === 'color_interpolation_filters') primitive.setAttribute('stdDeviation', '8');
      primitive.style.setProperty(c.css, getComputedStyle(e).getPropertyValue(c.css));
      filter.append(primitive); defs.append(filter); probe.append(defs);
      const content = document.createElementNS(svgNS, 'g'); content.setAttribute('filter', 'url(#paint)');
      content.innerHTML = '<rect x="10" y="10" width="80" height="80" fill="red"/><rect x="90" y="10" width="80" height="80" fill="lime"/>';
      probe.append(content); out.paint = await pixels(probe);
    } else if (pixelRows.test(c.style) || geometry.has(c.style)) out.paint = await pixels(e.closest('svg'));
    if (c.style === 'line_clamp') out.lines = e.clientHeight / 20;
    if (/^grid_/.test(c.style)) out.tracks = [getComputedStyle(e).gridTemplateColumns, getComputedStyle(e).gridTemplateRows];
    if (c.style === 'pointer_events') {
      const b = e.getBoundingClientRect(); out.hit = e.contains(document.elementFromPoint(b.x + 5, b.y + 5));
    }
    if (c.style.startsWith('scroll_snap_')) { e.scrollTo(173, 117); await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve))); out.scroll = [e.scrollLeft, e.scrollTop]; }
    return out;
  };
  const differs = {}, observations = {};
  for (const c of cases) {
    const original = document.querySelector(`[data-testid="${c.testid}"]`);
    const modes = ['set', ...(!c.absent && c.inherited ? ['inherited'] : [])];
    for (const mode of modes) {
      const snapshots = [];
      for (const side of ['generated', 'reference']) {
        const e = original.cloneNode(true);
        const style = side === 'generated' ? (mutate[c.testid] ?? c.generated) : c.reference;
        e.setAttribute('style', mode === 'set' ? style : c.base);
        const holder = box(e, c, mode === 'inherited' ? style : '');
        setup(e, c);
        const observed = await effects(e, c);
        if (side === 'reference' && mode === 'set' && c.style === 'line_clamp' && !c.absent && c.expected !== 'none' && observed.lines !== Number(c.expected))
          throw new Error(`${c.key}: literal clamp exposes ${observed.lines} lines, expected ${c.expected}`);
        snapshots.push({computed: tree(e), effects: observed});
        holder.remove();
      }
      const key = mode === 'set' ? c.key : `${c.key}:${mode}`;
      observations[key] = snapshots[0].effects;
      if (JSON.stringify(snapshots[0]) !== JSON.stringify(snapshots[1])) {
        const found = [];
        for (const area of ['computed', 'effects']) {
          if (JSON.stringify(snapshots[0][area]) !== JSON.stringify(snapshots[1][area]))
            if (area === 'computed') {
              snapshots[0].computed.forEach((v, i) => {
                for (const p of Object.keys(v)) if (v[p] !== snapshots[1].computed[i][p]) found.push(`${i}:${p} ${v[p]} against ${snapshots[1].computed[i][p]}`);
              });
            } else found.push(`${area}: ${JSON.stringify(snapshots[0][area])} against ${JSON.stringify(snapshots[1][area])}`);
        }
        differs[key] = found;
      }
    }
  }
  return { differs, observations };
}

const run = async (mutate = {}) => evaluate(`(${compare})(${JSON.stringify(data.cases.filter(c => c.generated !== null))}, ${JSON.stringify(mutate)})`);

test('every printed style row matches a literal reference rule in Chrome', async () => {
  const { differs, observations } = await run();
  comparedEffects = observations;
  const refused = data.cases.filter(c => c.refused !== null);
  const compared = data.cases.filter(c => c.generated !== null);
  console.info(`styles: ${data.cases.length} cases over ${new Set(data.cases.map(c => c.style)).size} rows; ${compared.length} compared, ` +
    `${Object.keys(differs).length} differ, ${refused.length} refused, ${data.cases.length - compared.length - refused.length} unauthorable, ` +
    `${data.unprinted.length} rows not printed; ${version}`);
  if (process.env.EXACT_STYLES_RECORD === '1') {
    const cases = Object.fromEntries(compared.map(c => [c.key, differs[c.key]
      ? { generated: c.generated, same: false, differs: differs[c.key] } : { generated: c.generated, same: true, absent: c.absent, inherited: c.inherited, effects: observations[c.key], ...(c.inherited && !c.absent ? { inherited_effects: observations[`${c.key}:inherited`] } : {}) }]));
    writeFileSync(resolve(root, 'web/tests/styles-chrome.json'), JSON.stringify({ chrome: version, cases }, null, 1) + '\n');
  }
  const uncovered = [...new Set(data.cases.map(c => c.style))].filter(style => compared.filter(c => c.style === style && !c.absent).length < (style === 'outline_style' ? 1 : 2));
  const failures = [...uncovered.map(r => `${r}: fewer than two accepted values`), ...refused.map(c => `${c.key}: refused: ${c.refused}`), ...Object.entries(differs).map(([k, d]) => `${k}: ${d.join('; ')}`)];
  expect(failures, failures.join('\n')).toEqual([]);
}, 120000);

test('every style row the web does not print says why', () => {
  const silent = data.unprinted.filter(r => !(r.behaviour ?? r.not_yet)?.trim());
  expect(silent).toEqual([]);
  expect(data.unprinted.length + new Set(data.cases.map(c => c.style)).size).toBeGreaterThan(200);
});

test('all seven retained style mutations differ in Chrome', async () => {
  const mutate = {}, seeded = {};
  for (const s of data.seeds) {
    const c = data.cases.find(c => c.key === s.key);
    expect(c?.generated, `${s.seed}: ${s.key} is generated`).toContain(s.from);
    expect(c.generated.split(s.from).length - 1, `${s.seed}: exactly one anchor`).toBe(1);
    mutate[c.testid] = c.generated.replace(s.from, s.to);
    seeded[s.key] = s.seed;
  }
  const seededCases = data.cases.filter(c => c.generated !== null && mutate[c.testid] !== undefined);
  const { differs } = await evaluate(`(${compare})(${JSON.stringify(seededCases)}, ${JSON.stringify(mutate)})`);
  for (const [key, seed] of Object.entries(seeded)) expect(differs[key], `${seed} is refused`).toBeDefined();
}, 120000);


test('every SVG paint and geometry probe changes pixels across accepted values', () => {
  const paint = /^(fill|stroke|stop|paint_order|clip_rule|vector_effect|marker_|svg_mask|mask_type|flood|lighting|color_interpolation_filters)/;
  const geometry = new Set(['cx', 'cy', 'r', 'x', 'y', 'rx', 'ry']);
  const rows = new Map();
  for (const c of data.cases.filter(c => c.generated !== null && !c.absent && (paint.test(c.style) || geometry.has(c.style)))) {
    if (!rows.has(c.style)) rows.set(c.style, new Set());
    rows.get(c.style).add(comparedEffects[c.key]?.paint);
  }
  const inactive = [...rows].filter(([, values]) => values.has(undefined) || values.size < 2).map(([row]) => row);
  expect(inactive, `paint and geometry probes must observe changed pixels: ${inactive.join(', ')}`).toEqual([]);
});

import './shadow-browser.test.mjs';
