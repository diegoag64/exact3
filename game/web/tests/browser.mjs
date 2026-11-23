import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { readFile } from 'node:fs/promises';

export const seeds = ['encoder-token', 'queued-borrow', 'rest-wake', 'held-recovery', 'picture', 'clock-picture', 'input', 'rest', 'backlog', 'resize', 'loss', 'panic', 'save', 'encoder-module', 'encoder-pointer', 'arena-borrow', 'arena-copy', 'rate', 'suspended-advance', 'contact-capture', 'contact-blur', 'contact-suspend', 'atomic-resize', 'panic-message', 'one-session', 'rest-callback', 'wake', 'typed-refusal'];
const digest = bytes => createHash('sha256').update(bytes).digest('hex');
const median = values => [...values].sort((a, b) => a - b)[Math.floor(values.length / 2)];
const cleanRefusal = value => String(value)
  .split('\n')[0]
  .replace(/^(?:(?:page\.)?evaluate:\s*|Error:\s*)+/, '')
  .replace(/^poisoned session:\s*/, '');
export const call = (page, method, ...args) => page.evaluate(async ({ method, args }) => (await window.game)[method](...args), { method, args });
export const frames = (page, n) => page.evaluate(n => new Promise(resolve => {
  const next = () => --n ? requestAnimationFrame(next) : resolve(); requestAnimationFrame(next);
}), n);

export async function picture(page, draw, selector = 'canvas') {
  const png = await page.locator(selector).screenshot();
  const found = await page.evaluate(async encoded => {
    const image = await createImageBitmap(new Blob([Uint8Array.from(atob(encoded), c => c.charCodeAt(0))], { type: 'image/png' }));
    const canvas = new OffscreenCanvas(image.width, image.height), context = canvas.getContext('2d');
    context.drawImage(image, 0, 0);
    const bytes = context.getImageData(0, 0, image.width, image.height).data, counts = {};
    for (let i = 0; i < bytes.length; i += 4) {
      const key = [...bytes.slice(i, i + 4)].join(','); counts[key] = (counts[key] ?? 0) + 1;
    }
    return { counts, size: [image.width, image.height] };
  }, png.toString('base64'));
  assert.deepEqual(found.size, draw.report.pixels, 'view and screenshot dimensions');
  // Fixed before running: two percent of a colour's visible area, plus eight pixels.
  for (const row of draw.report.colours) {
    const tolerance = 0.02 * row.pixels + 8;
    assert(Math.abs((found.counts[row.rgba.join(',')] ?? 0) - row.pixels) <= tolerance,
      `picture/report colour ${row.rgba}: ${found.counts[row.rgba.join(',')] ?? 0} versus ${row.pixels}, tolerance ${tolerance}`);
  }
  return digest(png);
}

async function pageRefusal(browser, url, trigger, expected, label) {
  const page = await browser.newPage();
  try {
    await page.goto(url);
    let observedError = '', threw = false;
    try {
      if (trigger) {
        await page.evaluate(() => window.game);
        await trigger(page);
      } else {
        await page.evaluate(() => window.game);
      }
    } catch (error) {
      threw = true;
      observedError = cleanRefusal(error);
    }
    assert(threw, `${label}: expected refusal`);
    if (typeof expected === 'function') assert(expected(observedError), `${label}: ${observedError}`);
    else assert.equal(observedError, expected, label);
    await page.waitForFunction(() => !['Starting…', 'Ready'].includes(document.querySelector('#status').textContent));
    const status = cleanRefusal(await page.locator('#status').textContent());
    if (typeof expected === 'function') assert(expected(status), `${label} on page: ${status}`);
    else assert.equal(status, expected, `${label} on page`);
    assert.equal(status, observedError, `${label} matches between error and page`);
    return status;
  } finally { await page.close(); }
}

