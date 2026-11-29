import { assertBunVersion } from '../../../web/bun-pin.mjs';
import assert from 'node:assert/strict';
import { readFile, writeFile } from 'node:fs/promises';
import { join } from 'node:path';
import { call } from '../../../web/tests/browser.mjs';
import { assertPresented, checkPage } from '../../../web/tests/page.mjs';

assertBunVersion();

/** The native script (`tests/hashes/mod.rs`) as keys, by the tick at which each goes down or up: six drops, the crane moved between some. */
const SCRIPT = [
  [10, 'down', 'Space'], [10, 'up', 'Space'], [60, 'down', 'ArrowRight'], [70, 'up', 'ArrowRight'],
  [130, 'down', 'Space'], [130, 'up', 'Space'], [200, 'down', 'ArrowLeft'], [212, 'up', 'ArrowLeft'],
  [290, 'down', 'Space'], [290, 'up', 'Space'], [340, 'down', 'ArrowRight'], [346, 'up', 'ArrowRight'],
  [400, 'down', 'Space'], [400, 'up', 'Space'], [560, 'down', 'Space'], [560, 'up', 'Space'],
  [700, 'down', 'Space'], [700, 'up', 'Space'],
];
/** The pictures' ticks (`tests/pictures.rs`), the world's phase then, and the SHA-256 of the frame drawn: the same on every build. */
const PINS = [
  { tick: 60, phase: 'loading', digest: 'bf43c25d90197eb80923aacb25ef8624551af01172c7c9ef5a503577f11ee546' },
  { tick: 450, phase: 'loading', digest: '5d2cf836f844f02a9d3a6f419227ed0f1cc506f7462e086ff353cd6cde949b82' },
  { tick: 900, phase: 'won', digest: '5b7a4ab880050605fe3b79497e6e45b0e928678d15369c3641e1770e403e308d' },
];
/** The native straight run's hashes after ticks 450 and 900, from the pinned table (`tests/rollback.rs`, entries 12 and 14). */
const pinned = (await readFile(new URL('../tests/rollback.rs', import.meta.url), 'utf8')).match(/0x[0-9a-f]{16}/g);
const NATIVE = { 450: pinned[12].slice(2), 900: pinned[14].slice(2) };
/** At tick 900 the won stack rests on the pier: the first crate's sleeping orange fills this region of the canvas. */
const STACK = { box: { x: 462, y: 290, width: 36, height: 20 }, rgb: [147, 90, 48] };
const option = flag => (process.argv.includes(flag) ? process.argv[process.argv.indexOf(flag) + 1] : '');

/** Loads the held page, drives the script through the page's own keys, and reads the world and a frame at each pinned tick. */
async function drive(browser, origin, profile) {
  const page = await browser.newPage();
  try {
    await page.goto(`${origin}/index.html?held`);
    await page.evaluate(() => window.game);
    const found = [];
    let at = 0;
    const until = async tick => {
      if (tick > at) {
        const world = await call(page, 'advance', tick - at);
        at = tick;
        return world;
      }
    };
    for (const pin of PINS) {
      for (const [tick, edge, code] of SCRIPT.filter(([tick]) => tick >= at && tick < pin.tick)) {
        await until(tick);
        await page.evaluate(({ type, code }) => document.querySelector('canvas').dispatchEvent(new KeyboardEvent(type, { code })), { type: `key${edge}`, code });
        await call(page, 'barrier');
      }
      const world = await until(pin.tick), picture = await call(page, 'draw', 1);
      assert.equal(String(picture.report.tick), String(pin.tick), `${profile}: the picture is of tick ${pin.tick}`);
      if (option('--frames')) await writeFile(join(option('--frames'), `wharf-${profile}-${pin.tick}.png`), await page.locator('canvas').screenshot());
      found.push({ tick: pin.tick, phase: world.phase, hash: String(world.hash), digest: picture.digest });
      if (NATIVE[pin.tick]) assert.equal(String(world.hash), NATIVE[pin.tick], `${profile}: Wharf's page at tick ${pin.tick} differs from the native run`);
      if (pin.tick === 900) found.push(await assertPresented(page, picture, STACK, `${profile}: Wharf's won stack`));
    }
    const pictures = found.filter(f => f.digest).map(({ tick, phase, digest }) => ({ tick, phase, digest }));
    assert.deepEqual(pictures, PINS, `${profile}: Wharf's pictures differ from their pins: ${JSON.stringify(found)}`);
    return found;
  } finally {
    await page.close();
  }
}

await checkPage('wharf', { check: drive, summary: results => ({ results }) });
