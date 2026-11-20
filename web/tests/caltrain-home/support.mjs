import { join } from 'node:path';
import { brotliCompressSync, constants } from 'node:zlib';

const files = new Map([
  ['/', ['index.html', 'text/html']],
  ['/stations', ['stations/index.html', 'text/html']],
  ['/stations/', ['stations/index.html', 'text/html']],
  ['/detail', ['detail/index.html', 'text/html']],
  ['/middle', ['middle/index.html', 'text/html']],
  ['/404.html', ['404.html', 'text/html']],
  ['/assets/caltrain.png', ['assets/caltrain.png', 'image/png']],
]);

export function serve(publication, compress = false) {
  const cache = new Map();
  return Bun.serve({
    hostname: '127.0.0.1',
    port: 0,
    async fetch(request) {
      const path = new URL(request.url).pathname;
      const [file, mime] = files.get(path) ?? (
        /^\/regions\/[0-9a-f]{64}\.js$/.test(path) ? [path.slice(1), 'application/javascript'] : []
      );
      if (!file) return new Response(null, {status: 404});
      const asset = Bun.file(join(publication, file));
      if (!await asset.exists()) return new Response(null, {status: 404});
      const headers = {'content-type': mime, 'cache-control': 'no-store'};
      if (!compress) return new Response(asset, {headers});
      if (!cache.has(file)) {
        const bytes = brotliCompressSync(await asset.bytes(), {
          params: {[constants.BROTLI_PARAM_QUALITY]: 11, [constants.BROTLI_PARAM_LGWIN]: 22},
        });
        cache.set(file, bytes);
      }
      return new Response(cache.get(file), {headers: {...headers, 'content-encoding': 'br'}});
    },
  });
}

export function leaves(page, id) {
  return page.getByTestId(id).evaluate(node => {
    const walker = document.createTreeWalker(node, NodeFilter.SHOW_TEXT);
    const texts = [];
    while (walker.nextNode()) {
      const text = walker.currentNode.nodeValue;
      if (text.trim()) texts.push(text);
    }
    return texts;
  });
}

export async function interceptPublication(page, url, anchor, replacement) {
  await page.route(url, async route => {
    const response = await route.fetch();
    const html = await response.text();
    const pieces = html.split(anchor);
    if (pieces.length !== 2) throw Error('Expected exactly one seed anchor: ' + anchor);
    await route.fulfill({response, body: pieces.join(replacement)});
  });
}
