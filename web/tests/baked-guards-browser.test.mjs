import { afterAll, beforeAll, expect, test } from 'bun:test';
import { mkdtemp, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { suiteBrowser } from '../../tools/browser/launch.mjs';
import { documentFor } from './routes-publication.mjs';

let root, browser;
beforeAll(async () => {
  root = process.env.EXACT_ARRANGEMENT_OUT;
  if (!root) {
    root = await mkdtemp(join(tmpdir(), 'baked-guards-'));
    const cargo = Bun.spawn(['cargo', 'test', '--locked', '-p', 'exact-static-web',
      '--lib', 'app_data::tests::baked_guard_browser_publications', '--', '--ignored', '--exact'], {
      env: { ...process.env, CARGO_INCREMENTAL: '0', EXACT_ARRANGEMENT_OUT: root },
      stdout: 'inherit', stderr: 'inherit',
    });
    expect(await cargo.exited).toBe(0);
  }
  browser = await suiteBrowser();
}, 120_000);

afterAll(async () => {
  await browser?.close();
  if (root && !process.env.EXACT_ARRANGEMENT_OUT) {
    await rm(root, { recursive: true, force: true });
  }
});

async function serve(site) {
  const table = await Bun.file(join(site, 'routes.json')).json();
  return Bun.serve({
    hostname: '127.0.0.1', port: 0,
    fetch(request) {
      const path = new URL(request.url).pathname;
      if (path.startsWith('/regions/') || path.endsWith('.js')) {
        return new Response(Bun.file(join(site, path)));
      }
      const row = documentFor(table, path);
      return new Response(Bun.file(join(site, row.document)), {
        status: row.status ?? 200, headers: { 'Content-Type': 'text/html' },
      });
    },
  });
}

for (const mode of ['release', 'development']) {
  test(`${mode} keeps opposite baked guards across cold entry and navigation`, async () => {
    const server = await serve(join(root, 'guards', mode));
    const live = await browser.newPage();
    const cold = await browser.newPage({ javaScriptEnabled: false });
    const url = path => new URL(path, server.url).href;
    const check = async (page, title) => {
      expect(await page.getByTestId('unavailable').count()).toBe(0);
      const visible = page.locator('[data-testid="available"]:not([inert],[hidden],[inert] *,[hidden] *)');
      expect(await visible.count()).toBe(1);
      expect(await visible.getByTestId('route-title').textContent()).toBe(title);
    };
    try {
      for (const [path, title] of [['/', 'Home'], ['/detail', 'Detail']]) {
        await cold.goto(url(path));
        await check(cold, title);
      }
      await live.goto(url('/'));
      await check(live, 'Home');
      await live.evaluate(() => { window.guardDocument = true; });
      await live.getByTestId('next').click();
      await live.waitForURL(url('/detail'));
      expect(await live.evaluate(() => window.guardDocument)).toBe(true);
      await check(live, 'Detail');
      await live.goBack();
      await live.waitForURL(url('/'));
      expect(await live.evaluate(() => window.guardDocument)).toBe(true);
      await check(live, 'Home');
    } finally {
      await Promise.all([live.close(), cold.close()]);
      server.stop(true);
    }
  });
}

test('a mode token traces when the first authored site is omitted', async () => {
  for (const mode of ['release', 'development']) {
    const server = await serve(join(root, 'guards', mode));
    const page = await browser.newPage();
    const read = () => page.getByTestId('mode').evaluate((node, development) => ({
      gap: getComputedStyle(node).rowGap,
      trace: development ? document.body.sessionHost.styleTrace('mode', 'row_gap')[0] : null,
    }), mode === 'development');
    try {
      await page.goto(server.url.href);
      for (const [value, gap] of [['compact', '4px'], ['roomy', '8px']]) {
        const result = await read();
        expect(result.gap).toBe(gap);
        if (mode === 'development') {
          expect(result.trace.origin.name).toBe('space');
          expect(result.trace.selection.inputs).toEqual([{ kind: 'mode', axis: 'density', value }]);
        }
        if (value === 'compact') await page.getByTestId('roomy').click();
      }
    } finally {
      await page.close();
      server.stop(true);
    }
  }
});
