import { afterAll, beforeAll, expect, test } from 'bun:test';
import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { chromium, firefox } from 'playwright-core';

const suites = { chromium, firefox };
let directory, server;
const published = new Set();

beforeAll(() => {
  directory = mkdtempSync(join(tmpdir(), 'exact-mode-pins-'));
  server = Bun.serve({
    hostname: '127.0.0.1', port: 0,
    fetch(request) {
      const path = new URL(request.url).pathname;
      const fixture = request.headers.get('x-mode-fixture') ?? '';
      return new Response(Bun.file(join(directory, fixture, path.endsWith('/') ? path + 'index.html' : path)), {
        headers: { 'cache-control': 'no-store' },
      });
    },
  });
});

afterAll(() => {
  server?.stop(true);
  if (directory) rmSync(directory, { recursive: true, force: true });
});

async function publish(filter) {
  if (published.has(filter)) return;
  const cargo = Bun.spawn(['cargo', 'test', '-p', 'exact-static-web', '--test', 'mode_pins', filter, '--', '--ignored'], {
    env: { ...process.env, CARGO_INCREMENTAL: '0', CARGO_BUILD_JOBS: '16', EXACT_MODE_PINS_OUT: directory },
    stdout: 'inherit', stderr: 'inherit',
  });
  expect(await cargo.exited).toBe(0);
  published.add(filter);
}

async function inBrowsers(run) {
  const failures = [];
  for (const [name, engine] of Object.entries(suites)) {
    const browser = await engine.launch(name === 'chromium' ? { channel: 'chromium' } : {});
    try {
      await run(browser, name);
    } catch (error) {
      failures.push(name + ': ' + error.stack);
    } finally {
      await browser.close();
    }
  }
  expect(failures).toEqual([]);
}

test('the inherited colour crosses a scheme boundary before and after activation', async () => {
  await publish('scheme_boundary_publications');
  await inBrowsers(async (browser, name) => {
    const readings = [];
    for (const development of [false, true]) {
      for (const javaScriptEnabled of [false, true]) {
        const page = await browser.newPage({ javaScriptEnabled });
        try {
          const errors = [];
          page.on('pageerror', error => errors.push(error.message));
          await page.goto(new URL(`scheme-${development}/`, server.url).href);
          const colors = await page.locator('[data-testid]').evaluateAll(nodes => nodes.map(n => getComputedStyle(n).color));
          readings.push({ development, javaScriptEnabled, colors, errors });
          if (development && javaScriptEnabled) {
            const seed = await page.locator('[data-testid=inherited]').evaluate(node => {
              const was = node.parentElement.style.removeProperty('color');
              return { was, color: getComputedStyle(node).color };
            });
            expect(seed.was).toContain('var(--exact-mode-c');
            expect(seed.color).toBe('rgb(17, 17, 17)');
            expect(() => expect(seed.color).toBe(colors[0])).toThrow();
          }
        } finally {
          await page.close();
        }
      }
    }
    console.log(name, JSON.stringify(readings));
    for (const row of readings) {
      expect(row.errors).toEqual([]);
      expect(row.colors).toEqual(['rgb(238, 238, 238)', 'rgb(238, 238, 238)']);
    }
    const expected = await Bun.file(join(directory, 'live-scheme.json')).json();
    for (const development of [false, true]) {
      const page = await browser.newPage();
      try {
        await page.goto(new URL(`live-scheme-${development}/`, server.url).href);
        for (const [step, want] of expected.entries()) {
          const colors = await page.evaluate(() => ['inherited', 'late', 'fixed'].map(id => {
            const node = document.querySelector('[data-testid="' + id + '"]');
            if (!node) return null;
            return '#' + getComputedStyle(node).color.match(/\d+/g).slice(0, 3).map(value => Number(value).toString(16).padStart(2, '0')).join('');
          }));
          console.log(name, 'live scheme', development, step, JSON.stringify(colors));
          expect(colors).toEqual(want);
          if (step < 2) await page.locator('[data-testid=flip]').click();
        }
      } finally {
        await page.close();
      }
    }
  });
}, 120000);

