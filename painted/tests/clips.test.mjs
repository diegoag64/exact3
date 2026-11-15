import assert from 'node:assert/strict';
import { readFileSync, readdirSync, writeFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { rolldown } from 'rolldown';
import { chromium } from '../../tools/browser/launch.mjs';
import { chromium as playwright } from 'playwright-core';
import { stageHostGlue } from '../../host/web-js/glue.mjs';
import { hostFixtureFile } from '../../host/web/tests/glue-fixture.mjs';
const work = process.argv[2], root = resolve(import.meta.dir, '../..');
const failures = [], pages = new Map();
const server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(req) {
  return new Response(pages.get(new URL(req.url).pathname), { headers: { 'Content-Type': 'text/html; charset=utf-8' } });
} });
const browser = await playwright.launch({ executablePath: chromium().executable, headless: true });
try {
  for (const [name, clips] of JSON.parse(readFileSync(resolve(work, 'cases.json')))) {
    try {
      const dir = resolve(work, name);
      for (const folder of ['host/web', 'host/web-js']) for (const file of readdirSync(resolve(root, folder)).filter(f => f.endsWith('.js'))) {
        writeFileSync(resolve(dir, file), hostFixtureFile(resolve(root, folder, file)));
      }
      stageHostGlue(root, dir);
      writeFileSync(resolve(dir, 'entry.js'), "import app from './app.js';app();globalThis.ready=true;");
      const bundle = await rolldown({ input: resolve(dir, 'entry.js'), logLevel: 'silent', external: ['./draw.js'] });
      await bundle.write({ file: resolve(dir, 'bundle.js'), format: 'iife', codeSplitting: false });
      await bundle.close();
      const css = readFileSync(resolve(dir, 'app.css'), 'utf8'), js = readFileSync(resolve(dir, 'bundle.js'), 'utf8');
      pages.set(`/${name}`, `<!doctype html><style>html,body{margin:0}${css}</style><div id="exact-root"></div><script>${js}</script>`);
      const page = await browser.newPage({ viewport: { width: 390, height: 844 } });
      page.on('pageerror', error => console.error(error.message));
      try {
        await page.goto(`${server.url}${name}`);
        await page.waitForFunction(() => globalThis.ready, null, { timeout: 5000 });
        for (const [id, expected] of clips) {
          const actual = await page.evaluate(id => {
            const n = document.querySelector(`[data-testid="${id}"]`), r = n.getBoundingClientRect();
            return [r.x + n.clientLeft, r.y + n.clientTop, n.clientWidth, n.clientHeight];
          }, id);
          actual.forEach((value, i) => { if (!Number.isFinite(value) || Math.abs(value - expected[i]) > 0.01) failures.push(`${name} ${id}[${i}]: browser=${value}, scene=${expected[i]}`); });
        }
        console.log(`${name}: checked padding box against ClipRect within 0.01 px`);
      } finally { await page.close(); }
    } catch (error) { failures.push(error.message); }
  }
} finally { await browser.close(); server.stop(true); }
assert.deepEqual(failures, []);
