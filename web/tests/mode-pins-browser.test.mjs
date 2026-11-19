import { afterAll, beforeAll, expect, test } from 'bun:test';
import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { chromium, firefox } from 'playwright-core';

const suites = { chromium, firefox };
let directory, server;

beforeAll(() => {
  directory = mkdtempSync(join(tmpdir(), 'exact-mode-pins-'));
  server = Bun.serve({
    hostname: '127.0.0.1', port: 0,
    fetch(request) {
      const path = new URL(request.url).pathname;
      const fixture = request.headers.get('x-mode-fixture') ?? '';
      return new Response(Bun.file(join(directory, fixture, path.endsWith('/') ? path + 'index.html' : path)));
    },
  });
});

afterAll(() => {
  server?.stop(true);
  if (directory) rmSync(directory, { recursive: true, force: true });
});

async function publish(filter) {
  const cargo = Bun.spawn(['cargo', 'test', '-p', 'exact-static-web', '--test', 'mode_pins', filter, '--', '--ignored'], {
    env: { ...process.env, CARGO_INCREMENTAL: '0', CARGO_BUILD_JOBS: '16', EXACT_MODE_PINS_OUT: directory },
    stdout: 'inherit', stderr: 'inherit',
  });
  expect(await cargo.exited).toBe(0);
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
              const owner = node.parentElement.parentElement;
              const was = owner.style.removeProperty('--ei');
              return { was, color: getComputedStyle(node).color };
            });
            expect(seed.was).toContain('light-dark(');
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

test('a pin turn writes only its changed boundaries at both retained sizes', async () => {
  await publish('changing_mode_count_fixtures_publish');
  await inBrowsers(async (browser, name) => {
    const failures = [];
    for (const placement of ['alone', 'nested', 'keyed', 'scroller', 'routed']) {
      for (const size of [8, 512]) {
        for (const development of [false, true]) {
          const label = `${placement}-${size}-${development}`;
          const page = await browser.newPage({ extraHTTPHeaders: { 'x-mode-fixture': label } });
          try {
            const errors = [];
            page.on('pageerror', error => errors.push(error.message));
            await page.goto(server.url.href);
            if (placement === 'routed') {
              await page.locator('[data-testid=show-other]').click();
              await page.locator('[data-testid=show-home]').click();
              expect(await page.locator('[data-testid=other]').evaluate(node => !!node.closest('[inert]'))).toBe(true);
            }
            const boundarySize = await page.locator('[data-testid=boundary]').evaluate(node => 1 + node.querySelectorAll('*').length);
            expect(boundarySize).toBe(size);
            const readings = await page.evaluate(() => {
              const node = id => document.querySelector('[data-testid="' + id + '"]');
              const boundary = node('boundary');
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
                const result = { ...count, gap: getComputedStyle(boundary).rowGap, ms: performance.now() - start };
                count = null;
                return result;
              }
              return ['flip', 'idle', 'flip'].map(id => turn(id)).concat(turn('flip', true));
            });
            console.log(name, label, JSON.stringify(readings));
            expect(errors).toEqual([]);
            const writes = placement === 'nested' ? 2 : 1;
            assertWork(readings[0], writes, '8px');
            assertWork(readings[1], 0, '8px');
            assertWork(readings[2], writes, '4px');
            expect(readings[3]).toMatchObject({ writes, scans: 1, gap: '8px' });
            expect(() => assertWork(readings[3], writes, '8px')).toThrow();
          } catch (error) {
            failures.push(label + ': ' + error.stack);
          } finally {
            await page.close();
          }
        }
      }
    }
    expect(failures).toEqual([]);
  });
}, 120000);

test('the mode fixture and its nested readers match the engine through cold and live turns', async () => {
  await publish('changing_modes_publish_engine_readings');
  await inBrowsers(async (browser, name) => {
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
          const page = await browser.newPage();
          const cold = await browser.newPage({ javaScriptEnabled: false });
          const errors = [];
          page.on('pageerror', error => errors.push(error.message));
          try {
            await page.goto(new URL(label + '-' + development + '/', server.url).href);
            for (const [step, rows] of expected.entries()) {
              const coldInitial = step === 1 ? !initial : initial;
              await cold.goto(new URL(`${fixture}-${coldInitial}-${development}/`, server.url).href);
              const want = Object.fromEntries(Object.entries(rows).map(([id, reading]) => [id, reading && { ...reading, selection: why ? reading.selection : null }]));
              const presentation = await values(page, rows, why);
              console.log(name, label, development, step, JSON.stringify(presentation));
              expect(presentation).toEqual(want);
              expect(await values(cold, rows, false)).toEqual(Object.fromEntries(Object.entries(want).map(([id, reading]) => [id, reading && { ...reading, selection: null }])));
              if (step < 2) await page.locator('[data-testid=flip]').click();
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
            await page.close();
            await cold.close();
          }
        }
      }
    }
    for (const dev of [false, true]) {
      const page = await browser.newPage();
      try {
        await page.goto(new URL(`refused-${dev}/`, server.url).href);
        const refused = await page.evaluate(() => {
          const read = () => {
            const host = document.body.sessionHost;
            const boundary = document.querySelector('[data-testid=boundary]');
            return { tuple: boundary.dataset.exactMode, gap: getComputedStyle(boundary).rowGap, at: host?.frame().at.applied ?? null };
          };
          const before = read();
          document.querySelector('[data-testid=refuse]').click();
          const after = read();
          const verdict = document.body.sessionHost?.frame().verdict;
          addEventListener('unload', () => {});
          addEventListener('pagehide', event => {
            const before = read();
            document.querySelector('[data-testid=flip]').click();
            sessionStorage.setItem('aborted-pin', JSON.stringify({ before, after: read(), persisted: event.persisted, verdict: document.body.sessionHost?.frame().verdict }));
          }, { once: true });
          return { before, after, verdict };
        });
        expect(refused.before.gap).toBe('4px');
        expect(refused.after).toEqual(refused.before);
        if (dev) expect(refused.verdict).toBe('CommitRefused');
        await page.locator('[data-testid=flip]').click();
        await page.goto(new URL('full-false-false/', server.url).href);
        const aborted = await page.evaluate(() => JSON.parse(sessionStorage.getItem('aborted-pin')));
        expect(aborted.persisted).toBe(false);
        expect(aborted.before.gap).toBe('8px');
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
    const css = score(Array.from(dynamic.matchAll(/\[data-exact-mode[^{}]+\{--e\d+:[^}]+\}/g), match => match[0]).join(''));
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
            await page.getByTestId(id).evaluate(node => node.style.color = 'var(--ei,revert)');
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