function assertWork(reading, writes, gap) {
  expect(reading).toMatchObject({ writes, gap, scans: 0, prepared: 0, serialized: 0, other: 0 });
}

function measureModeTurns({ boundaryId, commands, seeded }) {
  const node = id => document.querySelector('[data-testid="' + id + '"]');
  const boundary = node(boundaryId);
  const children = Object.getOwnPropertyDescriptor(Element.prototype, 'children');
  const set = Element.prototype.setAttribute;
  const store = Map.prototype.set, lookup = Map.prototype.get;
  const stringify = JSON.stringify;
  const retained = row => row?.attrs?.['data-testid']?.startsWith?.('retained-');
  let count;
  Object.defineProperty(Element.prototype, 'children', { ...children, get() {
    if (count && boundary.contains(this)) count.scans++;
    return children.get.call(this);
  } });
  Element.prototype.setAttribute = function (key, value) {
    if (count && key === 'data-exact-mode') count.writes++;
    else if (count && boundary.contains(this)) count.other++;
    return set.call(this, key, value);
  };
  Map.prototype.get = function (key) {
    const entry = lookup.call(this, key);
    if (count && retained(entry?.value)) count.prepared++;
    return entry;
  };
  Map.prototype.set = function (key, entry) {
    if (count && retained(entry?.value)) count.prepared++;
    return store.call(this, key, entry);
  };
  JSON.stringify = function (value, replacer, space) {
    if (!count || Array.isArray(replacer)) return stringify(value, replacer, space);
    return stringify(value, function (key, item) {
      if (retained(item)) count.serialized++;
      return replacer ? replacer.call(this, key, item) : item;
    }, space);
  };
  function turn(id, seed = false) {
    count = { writes: 0, scans: 0, prepared: 0, serialized: 0, other: 0 };
    const start = performance.now();
    if (seed) node(id).addEventListener('click', () => boundary.children.length, { once: true });
    node(id).click();
    const { rowGap: gap, color } = getComputedStyle(boundary);
    const result = { ...count, gap, color, ms: performance.now() - start };
    count = null;
    return result;
  }
  try {
    const readings = commands.map(id => turn(id));
    if (seeded) readings.push(turn(seeded, true));
    return readings;
  } finally {
    Object.defineProperty(Element.prototype, 'children', children);
    Element.prototype.setAttribute = set;
    Map.prototype.set = store;
    Map.prototype.get = lookup;
    JSON.stringify = stringify;
  }
}

