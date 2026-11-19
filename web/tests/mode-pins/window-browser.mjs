import { expect, test } from 'bun:test';
import { join } from 'node:path';

export function windowModeTests(publish, inBrowsers, fixtures) {
  test('window mode turns change only affected attributes and match the engine', async () => {
    await publish('window_modes_publish_engine_readings');
    const { directory, server } = fixtures();
    await inBrowsers(async (browser, name) => {
      const failures = [];
      for (const placement of ["plain", "scroll", "route", "tabs", "viewport"]) for (const size of [8, 512]) for (const pins of [false, true]) for (const development of [false, true]) {
        const fixture = `window-${placement}-${size}-${pins}`;
        const routed = placement === 'route' || placement === 'tabs';
        const publication = fixture + '-' + development;
        const page = await browser.newPage(routed ? { extraHTTPHeaders: { 'x-mode-fixture': publication } } : {});

        try {
          const errors = [];
          page.on('pageerror', error => errors.push(error.message));
          const expected = await Bun.file(join(directory, fixture + '.json')).json();
          await page.goto(new URL(routed ? '/' : publication + '/', server.url).href);
          const results = await page.evaluate(({ ids, development, size }) => {
            const root = document.body;
            const retained = root.querySelector('[data-testid=retained]');
            if (retained.querySelectorAll('*').length + 1 !== size) throw Error('wrong retained size');
            const lookup = id => root.querySelector('[data-testid="' + id + '"]');
            const [flip, idle] = ['flip', 'idle'].map(lookup);
            const read = () => Object.fromEntries(ids.map(id => {
              const node = lookup(id);
              return [id, {
                value: getComputedStyle(node).rowGap,
                selection: development ? root.sessionHost.styleTrace(id, 'row_gap')[0].selection : null,
              }];
            }));
            const isRetained = row => row?.attrs?.['data-testid']?.startsWith?.('retained');
            const children = Object.getOwnPropertyDescriptor(Element.prototype, 'children');
            const set = Element.prototype.setAttribute;
            const readAttribute = Element.prototype.getAttribute;
            const query = Element.prototype.querySelectorAll;
            const get = Map.prototype.get, put = Map.prototype.set, stringify = JSON.stringify;
            let count;
            Object.defineProperty(Element.prototype, 'children', { ...children, get() {
              if (count && retained.contains(this)) count.scans++;
              return children.get.call(this);
            } });
            Element.prototype.getAttribute = function (key) {
              if (count && retained.contains(this)) count.scans++;
              return readAttribute.call(this, key);
            };
            Element.prototype.querySelectorAll = function (selector) {
              if (count && retained.contains(this)) count.scans++;
              return query.call(this, selector);
            };
            Element.prototype.setAttribute = function (key, value) {
              if (count && key === 'data-exact-mode') count.writes.push(this === root ? 'root' : this.dataset.testid);
              else if (count && retained.contains(this)) count.other++;
              return set.call(this, key, value);
            };
            Map.prototype.get = function (key) {
              const entry = get.call(this, key);
              if (count && isRetained(entry?.value)) count.prepared++;
              return entry;
            };
            Map.prototype.set = function (key, entry) {
              if (count && isRetained(entry?.value)) count.prepared++;
              return put.call(this, key, entry);
            };
            JSON.stringify = function (value, replacer, space) {
              if (!count || Array.isArray(replacer)) return stringify(value, replacer, space);
              return stringify(value, function (key, item) {
                if (isRetained(item)) count.serialized++;
                return replacer ? replacer.call(this, key, item) : item;
              }, space);
            };
            function press(button, seed = false) {
              count = { writes: [], scans: 0, prepared: 0, serialized: 0, other: 0 };
              const start = performance.now();
              if (seed) button.addEventListener('click', () => retained.children.length, { once: true });
              button.click();
              const reading = { ...count, ms: performance.now() - start };
              count = null;
              return reading;
            }
            return { initial: read(), runs: [flip, idle, flip, flip].map((button, i) => ({
              work: press(button, i === 3), rows: read(),
            })) };
          }, { ids: Object.keys(expected[0]), development, size });
          const checkWork = (reading, writes) => {
            const { ms, ...counts } = reading;
            expect({ ...counts, writes: counts.writes.sort() }).toEqual({
              writes: [...writes].sort(), scans: 0, prepared: 0, serialized: 0, other: 0,
            });
          };
          const writes = pins ? ['root', 'other'] : ['root'];
          const values = rows => Object.fromEntries(Object.entries(rows).map(([id, row]) => [id, {
            ...row, selection: development ? row.selection : null,
          }]));
          expect(results.initial).toEqual(values(expected[0]));
          for (const [i, run] of results.runs.entries()) {
            if (i === 3) {
              expect(run.work.scans).toBe(1);
              expect(() => checkWork(run.work, writes)).toThrow();
            } else checkWork(run.work, i === 1 ? [] : writes);
            expect(run.rows).toEqual(values(expected[i === 2 ? 2 : 1]));
          }
          expect(await page.getByTestId('retained-0').textContent()).toBe('for(const node of old.values())node.remove();');
          expect(errors).toEqual([]);
          console.log(name, fixture, development, JSON.stringify(results.runs.map(run => run.work)));
        } catch (error) {
          failures.push([fixture, development, error.stack].join(' '));
        } finally {
          await page.close();
        }
      }
      expect(failures).toEqual([]);
    });
  }, 120000);

  test('late branches, keyed rows and routes inherit the committed window mode', async () => {
    await publish('window_lifecycle_publications');
    const { server } = fixtures();
    await inBrowsers(async (browser, name) => {
      for (const dev of [false, true]) for (const route of [false, true]) {
        const publication = (route ? 'window-route-' : 'window-late-') + dev;
        const page = await browser.newPage({ extraHTTPHeaders: { 'x-mode-fixture': publication } });
        try {
          const errors = [];
          page.on('pageerror', error => errors.push(error.message));
          await page.goto(server.url.href, { timeout: 6000 });
          const result = await page.evaluate(route => {
            const root = document.body, attr = 'data-exact-mode';
            const node = id => root.querySelector('[data-testid="' + id + '"]');
            const ids = route ? ['late-route'] : ['late-branch', 'late-row'];
            const read = () => ids.map(id => getComputedStyle(node(id)).rowGap);
            if (ids.some(node)) throw Error('fixture mounted before the window changed');
            node('change').click();
            const records = new MutationObserver(() => {});
            records.observe(root, { attributes: true, attributeFilter: [attr], subtree: true });
            node(route ? 'next' : 'mount').click();
            const values = read(), writes = records.takeRecords().length;
            records.disconnect();
            const tuple = root.getAttribute(attr);
            root.removeAttribute(attr);
            return { tuple, values, writes, seed: read() };
          }, route);
          const want = Array(route ? 1 : 2).fill('8px');
          expect(result).toMatchObject({ tuple: 'density=roomy', values: want, writes: 0 });
          expect(result.seed).toEqual(want.map(() => 'normal'));
          expect(errors).toEqual([]);
          expect(() => expect(result.seed).toEqual(want)).toThrow();
          console.log(name, dev, route ? 'late route' : 'late branch and row', JSON.stringify(result));
        } finally {
          await page.close();
        }
      }
    });
  }, 120000);

  test('two setters and a setter with a pin flip each publish one final tuple', async () => {
    await publish('window_batch_publications');
    const { server } = fixtures();
    await inBrowsers(async (browser, name) => {
      for (const dev of [false, true]) {
        const page = await browser.newPage();
        try {
          await page.goto(new URL('window-batch-' + dev + '/', server.url).href);
          const result = await page.evaluate(() => {
            const root = document.body, attr = 'data-exact-mode';
            const node = id => root.querySelector('[data-testid="' + id + '"]');
            const pins = [node('boundary'), node('child')];
            const records = new MutationObserver(() => {});
            records.observe(root, { attributes: true, attributeFilter: [attr], subtree: true });
            const press = id => {
              node(id).click();
              return {
                tuples: [root, ...pins].map(node => node.getAttribute(attr)),
                gaps: [node('reader'), ...pins].map(node => getComputedStyle(node).rowGap),
                writes: records.takeRecords().map(record => record.target === root ? 'root' : record.target.dataset.testid).sort(),
              };
            };
            const normal = ['twice', 'both', 'unchanged'].map(press);
            const set = root.setAttribute;
            root.setAttribute = function (name, value) {
              if (name === attr) set.call(this, name, value);
              set.call(this, name, value);
            };
            const seed = press('twice');
            delete root.setAttribute;
            records.disconnect();
            return { normal, seed };
          });
          const want = [
            { tuples: ['density=roomy tone=strong', 'density=compact tone=strong', 'density=compact tone=strong'], gaps: ['8px', '4px', '4px'], writes: ['boundary', 'child', 'root'] },
            { tuples: ['density=compact tone=strong', 'density=roomy tone=strong', 'density=compact tone=strong'], gaps: ['4px', '8px', '4px'], writes: ['boundary', 'root'] },
            { tuples: ['density=compact tone=strong', 'density=roomy tone=strong', 'density=compact tone=strong'], gaps: ['4px', '8px', '4px'], writes: [] },
          ];
          expect(result.normal).toEqual(want);
          const final = { tuples: ['density=roomy tone=strong', 'density=roomy tone=strong', 'density=compact tone=strong'], gaps: ['8px', '8px', '4px'], writes: ['root'] };
          expect(result.seed).toEqual({ ...final, writes: ['root', 'root'] });
          expect(() => expect(result.seed).toEqual(final)).toThrow();
          console.log(name, dev, 'coalesced window writes', JSON.stringify(result));
        } finally {
          await page.close();
        }
      }
    });
  }, 120000);

  test('window refusal restores state and detached boundaries retire with their mount', async () => {
    await publish('window_refusal_publications');
    const { directory, server } = fixtures();
    await inBrowsers(async (browser, name) => {
      for (const dev of [false, true]) {
        const page = await browser.newPage();
        try {
          await page.goto(new URL('window-refusal-' + dev + '/', server.url).href);
          const result = await page.evaluate(dev => {
            const root = document.body, attr = 'data-exact-mode';
            const node = id => root.querySelector('[data-testid="' + id + '"]');
            const retired = node('removable'), retiredWrites = new MutationObserver(() => {});
            retiredWrites.observe(retired, { attributes: true, attributeFilter: [attr] });
            const records = new MutationObserver(() => {});
            records.observe(root, { attributes: true, attributeFilter: [attr], subtree: true });
            const read = () => ({
              tuple: root.getAttribute(attr),
              gap: getComputedStyle(node('reader')).rowGap,
              count: node('count').textContent,
            });
            const press = id => {
              node(id).click();
              return { ...read(), writes: records.takeRecords().length,
                verdict: dev ? root.sessionHost.frame().verdict : null };
            };
            const accepted = press('accept');
            retiredWrites.takeRecords();
            const refused = ['bad-axis', 'bad-value', 'refuse'].map(press);
            press('remove');
            const reset = press('reset'), retiredCount = retiredWrites.takeRecords().length;
            root.setAttribute(attr, 'density=roomy tone=soft');
            return { accepted, refused, reset, retiredCount, seed: read() };
          }, dev);
          const roomy = { tuple: 'density=roomy tone=soft', gap: '8px', count: '0' };
          const compact = { tuple: 'density=compact tone=soft', gap: '4px', count: '0' };
          expect(result.accepted).toEqual({ ...roomy, writes: 2, verdict: dev ? 'Accepted' : null });
          expect(result.refused).toEqual(Array(3).fill({ ...roomy, writes: 0, verdict: dev ? 'CommitRefused' : null }));
          expect(result.reset).toEqual({ ...compact, writes: 1, verdict: dev ? 'Accepted' : null });
          expect(result.retiredCount).toBe(0);
          expect(result.seed).toEqual(roomy);
          expect(() => expect(result.seed).toEqual(compact)).toThrow();
          console.log(name, dev, 'refusal and retirement', JSON.stringify(result));
          await page.evaluate(() => {
            const root = document.body, button = id => root.querySelector('[data-testid="' + id + '"]');
            button('accept').click();
            addEventListener('unload', () => {});
            addEventListener('pagehide', event => {
              const before = root.getAttribute('data-exact-mode');
              button('reset').click();
              const after = root.getAttribute('data-exact-mode');
              sessionStorage.setItem('aborted-window', JSON.stringify({
                before, after, persisted: event.persisted, verdict: root.sessionHost?.frame().verdict ?? null,
              }));
            }, { once: true });
          });
          await page.goto(new URL('window-refusal-' + dev + '/', server.url).href, { timeout: 6000 });
          const aborted = await page.evaluate(() => JSON.parse(sessionStorage.getItem('aborted-window')));
          expect(aborted).toEqual({
            before: roomy.tuple, after: roomy.tuple, persisted: false, verdict: dev ? 'OwnerGone' : null,
          });
          console.log(name, dev, 'window page retirement', JSON.stringify(aborted));


          const fragments = await Promise.all(['window-a', 'window-b'].map(id =>
            Bun.file(join(directory, 'window-fragment-' + id + '-' + dev, 'index.html')).text()));
          await page.setContent('<main id="window-a"></main><main id="window-b"></main>');
          const mounts = await page.evaluate(fragments => {
            const roots = ['window-a', 'window-b'].map(id => document.getElementById(id));
            const mount = (root, fragment) => {
              const template = document.createElement('template');
              template.innerHTML = fragment;
              for (const source of template.content.querySelectorAll('script')) {
                const script = document.createElement('script');
                script.textContent = source.textContent;
                source.replaceWith(script);
              }
              root.replaceChildren(template.content);
            };
            const node = (root, id) => root.querySelector('[data-testid="' + id + '"]');
            const read = () => roots.map(root => [
              root.getAttribute('data-exact-mode'), getComputedStyle(node(root, 'reader')).rowGap,
            ]);
            roots.forEach((root, i) => mount(root, fragments[i]));
            const cold = read();
            const stale = node(roots[0], 'reset');
            node(roots[0], 'accept').click();
            const live = read();
            roots[0].replaceChildren();
            stale.click();
            mount(roots[0], fragments[0]);
            const remounted = read();
            node(roots[1], 'accept').click();
            node(roots[0], 'reset').click();
            const crossed = read();
            const prior = roots[1].getAttribute('data-exact-mode');
            roots[1].setAttribute('data-exact-mode', roots[0].getAttribute('data-exact-mode'));
            const seed = read();
            roots[1].setAttribute('data-exact-mode', prior);
            return { cold, live, remounted, crossed, seed };
          }, fragments);
          const start = [compact.tuple, compact.gap], changed = [roomy.tuple, roomy.gap];
          expect(mounts.cold).toEqual([start, start]);
          expect(mounts.live).toEqual([changed, start]);
          expect(mounts.remounted).toEqual(mounts.live);
          expect(mounts.crossed).toEqual([start, changed]);
          expect(mounts.seed).toEqual([start, start]);
          expect(() => expect(mounts.seed).toEqual(mounts.crossed)).toThrow();
          console.log(name, dev, 'mount isolation', JSON.stringify(mounts));
        } finally {
          await page.close();
        }
      }
    });
  }, 120000);

  test('cold window defaults paint like the engine and agree with the activated page', async () => {
    await publish('window_cold_publications');
    const { server } = fixtures();
    await inBrowsers(async (browser, name) => {
      for (const dev of [false, true]) {
        const cold = await browser.newPage({ javaScriptEnabled: false });
        const live = await browser.newPage();
        try {
          const url = (initial, setter) => new URL('window-cold-' + initial + '-' + setter + '-' + dev + '/', server.url).href;
          const read = page => page.evaluate(() => ({
            tuple: document.body.getAttribute('data-exact-mode'),
            gap: getComputedStyle(document.querySelector('[data-testid="reader"]')).rowGap,
          }));
          for (const [initial, gap] of [['compact', '4px'], ['roomy', '8px']]) {
            await cold.goto(url(initial, false));
            expect((await read(cold)).gap).toBe(gap);
            await cold.goto(url(initial, true));
            await live.goto(url(initial, true));
            const expected = { tuple: 'density=' + initial, gap };
            expect(await read(cold)).toEqual(expected);
            expect(await read(live)).toEqual(expected);
          }
          const rebuilt = await read(cold);
          await live.goto(url('compact', true));
          const writes = await live.evaluate(() => {
            const observer = new MutationObserver(() => {});
            observer.observe(document.body, { attributes: true, attributeFilter: ['data-exact-mode'] });
            const button = document.querySelector('[data-testid=flip]');
            return [button, button].map(node => { node.click(); return observer.takeRecords().length; });
          });
          expect(writes).toEqual([1, 0]);
          expect(await read(live)).toEqual(rebuilt);
          await cold.route('**/', async route => {
            const response = await route.fetch(), body = await response.text();
            const expected = ' data-exact-mode="density=roomy"';
            if (body.split(expected).length !== 2) throw Error('one cold mount attribute expected');
            await route.fulfill({ response, body: body.replace(expected, '') });
          });
          await cold.goto(url('roomy', true));
          const seed = await read(cold);
          expect(seed.tuple).toBeNull();
          expect(() => expect(seed).toEqual(rebuilt)).toThrow();
          console.log(name, dev, 'cold window', JSON.stringify(rebuilt));
        } finally {
          await cold.close();
          await live.close();
        }
      }
    });
  }, 120000);

  test.todo('a typed session/web preference input sets the preferred window axis from prefers-color-scheme at boot and on a change');
}
