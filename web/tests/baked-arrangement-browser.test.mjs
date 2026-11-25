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
    root = await mkdtemp(join(tmpdir(), 'baked-arrangement-'));
    const cargo = Bun.spawn(['cargo', 'test', '--locked', '-p', 'exact-static-web', '--test',
      'baked_arrangement', 'baked_arrangement_omits_dead_menus',
      '--', '--ignored', '--exact'], {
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

function frame(page) {
  return page.evaluate(() => ({
    screens: Array.from(document.querySelectorAll('[data-testid^="arrangement-"][data-testid$="-screen"]'), node => [
      node.getAttribute('data-testid'),
      node.querySelector('[data-testid$="-title"]').textContent,
      !!node.closest('[inert],[hidden]'),
    ]),
    menus: document.querySelectorAll('[popover],[popovertarget],[style*="position-area"]').length,
  }));
}

async function sameDocument(page) {
  if (await page.evaluate(() => window.arrangementDocument) !== true) {
    throw new Error('Navigation replaced the document');
  }
}

for (const mode of ['release', 'development']) {
  test(`${mode} keeps arrangement menus absent across cold entry, push and Back`, async () => {
    const site = join(root, mode);
    const table = await Bun.file(join(site, 'routes.json')).json();
    const server = Bun.serve({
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
    const live = await browser.newPage();
    const cold = await browser.newPage({ javaScriptEnabled: false });
    const errors = [];
    live.on('pageerror', error => errors.push(error.message));
    const url = path => new URL(path, server.url).href;
    const one = { screens: [['arrangement-1-screen', 'Arrangement', false]], menus: 0 };
    const two = { screens: [
      ['arrangement-1-screen', 'Arrangement', true],
      ['arrangement-2-screen', 'Arrangement 2', false],
    ], menus: 0 };
    try {
      await cold.goto(url('/arrangement/2'));
      expect(await frame(cold)).toEqual(two);
      await live.goto(url('/arrangement'));
      expect(await frame(live)).toEqual(one);
      await live.evaluate(() => { window.arrangementDocument = true; });
      await live.getByTestId('arrangement-1-next').click();
      await live.waitForURL(url('/arrangement/2'));
      await sameDocument(live);
      expect(await frame(live)).toEqual(two);
      await live.goBack();
      await live.waitForURL(url('/arrangement'));
      expect(await frame(live)).toEqual(one);
      await sameDocument(live);
      expect(errors).toEqual([]);
      const reloaded = await live.goto(url('/arrangement/2'));
      expect(reloaded?.status()).toBe(200);
      await expect(sameDocument(live)).rejects.toThrow('Navigation replaced the document');
    } finally {
      await Promise.all([live.close(), cold.close()]);
      server.stop(true);
    }
  });
}
