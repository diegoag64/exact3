import assert from 'node:assert/strict';
import {join} from 'node:path';
import {suiteBrowser} from '../../tools/browser/launch.mjs';
import {documentFor} from './routes-publication.mjs';

const root = process.argv[2];

async function check(browser, shape, count, development, seed = false) {
  const path = join(root, `${shape}${seed ? '-seed' : ''}-${count}-${development}`);
  const routes = await Bun.file(join(path, 'routes.json')).json();
  const regions = await Bun.file(join(path, 'regions.json')).json();
  const transfers = [];
  const server = Bun.serve({hostname: '127.0.0.1', port: 0, async fetch(request) {
    const url = new URL(request.url);
    if (url.pathname === '/favicon.ico') return new Response(null, {status: 204});
    if (url.pathname.startsWith('/regions/')) {
      transfers.push(url.pathname);
      const file = Bun.file(join(path, url.pathname));
      return new Response(file, {headers: {'content-type': 'text/javascript', 'cache-control': 'max-age=60'}});
    }
    const row = documentFor(routes, url.pathname + url.search);
    return new Response(Bun.file(join(path, row.document)), {
      status: row.status ?? 200, headers: {'content-type': 'text/html; charset=utf-8'},
    });
  }});
  const page = await browser.newPage();
  page.setDefaultTimeout(4000);
  try {
    await page.goto(server.url.href);
    const started = performance.now();
    const errors = [];
    page.on('pageerror', error => errors.push(error.message));
    await page.evaluate(() => {
      self.commits = [];
      navigation.addEventListener('currententrychange', () => {
        if (commits.at(-1) !== location.pathname) commits.push(location.pathname);
      });
    });
    async function follow(link) {
      return page.evaluate(name => new Promise(resolve => {
        const finish = value => {
          clearTimeout(timeout);
          navigation.removeEventListener('navigateerror', error);
          navigation.removeEventListener('navigatesuccess', success);
          resolve(value);
        };
        const error = e => {
          if (e.error?.name !== 'AbortError') finish(e.error?.stack || e.error?.message || e.message);
        };
        const success = () => finish(location.pathname);
        const timeout = setTimeout(() => finish(location.pathname), 4000);
        navigation.addEventListener('navigatesuccess', success);
        navigation.addEventListener('navigateerror', error);
        document.querySelector(`[data-testid=${name}]`).click();
      }), link);
    }

    const first = await follow('open');

    if (shape === 'destination') {
      assert.equal(first, '/other', 'the first handler reaches the destination');
      assert.equal(await page.getByTestId('other').textContent(), 'Other');
      const second = await follow('next');

      assert.equal(second, '/later', 'the destination handler chooses the second route');
    } else {
      assert.equal(first, '/later', 'the filter body chooses the destination');
    }
    assert.equal(await page.getByTestId('later').textContent(), 'Later');
    assert.deepEqual(errors, []);
    assert.equal(await page.getByTestId('count').textContent(), shape === 'destination' ? '1' : '0');
    if (regions) {
      let commits = await page.evaluate(() => commits);
      if (commits[0] === '/') commits = commits.slice(1);
      assert.deepEqual(commits, shape === 'destination' ? ['/other', '/later'] : ['/later']);
      const {templates, continuation} = regions;
      const required = [continuation, templates.home, templates.item, templates.later];
      if (shape==='destination') required.push(templates.other);
      assert.deepEqual(transfers.toSorted(), required.toSorted(), 'one demand per missing template');
      console.info('TEMPLATE_HANDLER_WORK', JSON.stringify({shape, routes:count, requests:transfers.length, ms:performance.now()-started}));
    }
  } finally {
    await page.close();
    server.stop(true);
  }
}

const browser = await suiteBrowser('chromium');
try {
  for (const shape of ['filter', 'destination']) {
    for (const count of [4, 32]) {
      for (const development of [true, false])
        await check(browser, shape, count, development);
    }
    await assert.rejects(() => check(browser, shape, 4, false, true), error =>
      error.code === 'ERR_ASSERTION' && error.actual === '/items/one' && error.message.startsWith(shape === 'filter'
        ? 'the filter body chooses the destination' : 'the destination handler chooses the second route'));
    console.info('route handler seed refused:', shape);
  }
} finally {
  await browser.browser.close();
}