export async function acceptance(browser, origin, seed, profile = 'release', directory = 'game/web/dist') {
  const atlas = await pageRefusal(
    browser,
    `${origin}/check/index.html?held&panic=4294967295`,
    page => call(page, 'advance', 1),
    'an atlas of 2 by 3 pixels is 24 bytes, and 0 were given: pass four bytes a pixel',
    '2D refusal keeps its sentence',
  );
  const badArg = await pageRefusal(
    browser,
    `${origin}/check/index.html?held&raw-args=0,0,0,0,2,0,0,0,0,0,0,0,0`,
    null,
    'offset 4 does not hold a bool; fix: encode game arguments',
    'bad argument refusal keeps its sentence',
  );
  const drawRange = await pageRefusal(
    browser,
    `${origin}/check/index.html?held&wasm=probes.wasm&panic=100`,
    async page => { await call(page, 'advance', 1); await call(page, 'draw', 1); },
    '`probe` in pass `color` drew 99 from 0 with base vertex 0 of a geometry of 6 and 6 vertices: draw a range inside the geometry registered',
    'draw beyond geometry keeps its sentence',
  );
  const circleRadius = await pageRefusal(
    browser,
    `${origin}/check/index.html?held&wasm=probes.wasm&panic=101`,
    page => call(page, 'advance', 1),
    'Shape::Circle radius (-0.000000000000000000000000000001) must be positive',
    'float radius refusal keeps its sentence',
  );
  const receiptOverflow = profile === 'development'
    ? await pageRefusal(
        browser,
        `${origin}/check/index.html?held&wasm=probes.wasm&panic=102`,
        page => call(page, 'advance', 1),
        text => Buffer.byteLength(text) <= 1024 && text.endsWith('; message cut at 1,024 bytes; fix: see the console for the whole text'),
        'oversized development panic marks truncation with fix',
      )
    : await pageRefusal(
        browser,
        `${origin}/check/index.html?held&wasm=probes.wasm&panic=103`,
        async page => { await call(page, 'advance', 1); await call(page, 'draw', 1); },
        'E0002: refusal receipt exceeded 1,024 bytes; fix: see the console or reproduce in a development build',
        'oversized typed refusal reports distinct overflow code',
      );
  const checks = ['refusals', 'receipt-overflow'], failures = [], pages = [];
  const open = async (query = '', ratio = 1) => {
    const page = await browser.newPage({ viewport: { width: 800, height: 800 }, deviceScaleFactor: ratio });
    pages.push(page);
    await page.goto(`${origin}/check/index.html?held&${query}`);
    await page.evaluate(() => window.game);
    return page;
  };
  try {
    const production = await browser.newPage({ viewport: { width: 800, height: 800 }, deviceScaleFactor: 1 }); pages.push(production);
    await production.goto(`${origin}/index.html?held`); await production.evaluate(() => window.game);
    await call(production, 'advance', 60); await picture(production, await call(production, 'draw', 1));
    await production.screenshot({ path: `${directory}/drift.png` }); await production.close();
    let page = await open();
    await call(page, 'advance', 60);
    const draw = await call(page, 'draw', 1);
    const pin = (await readFile('game/web/fixture/tests/pin.txt', 'utf8')).trim();
    assert.equal(draw.hash, pin, 'native/wasm world hash');
    assert(draw.report.colours.length >= 5, 'report has the fixture colours');
    await picture(page, draw); checks.push('picture');
    assert.equal((await call(page, 'draw', 0.1)).report.phase, 0.1, `${profile} report preserves phase`);
    let loadEmpty = '';
    await assert.rejects(call(page, 'load', []), error => {
      loadEmpty = cleanRefusal(error);
      return loadEmpty === 'the bytes are not a save of this engine; fix: load a compatible save';
    });
    let saveVersion = '';
    await assert.rejects(call(page, 'load', [...Buffer.from('EXACT3GS'), 99, 0, 0, 0]), error => {
      saveVersion = cleanRefusal(error);
      return saveVersion === "the save's format is version 99; this build reads 5; fix: load a compatible save";
    });
    const pastBytes = await page.evaluate(async () => {
      const { encode } = await import('/wire.mjs');
      const { input } = await import('/schema.mjs');
      return [...encode({ at: 0n, player: 0, kind: { name: 'Pressed', 0: 'right' } }, input)];
    });
    let pastInput = '';
    await assert.rejects(call(page, 'rawInput', pastBytes), error => {
      pastInput = cleanRefusal(error);
      return pastInput === 'an input for tick 0 cannot be admitted at tick 60: stamp it with a tick that has not run';
    });

    const script = async page => {
      const results = [];
      for (const [ticks, phase, side] of [[1, 0.25, 544], [7, 0.5, 408], [52, 1, 544]]) {
        await page.locator('canvas').evaluate((c, side) => { c.style.width = `${side}px`; c.style.height = `${side}px`; }, side);
        await frames(page, 3); await call(page, 'barrier');
        await page.keyboard.press('Space'); await call(page, 'advance', ticks);
        const draw = await call(page, 'draw', phase);
        results.push([draw.digest, await picture(page, draw)]);
      }
      return results;
    };
    await page.close();
    const a = await open(), b = await open();
    await a.locator('canvas').focus(); await b.locator('canvas').focus();
    assert.deepEqual(await script(a), await script(b), 'held pictures repeat'); checks.push('repeat');
    await a.close(); await b.close();

    page = await open('rest'); await page.locator('canvas').focus();
    const before = await call(page, 'draw', 1), beforePicture = await picture(page, await call(page, 'draw', 1));
    await page.keyboard.down('ArrowRight'); await call(page, 'advance', 1);
    const pressed = await call(page, 'draw', 1);
    assert(pressed.state.x > before.state.x, 'key reaches next tick');
    assert.notEqual(await picture(page, pressed), beforePicture, 'key changes the picture');
    await page.keyboard.up('ArrowRight'); await call(page, 'advance', 1);
    assert.equal((await call(page, 'state')).x, pressed.state.x, 'release stops motion');
    await page.keyboard.down('ArrowRight'); await call(page, 'advance', 1);
    const held = await call(page, 'state');
    await page.locator('button').focus(); await call(page, 'advance', 1);
    assert.equal((await call(page, 'state')).x, held.x, 'blur releases every action');
    await page.locator('canvas').click({ position: { x: 123, y: 87 } }); await call(page, 'advance', 1);
    assert.deepEqual((await call(page, 'state')).pointer, [123 * 64, 87 * 64], 'pointer in view units');
    checks.push('input'); await page.close();

    // Zero submissions and polls at both retained sizes: an eightfold range.
    const rest = [];
    for (const bodies of [64, 512]) {
      const idle = await open(`rest&bodies=${bodies}`); await call(idle, 'draw', 1); await call(idle, 'clock', 'live');
      await frames(idle, 8); const before = await call(idle, 'stats');
      await frames(idle, 60); const after = await call(idle, 'stats');
      assert.equal(after.submits - before.submits, 0, 'rest submissions');
      assert.equal(after.polls - before.polls, 0, 'rest polls');
      assert.equal(after.callbacks - before.callbacks, 0, 'rest callbacks');
      await idle.locator('canvas').focus(); await idle.keyboard.press('ArrowRight'); await frames(idle, 8);
      assert((await call(idle, 'stats')).ticks > after.ticks, 'input wakes rest');
      rest.push({ bodies, submissions: 0, polls: 0, callbacks: 0 }); await idle.close();
    }
    checks.push('rest');

    checks.push('backlog'); // The separate browser check drives real visibility.

    const sizes = [];
    for (const ratio of [1, 2]) {
      const sized = await open('rest', ratio);
      await sized.locator('canvas').evaluate(c => { c.style.width = '408px'; c.style.height = '340px'; });
      await frames(sized, 3); await call(sized, 'barrier');
      const result = await call(sized, 'draw', 1);
      assert.deepEqual(result.report.pixels, [408 * ratio, 340 * ratio], 'resize and pixel ratio');
      await picture(sized, result); sizes.push(result.report.rectangles); await sized.close();
    }
    assert.deepEqual(sizes[1].map(r => r.map(Math.fround)), sizes[0].map(r => r.map(n => Math.fround(Math.fround(n) * 2))), 'report rectangles scale'); checks.push('resize');

    page = await open(); await call(page, 'advance', 60);
    const old = await call(page, 'draw', 1), oldPicture = await picture(page, old);
    await call(page, 'lose'); const recovered = await call(page, 'draw', 1);
    assert.deepEqual(recovered.report, old.report, 'loss restores report');
    assert.equal(await picture(page, recovered), oldPicture, 'loss restores pixels');
    await page.close();
    const liveLoss = await open('rest'), resting = await call(liveLoss, 'draw', 1);
    const restingPicture = await picture(liveLoss, resting);
    await call(liveLoss, 'clock', 'live'); await frames(liveLoss, 8); await call(liveLoss, 'lose'); await frames(liveLoss, 8);
    await call(liveLoss, 'clock', 'held');
    assert.equal(await picture(liveLoss, await call(liveLoss, 'draw', 1)), restingPicture, 'live loss restores pixels'); checks.push('loss');
    await liveLoss.close();

    const doomed = await open('panic=3'); let panicMessage;
    await doomed.evaluate(() => {
      window.panicNotifications = 0;
      new MutationObserver(() => window.panicNotifications++).observe(document.querySelector('#status'), { childList: true });
    });
    const panicPattern = profile === 'development' ? /fixture panic at tick 3/ : /E0001: game panicked/;
    await assert.rejects(call(doomed, 'advance', 3), error => { panicMessage = String(error); return panicPattern.test(panicMessage); });
    await frames(doomed, 3); await call(doomed, 'barrier');
    assert.equal(await doomed.evaluate(() => window.panicNotifications), 1, 'panic reported once');
    await assert.rejects(call(doomed, 'advance', 1), /poison/);
    assert.equal(await doomed.evaluate(() => window.panicNotifications), 1, 'later refusal does not repeat panic');
    assert.equal(await doomed.evaluate(() => 1 + 1), 2, 'page responsive after panic');
    if (panicPattern.test(panicMessage)) checks.push('panic');
    else failures.push({ check: 'panic', reason: 'wasm abort retains poison and stops once, but loses its delivery refusal', observed: panicMessage.split('\n')[0] });

    await doomed.close();
    page = await open(); await call(page, 'advance', 30); const save = await call(page, 'save');
    await call(page, 'advance', 30); const continuous = await call(page, 'state');
    await page.reload(); await page.evaluate(() => window.game); await call(page, 'load', save);
    await call(page, 'advance', 30);
    assert.equal((await call(page, 'state')).hash, continuous.hash, 'save across reload'); checks.push('save');

    const cpu = await call(page, 'measure'), firstFrames = [];
    await page.close();
    if (!seed && profile === 'release') for (let i = 0; i < 30; i++) {
      const timed = await open(); firstFrames.push(await timed.evaluate(async () => (await window.game).firstFrame)); await timed.close();
    }
    return {
      checks,
      failures,
      refusals: { loadEmpty, saveVersion, badArg, pastInput, drawRange, atlas, circleRadius },
      receiptOverflow,
      rest,
      cpu: { ...cpu, median: median(cpu.blocks) },
      firstFrameMs: { samples: firstFrames.length, median: median(firstFrames), boundary: 'navigation to worker ready after first frame submission' },
      inputToPresented: 'not measured',
    };
  } finally { await Promise.all(pages.filter(p => !p.isClosed()).map(p => p.close())); }
}