test('a pin turn writes only its changed boundaries at both retained sizes', async () => {
  await publish('changing_mode_count_fixtures_publish');
  await inBrowsers(async (browser, name) => {
    const failures = [];
    const page = await browser.newPage();
    const cold = await browser.newPage({ javaScriptEnabled: false });
    for (const placement of ['alone', 'ink', 'nested', 'keyed', 'scroller', 'routed']) {
      for (const size of [8, 512]) {
        for (const development of [false, true]) {
          const label = `${placement}-${size}-${development}`;
          const errors = [];
          const onError = error => errors.push(error.message);
          page.on('pageerror', onError);
          try {
            await page.setExtraHTTPHeaders({ 'x-mode-fixture': label });
            await page.goto(server.url.href, { timeout: 6000 });
            if (placement === 'routed') {
              await page.locator('[data-testid=show-other]').click({ timeout: 6000 });
              await page.locator('[data-testid=show-home]').click({ timeout: 6000 });
              expect(await page.locator('[data-testid=other]').evaluate(node => !!node.closest('[inert]'))).toBe(true);
            }
            const boundarySize = await page.locator('[data-testid=boundary]').evaluate(node => 1 + node.querySelectorAll('*').length);
            expect(boundarySize).toBe(size);
            const coldStates = size === 8 && ['nested', 'keyed', 'routed'].includes(placement);
            const readColor = p => p.getByTestId('boundary').evaluate(node => getComputedStyle(node).color);
            const rebuilt = [];
            if (coldStates) for (const suffix of ['', '-on']) {
              await cold.setExtraHTTPHeaders({ 'x-mode-fixture': label + suffix });
              await cold.goto(server.url.href, { timeout: 6000 });
              rebuilt.push(await readColor(cold));
            }
            const before = await readColor(page);
            const readings = await page.evaluate(measureModeTurns, {
              boundaryId: 'boundary', commands: ['flip', 'idle', 'flip'], seeded: 'flip',
            });
            console.log(name, label, JSON.stringify(readings));
            expect(errors).toEqual([]);
            const writes = placement === 'nested' ? 2 : 1;
            assertWork(readings[0], writes, '8px');
            assertWork(readings[1], 0, '8px');
            assertWork(readings[2], writes, '4px');
            if (placement !== 'alone') {
              const on = placement === 'nested' ? 'rgb(187, 204, 221)' : 'rgb(170, 187, 204)';
              const off = 'rgb(17, 34, 51)';
              const want = [off, on, on, off];
              expect([before, ...readings.slice(0, 3).map(row => row.color)]).toEqual(want);
              if (coldStates) expect(rebuilt).toEqual([off, on]);
              await page.getByTestId('boundary').evaluate(node => node.removeAttribute('data-exact-ink'));
              const seed = await readColor(page);
              expect(seed).toBe(placement === 'nested' ? 'rgb(170, 187, 204)' : off);
              expect(() => expect(seed).toBe(on)).toThrow();
              console.log(name, label, 'colour seed', JSON.stringify({ before, rebuilt, seed }));
            }
            expect(readings[3]).toMatchObject({ writes, scans: 1, gap: '8px' });
            expect(() => assertWork(readings[3], writes, '8px')).toThrow();
          } catch (error) {
            failures.push(label + ': ' + error.stack);
          } finally {
            page.off('pageerror', onError);
          }
        }
      }
    }
    await page.close();
    await cold.close();
    expect(failures).toEqual([]);
  });
}, 120000);

