import { afterAll, beforeAll, expect, test } from 'bun:test';
import { existsSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { suiteBrowser } from '../../tools/browser/launch.mjs';
import { tool } from '../../tools/browser/paths.mjs';
import { hostFixtureFile } from '../web/tests/glue-fixture.mjs';

const root = resolve(import.meta.dir, '../..');
const source = `component App
  state rows: string[2] = []
  state draft = ""
  state wrote = false
  action edit(value: string)
    draft = value
  action save
    wrote = true
    rows = draft.split(",")
  view
    column
      input value=draft input=edit aria-label="Draft" testId="draft"
      button press=save testId="save"
        text "Save"
      text rows.join(",") testId="result"
      text wrote.toString() testId="wrote"
`;
let browser, work, compiler;
beforeAll(async () => {
  compiler = process.env.EXACT_LIST_MAXIMUM_DEV_CLI ?? tool(root, 'exact-web-js');
  work = mkdtempSync(join(root, 'target/list-checkpoint-'));
  browser = await suiteBrowser('chromium');
});
afterAll(async () => {
  await browser?.close();
  if (work) rmSync(work, { recursive: true, force: true });
});

async function publication(dev, checkpoint, exercise, contract = source, ready = "result") {
  const app = join(work, 'app.contract');
  const output = mkdtempSync(join(work, 'out-'));
  writeFileSync(app, contract);
  const result = Bun.spawnSync([compiler, 'js', app, '-o', output, ...(dev ? ['--dev-reload'] : [])], { cwd: root });
  expect(result.exitCode, result.stderr.toString()).toBe(0);
  const server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(request) {
    const path = new URL(request.url).pathname.slice(1);
    if (!path) {
      const carry = checkpoint ? `<script type="application/vnd.exact.dev-checkpoint">${JSON.stringify(checkpoint)}</script>` : '';
      return new Response(`${carry}<div id="exact-root"></div><script type="module">import app from '/app.js';app();</script>`,
        { headers: { 'content-type': 'text/html' } });
    }
    const bases = path.startsWith('web/') ? [resolve(root, 'host')] : [output, import.meta.dir, resolve(root, 'host/web')];
    const file = bases.map(base => resolve(base, path)).find(existsSync);
    if (!file) return new Response('Not found', { status: 404 });
    return new Response(hostFixtureFile(file), { headers: { 'content-type': 'text/javascript' } });
  }});
  const page = await browser.newPage();
  const errors = [];
  page.on('pageerror', error => errors.push(error.message));
  try {
    await page.goto(server.url.href);
    expect(errors).toEqual([]);
    await page.getByTestId(ready).waitFor({ state: 'attached', timeout: 5000 });
    await exercise(page);
  } finally {
    await page.context().close();
    server.stop(true);
  }
}

test('development reload starts narrowed slots from the initializer', async () => {
  const kept = (type, value) => ({ time: 0, slots: [['rows', type, value]] });
  for (const [checkpoint, visible] of [
    [kept(['[', 's'], ['a', 'b', 'c']), ''],
    [kept(['[', 's', 2], ['a', 'b']), 'a,b'],
    [kept(['[', 's', 2], ['a', 'b', 'c']), ''],
    [null, ''],
  ]) {
    await publication(true, checkpoint, async page => {
      expect(await page.getByTestId('result').textContent()).toBe(visible);
    });
  }
});

test('development carries only fitting resource answers with the declared descriptor', async () => {
  const requests = [];
  const api = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(request) {
    requests.push(new URL(request.url).pathname);
    return Response.json(['fresh'], { headers: { 'access-control-allow-origin': '*' } });
  }});
  const app = `source load() as shape string[2]
  url "${api.url}rows"
component App
  resource rows = load() as shape string[2] else empty()
  view
    text rows.join(",") testId="rows"
`;
  const kept = (type, value) => ({ time: 0, answers: [['rows', 'load', [], value, type, true]] });
  try {
    for (const [dev, checkpoint, visible, asks] of [
      [true, kept(['[', 's', 2], ['a', 'b']), 'a,b', 0],
      [true, kept(['[', 's', 2], ['a', 'b', 'c']), 'fresh', 1],
      [true, kept(['[', 's'], ['a', 'b']), 'fresh', 1],
      [false, null, 'fresh', 1],
    ]) {
      requests.length = 0;
      await publication(dev, checkpoint, async page => {
        if (asks && checkpoint) {
          expect(await page.getByTestId('rows').textContent()).not.toBe(checkpoint.answers[0][3].join(','));
        }
        await page.getByText(visible, { exact: true }).waitFor({ timeout: 5000 });
        expect(await page.getByTestId('rows').textContent()).toBe(visible);
        expect(requests).toEqual(asks ? ['/rows'] : []);
      }, app, 'rows');
    }
  } finally {
    api.stop(true);
  }
}, 30000);

for (const dev of [false, true]) {
  test(`${dev ? 'development' : 'release'} web host refuses an oversized slot write atomically`, async () => {
    await publication(dev, null, async page => {
      await page.getByTestId('draft').fill('a,b,c');
      await page.getByTestId('save').click();
      expect(await page.getByTestId('result').textContent()).toBe('');
      expect(await page.getByTestId('wrote').textContent()).toBe('false');
      await page.getByTestId('draft').fill('a,b');
      await page.getByTestId('save').click();
      expect(await page.getByTestId('result').textContent()).toBe('a,b');
      expect(await page.getByTestId('wrote').textContent()).toBe('true');
    });
  });
}
