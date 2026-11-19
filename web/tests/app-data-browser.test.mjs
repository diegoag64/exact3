import { expect, test } from 'bun:test';
import { join } from 'node:path';
import { suiteBrowser } from '../../tools/browser/launch.mjs';

const publications = process.env.EXACT_APP_DATA_PRODUCT;
for (const mode of ['release', 'development']) {
  test.skipIf(!publications)(`${mode} shows the first answer with no app call`, async () => {
    const files = new Map([
      ['/', 'index.html'], ['/answer', 'answer/index.html'], ['/404', '404.html'],
    ]);
    const requests = [];
    const site = Bun.serve({
      hostname: '127.0.0.1', port: 0,
      fetch(request) {
        const path = new URL(request.url).pathname;
        requests.push(path);
        const file = files.get(path);
        return file ? new Response(Bun.file(join(publications, mode, file)))
          : new Response(null, { status: 404 });
      },
    });
    const browser = await suiteBrowser();
    try {
      for (const javaScriptEnabled of [false, true]) {
        const page = await browser.newPage({ javaScriptEnabled });
        const errors = [];
        page.on('pageerror', error => errors.push(String(error)));
        try {
          await page.goto(new URL('answer', site.url).href);
          expect(await page.getByTestId('data-answer').textContent()).toBe('6');
          if (mode === 'release') expect(await page.locator('script').count()).toBe(0);
          await page.getByRole('link', { name: 'Quiet page' }).click();
          expect(await page.getByRole('heading').textContent()).toBe('Quiet page');
          await page.getByRole('link', { name: 'Letter count' }).click();
          expect(await page.getByTestId('data-answer').textContent()).toBe('6');
          expect(errors).toEqual([]);
        } finally { await page.context().close(); }
      }
      const documents = ['/answer', '/', '/answer', '/answer'];
      if (mode === 'release') documents.push('/', '/answer');
      expect(requests).toEqual(documents);
    } finally {
      await browser.close();
      site.stop(true);
    }
  }, 15000);
}