test('the mode fixture and its nested readers match the engine through cold and live turns', async () => {
  await publish('changing_modes_publish_engine_readings');
  await inBrowsers(async (browser, name) => {
    const page = await browser.newPage();
    const cold = await browser.newPage({ javaScriptEnabled: false });
    const values = async (page, expected, why) => page.evaluate(({ ids, why }) =>
      Object.fromEntries(ids.map(id => {
        const node = document.querySelector('[data-testid="' + id + '"]');
        const host = node?.closest('body').sessionHost;
        return [id, node ? { value: getComputedStyle(node).rowGap, selection: why ? host.styleTrace(id, 'row_gap')[0].selection : null } : null];
      })), { ids: Object.keys(expected), why });
    for (const fixture of ['full', 'nested']) {
      for (const development of [false, true]) {
        for (const initial of [false, true]) {
          const label = `${fixture}-${initial}`;
          const expected = await Bun.file(join(directory, label + '.json')).json();
          const why = development && fixture === 'full';
          const errors = [];
          const onError = error => errors.push(error.message);
          page.on('pageerror', onError);
          try {
            await page.goto(new URL(label + '-' + development + '/', server.url).href, { timeout: 6000 });
            for (const [step, rows] of expected.entries()) {
              const coldInitial = step === 1 ? !initial : initial;
              await cold.goto(new URL(`${fixture}-${coldInitial}-${development}/`, server.url).href, { timeout: 6000 });
              const want = Object.fromEntries(Object.entries(rows).map(([id, reading]) => [id, reading && { ...reading, selection: why ? reading.selection : null }]));
              const presentation = await values(page, rows, why);
              console.log(name, label, development, step, JSON.stringify(presentation));
              expect(presentation).toEqual(want);
              expect(await values(cold, rows, false)).toEqual(Object.fromEntries(Object.entries(want).map(([id, reading]) => [id, reading && { ...reading, selection: null }])));
              if (step < 2) await page.locator('[data-testid=flip]').click({ timeout: 6000 });
            }
            if (fixture === 'nested') expect(await page.locator('[data-testid=authored]').textContent()).toBe('const stamp=JSON.stringify(prepared);');
            if (why) {
              const accepted = expected[2].mode;
              await page.locator('[data-testid=mode]').evaluate((node, good) => {
                node.style.rowGap = good;
                node.dataset.exactMode = good === '4px' ? 'density=roomy' : 'density=compact';
              }, accepted.value);
              const seeded = (await values(page, expected[2], true)).mode;
              expect(seeded.value).toBe(accepted.value);
              expect(seeded.selection.winner).toBe(1 - accepted.selection.winner);
              expect(() => expect(seeded).toEqual(accepted)).toThrow();
            }
            expect(errors).toEqual([]);
          } finally {
            page.off('pageerror', onError);
          }
        }
      }
    }
    await page.close();
    await cold.close();
    for (const dev of [false, true]) {
      const page = await browser.newPage();
      try {
        await page.goto(new URL(`refused-${dev}/`, server.url).href, { timeout: 6000 });
        const refused = await page.evaluate(() => {
          const read = () => {
            const host = document.body.sessionHost;
            const boundary = document.querySelector('[data-testid=boundary]');
            return { tuple: boundary.dataset.exactMode, gap: getComputedStyle(boundary).rowGap, color: getComputedStyle(boundary).color, at: host?.frame().at.applied ?? null };
          };
          const before = read();
          document.querySelector('[data-testid=refuse]').click({ timeout: 6000 });
          const after = read();
          const verdict = document.body.sessionHost?.frame().verdict;
          addEventListener('unload', () => {});
          addEventListener('pagehide', event => {
            const before = read();
            document.querySelector('[data-testid=flip]').click({ timeout: 6000 });
            sessionStorage.setItem('aborted-pin', JSON.stringify({ before, after: read(), persisted: event.persisted, verdict: document.body.sessionHost?.frame().verdict }));
          }, { once: true });
          return { before, after, verdict };
        });
        expect(refused.before.gap).toBe('4px');
        expect(refused.before.color).toBe('rgb(17, 34, 51)');
        expect(refused.after).toEqual(refused.before);
        if (dev) expect(refused.verdict).toBe('CommitRefused');
        await page.locator('[data-testid=flip]').click({ timeout: 6000 });
        await page.goto(new URL('full-false-false/', server.url).href, { timeout: 6000 });
        const aborted = await page.evaluate(() => JSON.parse(sessionStorage.getItem('aborted-pin')));
        expect(aborted.persisted).toBe(false);
        expect(aborted.before.gap).toBe('8px');
        expect(aborted.before.color).toBe('rgb(170, 187, 204)');
        expect(aborted.after).toEqual(aborted.before);
        if (dev) expect(aborted.verdict).toBe('OwnerGone');
        console.log(name, dev, 'pin refusal and page retirement', JSON.stringify({ refused, aborted }));
      } finally {
        await page.close();
      }
    }
  });

  const { brotliCompressSync, constants } = await import('node:zlib');
  const score = source => [
    Buffer.byteLength(source),
    brotliCompressSync(source, { params: { [constants.BROTLI_PARAM_QUALITY]: 11, [constants.BROTLI_PARAM_LGWIN]: 22 } }).length,
  ];
  const scripts = html => Array.from(html.matchAll(/<script\b[^>]*>([\s\S]*?)<\/script>/g), parts => parts[1]).join('');
  for (const dev of [false, true]) {
    const original = await Bun.file(join(directory, `full-false-${dev}`, 'index.html')).text();
    console.log('original fixture script', dev, JSON.stringify(score(scripts(original))));
    const read = dynamic => Bun.file(join(directory, `bytes-${dynamic}-${dev}`, 'index.html')).text();
    const literal = score(scripts(await read(false)));
    const dynamic = await read(true);
    const script = score(scripts(dynamic));
    const css = score(Array.from(dynamic.matchAll(/\[data-exact-mode[^{}]+\{--exact-mode-\d+:[^}]+\}/g), match => match[0]).join(''));
    console.log('mode bytes', JSON.stringify({ dev, literal, script, css, delta: script[1] - literal[1] }));
    expect(css[0]).toBeGreaterThan(0);
    if (!dev) expect(script[1] - literal[1]).toBeLessThanOrEqual(80);
  }
}, 120000);

