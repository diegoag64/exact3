import { assertBunVersion } from '../../../web/bun-pin.mjs';
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { versionFour } from './frame-v4.mjs';
import { call } from '../../../web/tests/browser.mjs';
import { assertPresented, checkPage } from '../../../web/tests/page.mjs';

assertBunVersion();

/** Ten seconds of keys, by the tick at which each goes down or up: walk, jump through the ledges, turn back. */
const SCRIPT = [
  [30, 'down', 'ArrowRight'], [65, 'up', 'ArrowRight'], [70, 'down', 'Space'], [74, 'up', 'Space'],
  [120, 'down', 'KeyD'], [150, 'down', 'Space'], [154, 'up', 'Space'], [200, 'up', 'KeyD'],
  [240, 'down', 'ArrowLeft'], [300, 'up', 'ArrowLeft'], [320, 'down', 'KeyW'], [324, 'up', 'KeyW'],
  [360, 'down', 'ArrowRight'], [380, 'down', 'ArrowUp'], [384, 'up', 'ArrowUp'], [450, 'up', 'ArrowRight'],
  [480, 'down', 'KeyA'], [540, 'up', 'KeyA'],
];
const TICKS = 600;
/** The world's hash after the script and the SHA-256 of the frame then drawn: the same on every build. */
const PINS = { hash: 'f963d54a4da39008', digest: '690821219c11fe2f9edbe9dd1893b81a470ceb2b126e2666dd48166d17df352d' };
const PREVIOUS = '0f35f70a7821b5a3f77247588083c4f755f3846cc213ecdb394d1544d3a92831';
/** The first room's left wall of grey brick, which the canvas shows only once a frame is presented: the page behind it is near black. */
const WALL = { box: { x: 92, y: 120, width: 32, height: 260 }, rgb: [72, 78, 94] };

/** Loads the held page, drives the script through the page's own key handling, and reads the world, a frame and the canvas at its end. */
async function drive(browser, origin, profile) {
  const page = await browser.newPage(), context = page.context();
  let recorded;
  await context.route('**/frame-proof', async route => {
    recorded = route.request().postDataBuffer();
    await route.fulfill({ status: 200, body: '' });
  });
  await context.route('**/worker.mjs', async route => {
    const response = await route.fetch();
    const capture = `const originalDigest = crypto.subtle.digest.bind(crypto.subtle);
crypto.subtle.digest = async (algorithm, data) => {
  if (algorithm === 'SHA-256') await fetch('/frame-proof', { method: 'POST', body: data });
  return originalDigest(algorithm, data);
};\n`;
    await route.fulfill({ response, body: capture + await response.text() });
  });
  try {
    await page.goto(`${origin}/index.html?held`);
    await page.evaluate(() => window.game);
    let at = 0;
    for (const [tick, edge, code] of SCRIPT) {
      if (tick > at) await call(page, 'advance', tick - at);
      at = tick;
      await page.evaluate(({ type, code }) => document.querySelector('canvas').dispatchEvent(new KeyboardEvent(type, { code })), { type: `key${edge}`, code });
      await call(page, 'barrier');
    }
    const world = await call(page, 'advance', TICKS - at), picture = await call(page, 'draw', 1);
    assert.equal(String(picture.report.tick), String(TICKS), `${profile}: the picture is of tick ${TICKS}`);
    const found = { hash: String(world.hash), digest: picture.digest, state: { phase: world.phase, bells: world.bells, hp: world.hp } };
    assert.deepEqual({ hash: found.hash, digest: found.digest }, PINS, `${profile}: Belfry after ten seconds of its script differs from its pins: ${JSON.stringify(found)}`);
    assert(recorded, 'the page must record its drawn frame');
    assert.equal(createHash('sha256').update(versionFour(recorded)).digest('hex'), PREVIOUS, 'the frame projected to version four retains its pin');
    found.presented = await assertPresented(page, picture, WALL, `${profile}: Belfry's first room`);
    return found;
  } finally {
    await page.close();
  }
}

await checkPage('belfry', { check: drive, summary: results => ({ results }) });
