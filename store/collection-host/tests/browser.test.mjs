import {expect, test} from 'bun:test';
import {mkdtemp, rm} from 'node:fs/promises';
import {tmpdir} from 'node:os';
import {join, resolve} from 'node:path';
import {fileURLToPath} from 'node:url';
import {brotliCompressSync, constants} from 'node:zlib';
import {suiteBrowser} from '../../../tools/browser/launch.mjs';
import {browserMissing} from '../../../tools/browser/agent-playwright.mjs';
import {ownerSuite} from '../../web-host/tests/owner-cases.mjs';

const root = fileURLToPath(new URL('../../..', import.meta.url));
const target = resolve(root, process.env.CARGO_TARGET_DIR ?? 'target');
const engines = ['chromium', 'firefox', 'webkit'];
const product = (profile, stem = 'exact_collection_host') => join(target, 'wasm32-unknown-unknown', profile, `${stem}.wasm`);
const worker = 'store/collection-host/collection-worker.mjs';
const fixture = 'store/collection-host/tests/worker-fixture.mjs';

function server() {
  let fetched = 0;
  const site = Bun.serve({hostname: '127.0.0.1', port: 0, fetch({url}) {
    const request = new URL(url), dev = request.pathname.startsWith('/dev/');
    const prefix = dev ? '/dev' : '', path = request.pathname.slice(prefix.length);
    const send = (body, type) => new Response(body, {headers: {'Content-Type': type, 'Cache-Control': 'no-store'}});
    const script = file => send(Bun.file(join(root, file)), 'text/javascript');
    const redirect = query => Response.redirect(new URL(`${prefix}/tests/collection-fixture?${query}`, url));
    switch (path) {
      case '/': return send('<!doctype html><title>Collection store</title>', 'text/html');
      case '/owner': return send('<!doctype html><title>Collection owner</title><script type="module" src="/tests/owner-page.mjs"></script>', 'text/html');
      case '/owner.mjs': return script('store/web-host/owner.mjs');
      case '/tests/owner-page.mjs': return script('store/web-host/tests/owner-page.mjs');
      case '/tests/source-cases.mjs': return script('store/collection-host/tests/source-cases.mjs');
      case '/worker.mjs': return send(`import '${prefix}/collection-host/collection-worker.mjs';`, 'text/javascript');
      case '/tests/flush-worker.mjs': return redirect('cut');
      case '/tests/memory-worker.mjs': return redirect('memory');
      case '/tests/failing-worker.mjs': return redirect(`fail&${request.searchParams}`);
      case '/tests/seed-worker.mjs': return redirect(request.searchParams.get('seed') === 'order' ? 'order' : 'memory');
      case '/tests/collection-fixture': return script(fixture);
      case '/collection-host/collection-worker.mjs': return script(worker);
      case '/collection-host/collection.wasm':
        fetched++;
        return send(Bun.file(product(dev ? 'debug' : 'web')), 'application/wasm');
      case '/web-host/file-layer.mjs': return script('store/web-host/file-layer.mjs');
      default: return new Response(null, {status: 404});
    }
  }});
  return {site, fetched: () => fetched};
}

async function withContext(engine, run) {
  if (engine === 'webkit') {
    const {webkit} = await import('playwright-core');
    const profile = await mkdtemp(join(tmpdir(), 'exact-collection-'));
    try {
      const context = await webkit.launchPersistentContext(profile, {headless: true});
      try { await run(context); } finally { await context.close(); }
    } finally { await rm(profile, {recursive: true, force: true}); }
  } else {
    const browser = await suiteBrowser(engine);
    try { await run(await browser.newContext()); } finally { await browser.close(); }
  }
}

async function refuse(run, words) {
  try { await run(); }
  catch (error) {
    if (!error.message.includes(words) || error.message.includes('hung waiting')) throw error;
    return words;
  }
  throw Error(`the seed passed without ${words}`);
}

async function sourceCase(context, origin, prefix, method, ...args) {
  const page = await context.newPage();
  try {
    await page.goto(origin);
    await page.evaluate(async ([prefix, method, args]) => {
      const cases = await import('/tests/source-cases.mjs');
      await cases[method](prefix, ...args);
    }, [prefix, method, args]);
  } catch (error) {
    throw Error(`${method} ${args[0]}: ${error.message}`);
  } finally { await page.close(); }
}

for (const engine of engines) {
  test(`${engine} collection grants and the unchanged owner over OPFS`, async () => {
    const missing = await browserMissing(engine);
    if (missing) throw Error(`${engine} is required: ${missing}`);
    const started = performance.now(), {site, fetched} = server(), results = {};
    try {
      await withContext(engine, async context => {
        for (const dev of [false, true]) {
          const prefix = dev ? '/dev' : '', build = dev ? 'development' : 'release';
          const origin = site.url.href, tag = `collection-${engine}-${build}`;
          const run = (method, name, ...args) => sourceCase(context, origin, prefix, method, `${tag}-${name}`, ...args);
          await run('isolated', 'isolated', false);
          await run('handover', 'handover', false, false);
          await run('handover', 'cut', false, true);
          const seeds = [
            await refuse(() => run('isolated', 'shared', true), 'a reply reached the wrong grant'),
            await refuse(() => run('handover', 'ack', true, true), 'acknowledgement hid the lost suffix'),
          ];
          const suite = ownerSuite({context, origin, dev, tag, fetched});
          const owner = {};
          for (const name of suite.names) {
            try { owner[name] = await suite.run(name); }
            catch (error) { throw Error(`owner ${engine} ${build} ${name}: ${error.message}`); }
          }
          results[build] = {seeds, ownerCases: Object.keys(owner), sourceCases: 3};
        }
      });
    } finally { site.stop(true); }
    console.log(`${engine} collection ${JSON.stringify(results)} ${Math.round(performance.now() - started)} ms`);
  }, 900000);
}

test('same-build store and collection publications report Brotli bytes', async () => {
  const brotli = async file => brotliCompressSync(Buffer.from(await Bun.file(file).arrayBuffer()), {params: {
    [constants.BROTLI_PARAM_QUALITY]: 11, [constants.BROTLI_PARAM_LGWIN]: 22,
  }}).byteLength;
  const total = async paths => (await Promise.all(paths.map(brotli))).reduce((sum, count) => sum + count, 0);
  const share = ['file-layer.mjs', 'owner.mjs'].map(file => join(root, 'store/web-host', file));
  const collection = await total([...share, join(root, worker), product('web')]);
  const store = await total([...share, ...['session.mjs', 'worker.mjs'].map(file => join(root, 'store/web-host', file)),
    product('web', 'exact_store_web_host')]);
  const lines = (await Bun.file(join(root, worker)).text()).trimEnd().split('\n').length;
  expect(lines).toBeLessThanOrEqual(320);
  console.log(`collection publication: store=${store} B combined=${collection} B additional=${collection - store} B; script=${lines} lines`);
});