test('scheme boundaries preserve the pressable reset and the native cascade', async () => {
  await publish('pressable_boundary_publications');
  const expected = await Bun.file(join(directory, 'pressable.json')).json();
  await inBrowsers(async (browser, name) => {
    const failures = [];
    for (const dev of [false, true]) {
      const url = new URL(`pressable-${dev}/`, server.url).href;
      const cold = await browser.newPage({ javaScriptEnabled: false });
      const page = await browser.newPage();
      try {
        const errors = [];
        page.on('pageerror', error => errors.push(error.message));
        await cold.goto(url);
        await page.goto(url);
        await page.getByTestId('flip').click();
        expect(await page.getByRole('checkbox').isChecked()).toBe(true);
        for (const [id, engine] of expected) {
          const reading = node => '#' + getComputedStyle(node).color.match(/\d+/g).slice(0, 3)
            .map(value => Number(value).toString(16).padStart(2, '0')).join('');
          const before = await cold.getByTestId(id).evaluate(reading);
          const after = await page.getByTestId(id).evaluate(reading);
          // Native elements keep the browser cascade when the engine sets no local row.
          const want = ['literal', 'themed', 'disabled'].includes(id) ? engine : before;
          console.log(name, dev, id, JSON.stringify({ engine, before, after, want }));
          if (before !== want || after !== want) failures.push({ dev, id, before, after, want });
          if (id === 'literal') {
            await page.getByTestId(id).evaluate(node => node.style.color = 'var(--c,revert)');
            const seeded = await page.getByTestId(id).evaluate(reading);
            expect(seeded).not.toBe(want);
            expect(() => expect(seeded).toBe(want)).toThrow();
          }
        }
        expect(errors).toEqual([]);
      } finally {
        await page.close();
        await cold.close();
      }
    }
    expect(failures).toEqual([]);
  });
}, 120000);

test('a pin re-reads inherited ink through cold and live states', async () => {
  await publish('pinned_ink_publications');
  await inBrowsers(async (browser, name) => {
    const failures = [];
    for (const dev of [false, true]) {
      for (const starting of ['off', 'on', 'literal']) {
        const want = await Bun.file(join(directory, `pin-ink-${starting}.json`)).json();
        const url = state => new URL(`pin-ink-${state}-${dev}/`, server.url).href;
        const cold = await browser.newPage({ javaScriptEnabled: false });
        const page = await browser.newPage();
        try {
          const errors = [];
          page.on('pageerror', error => errors.push(error.message));
          const read = on => on.evaluate(() => ['ink', 'literal-parent', 'own'].map(id =>
            '#' + getComputedStyle(document.querySelector(`[data-testid="${id}"]`)).color
              .match(/\d+/g).slice(0, 3).map(n => Number(n).toString(16).padStart(2, '0')).join('')));
          await page.goto(url(starting));
          expect(await page.getByTestId('own').textContent()).toBe('--exact-mode-c-1:initial;');
          for (const [step, expected] of want.entries()) {
            await cold.goto(url(step === 0 ? starting : starting === 'on' ? 'off' : 'on'));
            const before = await read(cold), after = await read(page);
            console.log(name, dev, starting, step, JSON.stringify({ expected, before, after }));
            if (JSON.stringify(before) !== JSON.stringify(expected) || JSON.stringify(after) !== JSON.stringify(expected)) {
              failures.push({ dev, starting, step, expected, before, after });
            }
            if (step === 0 && starting !== 'literal') await page.getByTestId('flip').click();
          }
          if (starting === 'off' && !failures.length) {
            await page.getByTestId('ink').evaluate(node => {
              node.style.removeProperty('color');
              node.removeAttribute('data-exact-ink');
            });
            const seeded = await read(page);
            expect(seeded[0]).toBe(want[0][0]);
            expect(() => expect(seeded).toEqual(want[1])).toThrow();
          }
          expect(errors).toEqual([]);
        } finally {
          await page.close();
          await cold.close();
        }
      }
    }
    expect(failures).toEqual([]);
  });
}, 120000);

