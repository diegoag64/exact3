// The development transport and a delivery's constants meet on bytes and the canvas.
import assert from 'node:assert/strict';
import { cp, mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { serve } from '../../web/build.mjs';
import { call, frames } from '../../web/tests/browser.mjs';

/** Every meeting write, including delivery samples, stays in this copy. */
export async function copiedLooks(root) {
  const dir = join(root, 'looks');
  await cp('game/fixtures/plant-life/looks', dir, { recursive: true });
  const file = join(dir, 'picture.scene');
  return { dir, file, original: await readFile(file, 'utf8') };
}

/** Reads the tool transport without using either build's row reader. */
export function canonical(hex) {
  const bytes = Buffer.from(hex, 'hex');
  let at = 0;
  const u64 = () => { const n = bytes.readBigUInt64LE(at).toString(); at += 8; return n; };
  const u32 = () => { const n = bytes.readUInt32LE(at); at += 4; return n; };
  const description = u64();
  u64();
  const count = u32(), rows = [];
  for (let i = 0; i < count; i++) {
    const type = u64(), key = u64(), size = u32();
    const value = [...bytes.subarray(at, at + size)]; at += size;
    const spelling = u32(); at += spelling;
    rows.push([type, key, value]);
  }
  assert.equal(at, bytes.length, 'the look part holds only its rows');
  return { description, rows };
}

/** A screenshot's lit soil pixels, apart from the page's HUD. */
export async function picture(page) {
  const png = await page.locator('canvas').screenshot();
  const lit = await page.evaluate(async encoded => {
    const image = await createImageBitmap(new Blob([Uint8Array.from(atob(encoded), c => c.charCodeAt(0))], { type: 'image/png' }));
    const canvas = new OffscreenCanvas(image.width, image.height), context = canvas.getContext('2d');
    context.drawImage(image, 0, 0);
    return [...context.getImageData(620, 220, 60, 60).data];
  }, png.toString('base64'));
  return { png, lit };
}

/** Records the adapter selected by this page's worker, alongside its browser version. */
export async function observeRendering(page, browser, transform = text => text) {
  let adapter = 'not reported';
  page.on('console', message => {
    if (message.text().startsWith('tune-adapter ')) adapter = message.text().slice(13);
  });
  await page.route('**/worker.mjs', async route => {
    const response = await route.fetch(), text = await response.text();
    const at = /await (\w+)\.requestDevice\(([^)]*)\)/g;
    assert.equal([...text.matchAll(at)].length, 1, 'the worker exposes one adapter acquisition to the check');
    const body = text.replace(at, (_, name, args) => `await (console.log('tune-adapter ' + JSON.stringify({ vendor: ${name}.info.vendor, architecture: ${name}.info.architecture, device: ${name}.info.device, description: ${name}.info.description })), ${name}.requestDevice(${args}))`);
    await route.fulfill({ response, body: transform(body) });
  });
  return () => {
    assert.notEqual(adapter, 'not reported', 'the worker reports the adapter it used');
    return `Chromium ${browser.version()}, adapter ${adapter}`;
  };
}

/** Compares two pictures captured by this run, with its rendering configuration on refusal. */
export function sameCanvas(actual, expected, label, rendering) {
  assert(actual.equals(expected), `${label}; ${rendering()}`);
}

/** Builds saved values as constants and compares their canvas with the session's. */
export async function delivery(browser, source, text, part, expected, restore = true) {
  const previous = await readFile(source);
  await writeFile(source, text);
  const dist = await mkdtemp(join(tmpdir(), 'tune-delivery-'));
  let server;
  try {
    const child = Bun.spawn([process.execPath, 'game/web/build.mjs', '--game', 'plant-life', '--looks', join(source, '..'), '--toolchain', 'stable'], {
      env: { ...process.env, GAME_WEB_DIST: dist }, stdout: 'ignore', stderr: 'inherit',
    });
    assert.equal(await child.exited, 0, 'the saved look text builds as delivery constants');
    const constants = await readFile('game/target/exact_game_plant_life.look-constants.rs', 'utf8');
    const rows = [...constants.matchAll(/\((\d+), (\d+), &\[([^\]]*)\]\)/g)].map(([, type, key, value]) => [type, key, value.split(',').map(Number)]);
    assert.deepEqual(rows, canonical(part).rows, 'delivery constants and the session part contain identical canonical rows');
    for (const name of ['index.html', 'host.mjs', 'worker.mjs']) assert(!/tune\/page\.mjs|tuneFollowed|tune\/stream/.test(await readFile(join(dist, name), 'utf8')), 'a delivery carries no subscriber');
    server = serve(0, dist);
    const page = await browser.newPage({ viewport: { width: 1280, height: 800 } });
    const rendering = await observeRendering(page, browser);
    try {
      await page.goto(`http://127.0.0.1:${server.port}/index.html?held`);
      await page.evaluate(() => window.game);
      await call(page, 'draw', 1);
      await frames(page, 2);
      const found = await picture(page);
      sameCanvas(found.png, expected.png, 'delivery constants versus the session at the same values in this run', rendering);
    } finally { await page.close(); }
  } finally {
    server?.stop(true);
    if (restore) await writeFile(source, previous);
    await rm(dist, { recursive: true, force: true });
  }
}
