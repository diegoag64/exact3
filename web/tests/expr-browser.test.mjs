// The expression table against Chrome (web/src/expr.rs). The page is the
// expression fixture built by the real build (web/src/expr_tests.rs); it is
// served with its rows, and the text of every test id is read once the rows
// are shown and compared with the hostless engine's. One run reports every id
// that differs. EXACT_EXPR_RECORD=1 writes Chrome's texts and the page's hash
// to web/tests/expr-chrome.json, which the blocking slice holds the engine to.
import { afterAll, beforeAll, expect, test } from 'bun:test';
import { mkdtempSync, rmSync, readFileSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { resolve } from 'node:path';

const root = resolve(import.meta.dir, '../..');
let browser, session, server, temp, data, version;

const send = (method, params = {}) => browser.cdp.send(method, params, session);
const evaluate = async expression => {
  const result = await send('Runtime.evaluate', { expression, returnByValue: true, awaitPromise: true });
  if (result.exceptionDetails) throw new Error(JSON.stringify(result.exceptionDetails));
  return result.result.value;
};

// Every test id's text, once `count` of them are shown.
const texts = count => `new Promise((resolve, reject) => { const t0 = performance.now(); const read = () => {
  const found = {}; for (const e of document.querySelectorAll('[data-testid]')) found[e.dataset.testid] = e.textContent;
  if (Object.keys(found).length >= ${count}) resolve(found); else if (performance.now() - t0 > 10000) resolve(found); else setTimeout(read, 20); }; read(); })`;

async function show(html) {
  server?.stop(true);
  server = Bun.serve({ port: 0, fetch: request => new URL(request.url).pathname === '/rows'
    ? new Response(data.rows, { headers: { 'content-type': 'application/json' } })
    : new Response(html.replaceAll('https://expr.example', `http://127.0.0.1:${server.port}`), { headers: { 'content-type': 'text/html' } }) });
  await send('Page.navigate', { url: `http://127.0.0.1:${server.port}/` });
  return evaluate(texts(data.ids.length));
}

beforeAll(async () => {
  temp = mkdtempSync(resolve(tmpdir(), 'exact-expr-'));
  const out = resolve(temp, 'cases.json');
  const cargo = Bun.spawnSync(['cargo', 'test', '-q', '-p', 'exact-static-web', '--lib', 'expr_cases_for_the_browser', '--', '--ignored'],
    { cwd: root, env: { ...process.env, EXACT_EXPR_CASES: out }, stdout: 'inherit', stderr: 'inherit' });
  if (cargo.exitCode !== 0) throw new Error('the expression cases did not build');
  data = JSON.parse(readFileSync(out, 'utf8'));
  if (!process.env.CHROME && process.platform === 'darwin') process.env.CHROME = '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome';
  const { cdpBrowser } = await import('../../tools/browser/launch.mjs');
  browser = await cdpBrowser();
  ({ sessionId: session } = await browser.page('about:blank'));
  version = (await browser.cdp.send('Browser.getVersion')).product;
  await send('Page.enable');
}, 180000);

afterAll(async () => {
  server?.stop(true);
  await browser?.close();
  if (temp) rmSync(temp, { recursive: true, force: true });
});

const differences = found => data.ids.filter(id => found[id] !== data.engine[id])
  .map(id => `${id}: Chrome shows ${JSON.stringify(found[id] ?? 'missing')}, the runner ${JSON.stringify(data.engine[id])}`);

test('every lowered expression row presents in Chrome what the runner presents', async () => {
  const found = await show(data.html);
  const failures = differences(found);
  console.info(`expressions: ${data.ids.length} ids, ${failures.length} differ; ${version}`);
  if (process.env.EXACT_EXPR_RECORD === '1') {
    const record = { chrome: version, script: data.script, texts: Object.fromEntries(data.ids.map(id => [id, found[id] ?? 'missing'])) };
    writeFileSync(resolve(root, 'web/tests/expr-chrome.json'), JSON.stringify(record, null, 1) + '\n');
  }
  expect(failures, failures.join('\n')).toEqual([]);
}, 60000);

test('seeded wrong lowerings differ in Chrome', async () => {
  for (const s of data.seeds) {
    expect(data.html, `${s.seed} applies`).toContain(s.from);
    const found = await show(data.html.replace(s.from, s.to));
    expect(differences(found).some(d => d.startsWith(s.id)), `${s.seed} is refused`).toBe(true);
  }
}, 120000);