test('mounted fragments read only their own themed colour', async () => {
  await publish('fragment_ink_publications');
  await inBrowsers(async (browser, name) => {
    const failures = [];
    for (const dev of [false, true]) {
      const page = await browser.newPage();
      try {
        const errors = [];
        page.on('pageerror', error => errors.push(error.message));
        const files = await Promise.all(['a', 'b', 'b-off', 'b-large'].map(app =>
          Bun.file(join(directory, `fragment-ink-${app}-${dev}`, 'index.html')).text()));
        await page.goto(new URL(`fragment-ink-host-${dev}/`, server.url).href);
        const add = (root, html) => page.locator(root).evaluate((node, html) => { node.innerHTML = html; }, html);
        const activate = root => page.locator(`${root} > script`).evaluateAll(scripts => {
          if (!scripts.length) throw Error('Missing fragment activation');
          for (const old of scripts) {
            const script = document.createElement('script');
            for (const attr of old.attributes) script.setAttribute(attr.name, attr.value);
            script.textContent = old.textContent;
            old.replaceWith(script);
          }
        });
        const read = ids => page.evaluate(ids => ids.map(id =>
          '#' + getComputedStyle(document.querySelector(`[data-testid="${id}"]`)).color
            .match(/\d+/g).slice(0, 3).map(n => Number(n).toString(16).padStart(2, '0')).join('')), ids);
        const aIds = ['host-themed', 'a-bare', 'a-themed'];
        await add('#slice-a', files[0]);
        const aCold = await read(aIds);
        await activate('#slice-a');
        const aLive = await read(aIds);
        const ids = [...aIds, 'b-bare', 'b-themed', 'b-pin'];
        await add('#slice-b', files[1]);
        const bCold = await read(ids);
        await activate('#slice-b');
        const bLive = await read(ids);
        const wanted = ['#dddddd', '#232323', '#aabbcc', '#334455', '#ccddee', '#228844'];
        const measure = seeded => page.evaluate(measureModeTurns, {
          boundaryId: 'b-pin', commands: ['b-flip'], seeded: seeded ? 'b-flip' : null,
        });
        const size = () => page.getByTestId('b-pin').evaluate(node => 1 + node.querySelectorAll('*').length);
        expect(await size()).toBe(8);
        const [small] = await measure(false);
        assertWork(small, 1, '4px');
        const changed = await read(ids);
        const rows = { aCold, aLive, bCold, bLive, changed, errors };
        console.log(name, dev, 'fragment ink', JSON.stringify(rows));
        const expected = {
          aCold: wanted.slice(0, 3), aLive: wanted.slice(0, 3),
          bCold: wanted, bLive: wanted, changed: [...wanted.slice(0, 4), '#556677', '#556677'], errors: [],
        };
        try {
          expect(rows).toEqual(expected);
        } catch (error) {
          failures.push({ dev, message: error.message });
        }
        if (!failures.length) {
          await page.getByTestId('b-flip').click();
          const copyToken = (sheet, copy) => {
            const rules = [...sheet.sheet.cssRules[0].cssRules].filter(rule =>
              rule.style?.getPropertyValue('--exact-mode-slice-a--0'));
            for (const { style } of rules) {
              if (copy) style.setProperty('--exact-mode-slice-b--0', style.getPropertyValue('--exact-mode-slice-a--0'));
              else style.removeProperty('--exact-mode-slice-b--0');
            }
            return rules.length;
          };
          const outerSheet = page.locator('#slice-a > style');
          expect(await outerSheet.evaluate(copyToken, true)).toBe(2);
          const competing = await read(ids);
          expect(competing.at(-1)).toBe('#cc2244');
          expect(() => expect(competing).toEqual(expected.bLive)).toThrow();
          expect(await outerSheet.evaluate(copyToken, false)).toBe(2);

          await page.locator('#slice-b > style').evaluate(sheet => sheet.remove());
          const missing = await read(ids);
          expect(missing.at(-1)).toBe('#334455');
          expect(() => expect(missing).toEqual(expected.bLive)).toThrow();
          console.log(name, dev, 'fragment seeds', JSON.stringify({ competing, missing }));
          await add('#slice-b', files[2]);
          expect(await read(ids)).toEqual(expected.changed);
          await add('#slice-b', files[3]);
          expect(await read(ids)).toEqual(expected.bCold);
          await activate('#slice-b');
          expect(await read(ids)).toEqual(expected.bLive);
          expect(await size()).toBe(512);
          const [large, excess] = await measure(true);
          assertWork(large, 1, '4px');
          expect(large.color).toBe('rgb(85, 102, 119)');
          expect(excess).toMatchObject({ writes: 1, scans: 1, color: 'rgb(34, 136, 68)' });
          expect(() => assertWork(excess, 1, '4px')).toThrow();
          console.log(name, dev, 'fragment work', JSON.stringify({ small, large, excess }));

        }
      } finally {
        await page.close();
      }
    }
    expect(failures).toEqual([]);
  });
}, 120000);

