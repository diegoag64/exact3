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
let browser, session, temp, data, version;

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
  await send('Emulation.setDeviceMetricsOverride', { width: 1200, height: 800, deviceScaleFactor: 1, mobile: false });
  await evaluate(`document.open();document.write(${JSON.stringify(data.page)});document.close();true`);
}, 120000);

afterAll(async () => {
  await browser?.close();
  if (temp) rmSync(temp, { recursive: true, force: true });
});

// In the page: each generated element (styled by `mutate[testid]` where a seed
// names it) beside its reference and a baseline of the shared declarations alone.
function compare(cases, mutate) {
  const read = e => {
    const s = getComputedStyle(e), values = {};
    for (const p of s) values[p] = s.getPropertyValue(p);
    const b = e.getBoundingClientRect(), c = e.closest('[data-box]').getBoundingClientRect();
    values['box'] = e.getClientRects().length ? [b.x - c.x, b.y - c.y, b.width, b.height].join(' ') : 'none';
    return values;
  };
  const tree = e => [e, ...e.querySelectorAll('*')].map(read);
  const box = child => {
    const c = document.createElement('div');
    c.dataset.box = '';
    c.style.cssText = 'display:flex;width:240px;height:80px;position:relative;margin:0 0 8px;padding:0;border:0';
    c.append(child); document.body.append(c); return child;
  };
  const twin = (g, style) => { const e = document.createElement(g.tagName); e.setAttribute('style', style); e.innerHTML = g.innerHTML; return box(e); };
  const differs = {}, vacuous = [];
  for (const c of cases) {
    const g = box(document.querySelector(`[data-testid="${c.testid}"]`).cloneNode(true));
    if (mutate[c.testid] !== undefined) g.setAttribute('style', mutate[c.testid]);
    const r = twin(g, c.reference), base = twin(g, c.reference.slice(0, c.reference.lastIndexOf(';', c.reference.length - 2) + 1));
    const [gt, rt, bt] = [tree(g), tree(r), tree(base)];
    const found = [];
    gt.forEach((values, i) => {
      for (const p of new Set([...Object.keys(values), ...Object.keys(rt[i])]))
        if (values[p] !== rt[i][p]) found.push(`${i ? `child ${i} ` : ''}${p}: ${values[p]} against ${rt[i][p]}`);
    });
    if (found.length) differs[c.key] = found.slice(0, 6);
    if (JSON.stringify(rt) === JSON.stringify(bt)) vacuous.push(c.key);
    for (const e of [g, r, base]) e.parentElement.remove();
  }
  return { differs, vacuous };
}

const run = async (mutate = {}) => evaluate(`(${compare})(${JSON.stringify(data.cases.filter(c => c.generated !== null))}, ${JSON.stringify(mutate)})`);

test('every printed style row matches a literal reference rule in Chrome', async () => {
  const { differs, vacuous } = await run();
  const refused = data.cases.filter(c => c.refused !== null);
  const compared = data.cases.filter(c => c.generated !== null);
  console.info(`styles: ${data.cases.length} cases over ${new Set(data.cases.map(c => c.style)).size} rows; ${compared.length} compared, ` +
    `${Object.keys(differs).length} differ, ${refused.length} refused, ${data.cases.length - compared.length - refused.length} unauthorable, ` +
    `${vacuous.length} equal to the baseline; ${data.unprinted.length} rows not printed; ${version}`);
  if (process.env.EXACT_STYLES_RECORD === '1') {
    const cases = Object.fromEntries(compared.map(c => [c.key, differs[c.key]
      ? { generated: c.generated, same: false, differs: differs[c.key] } : { generated: c.generated, same: true }]));
    writeFileSync(resolve(root, 'web/tests/styles-chrome.json'), JSON.stringify({ chrome: version, cases }, null, 1) + '\n');
  }
  const failures = [...refused.map(c => `${c.key}: refused: ${c.refused}`), ...Object.entries(differs).map(([k, d]) => `${k}: ${d.join('; ')}`)];
  expect(failures, failures.join('\n')).toEqual([]);
}, 120000);

test('every style row the web does not print says why', () => {
  const silent = data.unprinted.filter(r => !(r.behaviour ?? r.not_yet)?.trim());
  expect(silent).toEqual([]);
  expect(data.unprinted.length + new Set(data.cases.map(c => c.style)).size).toBeGreaterThan(200);
});

test('seeded wrong name, dropped unit, swapped corners and misplaced keyword each differ', async () => {
  const mutate = {}, seeded = {};
  for (const s of data.seeds) {
    const c = data.cases.find(c => c.key === s.key);
    expect(c?.generated, `${s.seed}: ${s.key} is generated`).toContain(s.from);
    mutate[c.testid] = c.generated.replace(s.from, s.to);
    seeded[s.key] = s.seed;
  }
  const { differs } = await run(mutate);
  for (const [key, seed] of Object.entries(seeded)) expect(differs[key], `${seed} is refused`).toBeDefined();
}, 120000);
