// Runs the native recording through the page's device and reads every counted quad.
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { resolve } from 'node:path';
import { chromium as choose } from '../../../tools/browser/launch.mjs';
import { chromium } from 'playwright-core';

const fixture = process.env.COUNTED_FIXTURE;
assert(fixture, 'set COUNTED_FIXTURE to the recorded fixture directory');
const root = resolve('.');
const server = Bun.serve({ port: 0, fetch: async request => {
  const path = new URL(request.url).pathname;
  if (path === '/' || path === '/seeded/') return new Response('<canvas width="64" height="64"></canvas>', { headers: { 'content-type': 'text/html' } });
  if (/^\/(seeded\/)?(target|counted)\.frame$/.test(path)) return new Response(await readFile(`${fixture}${path}`));
  if (path === '/favicon.ico') return new Response(null, { status: 404 });
  assert(path.startsWith('/gpu/ring/') && !path.includes('..'));
  if (path.startsWith('/gpu/ring/shared/')) return new Response(await readFile(`${root}/gpu/web/shared/${path.slice('/gpu/ring/shared/'.length)}`), { headers: { 'content-type': 'text/javascript' } });
  return new Response(await readFile(`${root}${path}`), { headers: { 'content-type': 'text/javascript' } });
} });
async function readRecording(browser, directory) {
  const page = await browser.newPage();
  await page.goto(`http://localhost:${server.port}/${directory}`);
  const result = await page.evaluate(async () => {
    const { RingDevice } = await import('/gpu/ring/ring.mjs');
    const { decodeReplies } = await import('/gpu/ring/shared/replies.mjs');
    const adapter = await navigator.gpu.requestAdapter();
    if (!adapter) throw Error('no WebGPU adapter');
    const raw = await adapter.requestDevice();
    const device = new RingDevice(raw);
    await device.attach(0, document.querySelector('canvas'));
    let pixels;
    for (const [i, name] of ['target', 'counted'].entries()) {
      device.submit_bytes(BigInt(i + 1), new Uint8Array(await (await fetch(`./${name}.frame`)).arrayBuffer()));
      const watchdog = performance.now() + 60_000;
      do {
        await device.settled();
        for (const { body } of decodeReplies(device.poll())) {
          if (body.name === 'Refused' || body.name === 'Fault') throw Error(JSON.stringify(body));
          if (body.name === 'Readback') pixels = body.bytes;
        }
        if (performance.now() > watchdog) throw Error('device watchdog');
      } while (device.pending());
    }
    if (!pixels) throw Error('no readback');
    const colours = [20, 28, 36, 44].map(x => Array.from(pixels.slice((32 * 64 + x) * 4, (32 * 64 + x + 1) * 4)));
    raw.destroy();
    return { colours, fallback: adapter.info.isFallbackAdapter };
  });
  await page.close();
  return result;
}

function fourCountedQuads(result) {
  assert.deepEqual(result.colours, Array.from({ length: 4 }, () => [255, 0, 255, 255]));
}

let browser;
try {
  browser = await chromium.launch({ executablePath: choose().executable, headless: true, args: ['--enable-unsafe-webgpu'] });
  const ordinary = await readRecording(browser, '');
  fourCountedQuads(ordinary);
  const seeded = await readRecording(browser, 'seeded/');
  assert.throws(() => fourCountedQuads(seeded), { name: 'AssertionError', operator: 'deepStrictEqual' });
  console.log(JSON.stringify({ counted: 'pass', ...ordinary, refused: seeded.colours }));
} finally {
  await browser?.close();
  server.stop(true);
}