test('scheme re-reads and host colours survive changing pins', async () => {
  await publish('pin_cascade_publications');
  await inBrowsers(async (browser, name) => {
    const failures = [];
    const cold = await browser.newPage({ javaScriptEnabled: false });
    const page = await browser.newPage();
    for (const kind of ['pin', 'vary', 'scheme']) for (const dev of [false, true]) {
      const errors = [];
      const onError = error => errors.push(error.message);
      page.on('pageerror', onError);
      try {
        await page.mouse.move(0, 0);
        const url = new URL(`cascade-${kind}-${dev}/`, server.url).href;
        const ids = ['bare', 'below', 'both', 'link', 'select', 'direct', 'under-pin', 'under-scheme'];
        const css = '#bare-owner{color:navy;--c:red} #pin:hover{color:red} #wrapper:hover{color:red!important} @media(min-width:1400px){#pin{color:red}}';
        const load = async (p, address) => {
          await p.goto(address, { timeout: 6000 });
          await p.evaluate(css => {
            const style = document.createElement('style');
            style.textContent = css;
            document.head.append(style);
          }, css);
        };
        await load(cold, url);
        await load(page, url);
        const read = p => p.evaluate(ids => ids.map(id =>
          getComputedStyle(document.querySelector(`[data-testid="${id}"]`)).color), ids);
        const dark = 'rgb(170, 187, 204)', light = 'rgb(17, 34, 51)', red = 'rgb(255, 0, 0)';
        const start = ['rgb(0, 0, 128)', dark, dark, dark, dark, light, light, dark];
        const before = await read(cold), live = await read(page);
        await page.getByTestId('flip').click({ timeout: 3000 });
        const flip = await read(page);
        await load(cold, new URL(`cascade-${kind}-${dev}-on/`, server.url).href);
        const rebuilt = await read(cold);
        expect(await page.getByRole('checkbox').isChecked()).toBe(true);
        await page.setViewportSize({width: 1500, height: 720});
        const media = (await read(page))[5];
        await page.setViewportSize({width: 1280, height: 720});
        await page.getByTestId('direct').hover({ timeout: 3000 });
        const direct = (await read(page))[5];
        await page.locator('#wrapper').hover({ timeout: 3000 });
        const hover = (await read(page)).slice(-2);
        const wrapper = await page.locator('#wrapper').evaluate(node => getComputedStyle(node).color);
        const rows = { before, live, flip, rebuilt, direct, media, wrapper, hover, errors };
        console.log(name, kind, dev, JSON.stringify(rows));
        const want = {
          before: start, live: start, flip: [start[0], light, light, light, light, light, light, dark],
          rebuilt: [start[0], light, light, light, light, light, light, dark],
          direct: red, media: red, wrapper: red, hover: [kind === 'vary' ? light : red, dark], errors: [],
        };
        for (const key of Object.keys(want)) {
          if (JSON.stringify(rows[key]) !== JSON.stringify(want[key])) {
            failures.push({kind, dev, key, actual: rows[key], expected: want[key]});
          }
        }
        if (kind === 'pin') {
          await page.getByTestId('flip').click({ timeout: 3000 });
          await page.getByTestId('below').evaluate(node => node.style.removeProperty('color'));
          const seed = (await read(page))[1];
          expect(seed).toBe(light);
          expect(() => expect(seed).toBe(want.live[1])).toThrow();
          console.log(name, dev, 'scheme reread seed', seed);
        }
        if (kind === 'scheme') {
          await page.getByTestId('bare').evaluate(node => node.style.color = 'var(--c,revert-layer)');
          const seed = (await read(page))[0];
          expect(seed).toBe(red);
          expect(() => expect(seed).toBe(want.live[0])).toThrow();
          console.log(name, dev, 'site property seed', seed);
        }
        if (kind === 'vary') {
          const pin = page.getByTestId('direct');
          await pin.hover({ timeout: 3000 });
          await pin.evaluate((node, color) => node.style.color = color, light);
          const seed = (await read(page))[5];
          expect(seed).toBe(light);
          expect(() => expect(seed).toBe(want.direct)).toThrow();
          console.log(name, dev, 'author cascade seed', seed);
        }
      } catch (error) {
        failures.push({kind, dev, message: error.message});
      } finally {
        page.off('pageerror', onError);
      }
    }
    await page.close();
    await cold.close();
    expect(failures).toEqual([]);
  });
}, 120000);

