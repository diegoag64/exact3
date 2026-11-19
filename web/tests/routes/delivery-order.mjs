import assert from 'node:assert/strict';
import {suiteBrowser} from '../../../tools/browser/launch.mjs';

export async function order(page, repeated) {
  return page.evaluate(async repeated => {
    for (const path of ['/a', '/b', '/c', '/d']) history.pushState(null, '', path);
    const keys = navigation.entries().slice(-5).map(entry => entry.key);
    const events = [];
    navigation.addEventListener('navigate', event => {
      events.push(['navigate', event.info]);
      if (repeated && event.info === 0) event.preventDefault();
    });
    navigation.addEventListener('currententrychange', event => {
      if (event.navigationType === 'traverse') events.push(['receipt', location.pathname]);
    });
    await Promise.all((repeated ? [3, 2, 3] : [3, 2, 1]).map((index, sequence) => {
      const {committed, finished} = navigation.traverseTo(keys[index], {info: sequence});
      finished.catch(() => {});
      return committed.then(
        () => events.push(['committed', sequence]),
        error => events.push(['rejected', sequence, error.name]),
      );
    }));
    await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
    return events;
  }, repeated);
}

export function deliveryOrderTests(test) {
  test('three queued browser traversals account for distinct and repeated targets', async () => {
    const browser = await suiteBrowser();
    const server = Bun.serve({hostname: '127.0.0.1', port: 0, fetch: () =>
      new Response('<!doctype html><title>Traversal order</title>', {headers: {'content-type': 'text/html'}})});
    try {
      const results = [];
      for (const repeated of [false, true]) {
        const page = await browser.newPage();
        try {
          await page.goto(server.url.href);
          results.push(await order(page, repeated));
        } finally { await page.close(); }
      }
      console.info('ROUTE_DELIVERY_ORDER ' + JSON.stringify(results));
      assert.deepEqual(results, [
        [['navigate', 0], ['receipt', '/c'], ['committed', 0], ['navigate', 1], ['receipt', '/b'],
          ['committed', 1], ['navigate', 2], ['receipt', '/a'], ['committed', 2]],
        [['navigate', 0], ['rejected', 0, 'AbortError'], ['rejected', 2, 'AbortError'],
          ['navigate', 1], ['receipt', '/b'], ['committed', 1]],
      ]);
    } finally {
      server.stop(true);
      await browser.close();
    }
  });
}