test('spacing pins and sibling labels use no colour carrier', async () => {
  await publish('pin_cascade_publications');
  await inBrowsers(async (browser, name) => {
    const page = await browser.newPage();
    const cold = await browser.newPage({ javaScriptEnabled: false });
    for (const kind of ['sibling', 'literal-sibling', 'no-boundary']) for (const dev of [false, true]) {
      const url = new URL(`cascade-${kind}-${dev}/`, server.url).href;
      const read = p => p.getByTestId('label').evaluate(node => ({
        color: getComputedStyle(node).color,
        carriers: [...node.style].filter(name => name.startsWith('--exact-mode-c')),
      }));
      const expected = { color: 'rgb(170, 85, 34)', carriers: [] };
      await cold.goto(url, { timeout: 6000 });
      await page.goto(url, { timeout: 6000 });
      const before = await read(cold), after = await read(page);
      await page.getByTestId('flip').click({ timeout: 6000 });
      const flip = await read(page);
      expect([before, after, flip]).toEqual([expected, expected, expected]);
      if (kind === 'sibling') {
        expect(await page.getByTestId('space').evaluate(node => getComputedStyle(node).rowGap)).toBe('8px');
        await page.getByTestId('label').evaluate(node => node.style.setProperty('--exact-mode-c-0', 'initial'));
        const seed = await read(page);
        expect(seed).toEqual({ ...expected, carriers: ['--exact-mode-c-0'] });
        expect(() => expect(seed).toEqual(expected)).toThrow();
      }
      console.log(name, kind, dev, JSON.stringify({ before, after, flip }));
    }
    await cold.close();
    await page.close();
  });
}, 120000);
