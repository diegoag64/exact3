import { expect, test } from 'bun:test';

function paint(page, ids) {
  return page.evaluate(ids => ids.map(id => {
    const node = document.querySelector(`[data-testid="${id}"]`);
    const color = getComputedStyle(node).color;
    return color.replace(/^rgb\((\d+), (\d+), (\d+)\)$/, (_, ...channels) =>
      '#' + channels.slice(0, 3).map(n => Number(n).toString(16).padStart(2, '0')).join(''));
  }), ids);
}

async function removeReread(node) {
  await node.evaluate(node => {
    const inline = node.style.removeProperty('color');
    const marker = node.hasAttribute('data-exact-ink');
    node.removeAttribute('data-exact-ink');
    if (!inline && !marker) throw Error('Missing boundary colour to seed');
  });
}

function layerHover(order) {
  return `@layer ${order};@layer app{[data-testid=ink]:hover{color:red}}`;
}

async function authorLayer(page) {
  await page.route(/\/pin-ink-[^/]+\/(?:\?.*)?$/, async route => {
    const response = await route.fetch();
    const seed = new URL(route.request().url()).searchParams.has('seed');
    let inserted = false;
    let removed = 0;
    const body = await new HTMLRewriter()
      .on('head > style[data-exact-layers]', {
        element(style) {
          if (!seed) return;
          style.remove();
          removed++;
        },
      })
      .on('head > style:not([data-exact-layers])', {
        element(style) {
          if (inserted) return;
          style.before(`<style>${layerHover('app,exact-host')}</style>`, { html: true });
          inserted = true;
        },
      })
      .transform(await response.text());
    expect(inserted).toBe(true);
    expect(removed).toBe(seed ? 1 : 0);
    await route.fulfill({ response, body });
  });
}

export function modeInkTests({ publish, inBrowsers, fixture, address }) {
  test('an inherited colour follows a window change across mounted and late spacing pins', async () => {
    await publish('window_ink_publications');
    const expected = await fixture('window-ink.json').json();
    await inBrowsers(async (browser, name) => {
      const failures = [];
      for (const dev of [false, true]) for (const kind of ['spacing', 'contrast']) {
        const cold = await browser.newPage({ javaScriptEnabled: false });
        const page = await browser.newPage();
        const errors = [];
        page.on('pageerror', error => errors.push(error.message));
        const read = p => p.evaluate(() => ['owner', 'reader'].map(id => {
          const node = document.querySelector(`[data-testid="${id}"]`);
          return node && '#' + getComputedStyle(node).color.match(/\d+/g).slice(0, 3)
            .map(n => Number(n).toString(16).padStart(2, '0')).join('');
        }));
        try {
          const url = start => address(`window-ink-${kind}-${start}-${dev}/`);
          for (const start of ['mounted', 'late']) {
            const want = expected[`${kind}-${start}`];
            await cold.goto(url(start));
            await page.goto(url(start));
            const before = await read(cold), activated = await read(page);
            await page.getByTestId('change').click();
            const changed = await read(page);
            if (start === 'late') await page.getByTestId('mount').click();
            const mounted = await read(page);
            await cold.goto(url('rebuilt'));
            const rebuilt = await read(cold);
            const carriers = await page.locator('[data-exact-ink]').count();
            console.log(name, dev, kind, start, JSON.stringify({
              before, activated, changed, mounted, rebuilt, carriers, engine: want, errors,
            }));
            try {
              expect([before, activated, changed, mounted, rebuilt, errors])
                .toEqual([want[0], want[0], want[1], want[2], expected[`${kind}-rebuilt`][0], []]);
              expect(rebuilt).toEqual(mounted);
              if (kind === 'contrast') {
                await page.getByTestId('pin').evaluate(node => node.removeAttribute('data-exact-ink'));
                const seed = await read(page);
                expect(seed).toEqual([want[2][0], want[2][0]]);
                expect(() => expect(seed).toEqual(want[2])).toThrow();
              }
            } catch (error) {
              failures.push({ dev, kind, start, message: error.message });
            }
          }
        } finally {
          await cold.close();
          await page.close();
        }
      }
      expect(failures).toEqual([]);
    });
  }, 120000);

  test('inheritance keywords pass themed colour to scheme and pin boundaries', async () => {
    await publish('inherited_keyword_publications');
    const [ids, [before, after]] = await fixture('ink-keywords.json').json();
    await inBrowsers(async (browser, name) => {
      const failures = [];
      for (const dev of [false, true]) {
        const cold = await browser.newPage({ javaScriptEnabled: false });
        const page = await browser.newPage();
        const errors = [];
        page.on('pageerror', error => errors.push(error.message));
        try {
          const url = on => address(`ink-keywords-${on}-${dev}/`);
          await cold.goto(url(false));
          await page.goto(url(false));
          const read = p => p.evaluate(ids => ids.map(id =>
            '#' + getComputedStyle(document.querySelector(`[data-testid="${id}"]`)).color
              .match(/\d+/g).slice(0, 3).map(n => Number(n).toString(16).padStart(2, '0')).join('')), ids);
          const initial = await read(cold), activated = await read(page);
          await page.getByTestId('flip').click();
          await cold.goto(url(true));
          const flipped = await read(page), rebuilt = await read(cold);
          console.log(name, dev, 'inheritance keywords', JSON.stringify({ initial, activated, flipped, rebuilt, errors }));
          const check = (actual, expected) => expect(actual).toEqual(expected);
          try {
            check([initial, activated, flipped, rebuilt, errors], [before, before, after, after, []]);
          } catch (error) {
            failures.push({dev, message: error.message});
          }
          for (const keyword of ['inherit', 'unset', 'currentColor']) {
            await page.getByTestId(`via-${keyword}`).evaluate(node =>
              node.style.setProperty('--exact-mode-c-1', 'initial'));
          }
          const seeded = await read(page);
          expect(seeded).toEqual(Array(ids.length).fill('#112233'));
          expect(() => check(seeded, after)).toThrow();
          console.log(name, dev, 'keyword seed fell back to the enclosing colour', seeded);
        } finally {
          await cold.close();
          await page.close();
        }
      }
      expect(failures).toEqual([]);
    });
  }, 120000);

  test('inherited colour follows the effective tuple through nested pins', async () => {
    await publish('reachable_ink_publications');
    const expected = await fixture('ink-reach.json').json();
    const failures = [];
    const check = (label, actual, want) => {
      try { expect(actual).toEqual(want); }
      catch (error) { failures.push({label, message: error.message}); }
    };
    await inBrowsers(async (browser, name) => {
      const cold = await browser.newPage({ javaScriptEnabled: false });
      const page = await browser.newPage();
      try {
        for (const dev of [false, true]) for (const kind of ['space', 'fixed', 'correlated', 'literal-over-changing']) {
          const url = on => address(`ink-reach-${kind}-${on}-${dev}/`);
          const want = expected.filter(([fixture]) => fixture === kind).map(([, , color]) => color);
          const read = p => p.getByTestId('reader').evaluate(node =>
            '#' + getComputedStyle(node).color.match(/\d+/g).slice(0, 3)
              .map(n => Number(n).toString(16).padStart(2, '0')).join(''));
          await page.mouse.move(0, 0);
          await cold.goto(url(false));
          await page.goto(url(false));
          const before = await read(cold), live = await read(page);
          const pin = page.getByTestId('pin');
          const firstTuple = await pin.getAttribute('data-exact-mode');
          await page.getByTestId('flip').click();
          expect(await page.getByRole('checkbox').isChecked()).toBe(true);
          const flipped = await read(page);
          await cold.goto(url(true));
          const rebuilt = await read(cold);
          const label = `${name} ${dev} ${kind}`;
          console.log(label, JSON.stringify({ before, live, flipped, rebuilt }));
          check(label, [before, live, flipped, rebuilt], [want[0], want[0], want[1], want[1]]);
          if (kind === 'literal-over-changing') {
            await page.getByTestId('pin').evaluate(node => node.removeAttribute('data-exact-ink'));
            const seeded = await read(page);
            expect(seeded).toBe('#aabbcc');
            expect(() => expect(seeded).toBe(want[1])).toThrow();
            console.log(label, 'seed inherited the outer pin colour', seeded);
          }
          if (kind === 'correlated') {
            const tuples = [firstTuple, await pin.getAttribute('data-exact-mode')];
            check(label + ' observed tuples', tuples, ['density=compact tone=soft', 'density=roomy tone=strong']);
            const slots = await page.locator('head style').evaluateAll(sheets =>
              sheets.flatMap(sheet => Array.from(sheet.sheet.cssRules)
                .map(rule => rule.style?.getPropertyValue('--exact-mode-c') ?? '')
                .map(value => value.match(/^var\(--exact-mode-c-(\d+)\)$/)?.[1])
                .filter(slot => slot !== undefined)
                .map(Number)));
            // Awaited: independently enumerated pin arms include both off-diagonal tuples.
            check(label + ' awaited slots', slots, [0, 1, 2, 3]);
            expect(() => expect(slots).toEqual([0, 3])).toThrow();
            console.log(label, 'paired pin input', tuples, 'emitted slots', slots);
            await removeReread(page.getByTestId('pin'));
            const seeded = await read(page);
            expect(seeded).toBe('#112233');
            expect(() => expect(seeded).toBe(want[1])).toThrow();
            console.log(label, 'seed inherited the outer pin colour', seeded);
          }
        }
      } finally {
        await cold.close();
        await page.close();
      }
    });
    expect(failures).toEqual([]);
  }, 120000);

  test('links and native controls re-read an equal colour at each boundary', async () => {
    await publish('boundary_control_ink_publications');
    const [ids, [before, after]] = await fixture('ink-controls.json').json();
    await inBrowsers(async (browser, name) => {
      const cold = await browser.newPage({ javaScriptEnabled: false });
      const live = await browser.newPage();
      const errors = [];
      live.on('pageerror', error => errors.push(error.message));
      try {
        for (const dev of [false, true]) {
          const url = on => address(`ink-controls-${on}-${dev}/`);
          await cold.goto(url(false));
          await live.goto(url(false));
          const initial = await paint(cold, ids), activated = await paint(live, ids);
          expect(await live.getByTestId('phase').textContent()).toBe('Off');
          await live.getByTestId('flip').click();
          expect(await live.getByTestId('phase').textContent()).toBe('On');
          await cold.goto(url(true));
          const flipped = await paint(live, ids), rebuilt = await paint(cold, ids);
          expect([initial, activated, flipped, rebuilt, errors])
            .toEqual([before, before, after, after, []]);
          for (const [i, id] of ids.entries()) {
            await removeReread(live.getByTestId(id));
            const [seeded] = await paint(live, [id]);
            expect(() => expect(seeded).toBe(after[i])).toThrow();
            console.log(name, dev, id, 'seed exposed browser colour', seeded);
          }
        }
      } finally {
        await cold.close();
        await live.close();
      }
    });
  }, 120000);

  test('a development edit keeps a changing pin when equal token slices diverge', async () => {
    await publish('edited_pin_ink_publications');
    const [equalBefore, editedBefore, equalAfter, editedAfter] = await fixture('ink-edit.json').json();
    const [edit, seed] = await fixture('ink-edit-tables.json').json();
    await inBrowsers(async (browser, name) => {
      const cold = await browser.newPage({ javaScriptEnabled: false });
      const live = await browser.newPage();
      const errors = [];
      live.on('pageerror', error => errors.push(error.message));
      const read = p => paint(p, ['edit-owner', 'edit-reader']);
      const apply = table => live.evaluate(({ styles, sites }) =>
        document.body.sessionHost.setTokens(styles, sites), table);
      try {
        for (const dev of [false, true]) {
          const url = (stage, on) => address(`ink-edit-${stage}-${on}-${dev}/`);
          for (const [stage, before, after] of [
            ['equal', equalBefore, equalAfter], ['edited', editedBefore, editedAfter],
          ]) {
            await cold.goto(url(stage, false));
            await live.goto(url(stage, false));
            expect([await read(cold), await read(live)]).toEqual([before, before]);
            await live.getByTestId('flip').click();
            await cold.goto(url(stage, true));
            expect([await read(live), await read(cold)]).toEqual([after, after]);
          }
          if (!dev) continue;
          await live.goto(url('equal', false));
          await apply(edit);
          expect(await read(live)).toEqual(editedBefore);
          await live.getByTestId('flip').click();
          const rebuilt = await read(cold);
          expect([await read(live), rebuilt]).toEqual([editedAfter, editedAfter]);
          await apply(seed);
          const seeded = await read(live);
          expect(seeded).toEqual(equalAfter);
          expect(() => expect(seeded).toEqual(editedAfter)).toThrow();
          console.log(name, 'stale colour table seed', seeded, 'rebuilt', rebuilt);
        }
        expect(errors).toEqual([]);
      } finally {
        await cold.close();
        await live.close();
      }
    });
  }, 120000);

  test('a dark boundary selects the sRGB arm of a wide-gamut pair', async () => {
    await publish('wide_scheme_ink_publications');
    const [light, dark] = await fixture('ink-wide.json').json();
    await inBrowsers(async (browser, name) => {
      const cold = await browser.newPage({ javaScriptEnabled: false });
      const live = await browser.newPage();
      const errors = [];
      live.on('pageerror', error => errors.push(error.message));
      const read = p => paint(p, ['wide-owner', 'wide-reader']);
      try {
        for (const dev of [false, true]) {
          const url = on => address(`ink-wide-${on}-${dev}/`);
          await cold.goto(url(false));
          await live.goto(url(false));
          expect([await read(cold), await read(live)]).toEqual([[light, light], [light, light]]);
          await live.getByTestId('flip').click();
          await cold.goto(url(true));
          expect([await read(live), await read(cold)]).toEqual([[light, dark], [light, dark]]);
          await removeReread(live.getByTestId('wide-boundary'));
          const seeded = await read(live);
          expect(seeded).toEqual([light, light]);
          expect(() => expect(seeded).toEqual([light, dark])).toThrow();
          console.log(name, dev, 'seed kept the Display P3 arm', seeded);
        }
        expect(errors).toEqual([]);
      } finally {
        await cold.close();
        await live.close();
      }
    });
  }, 120000);

  test('an author layer above the generated pin stylesheet owns hover colour', async () => {
    await publish('pinned_ink_publications');
    const [[off], [on]] = await fixture('pin-ink-off.json').json();
    await inBrowsers(async (browser, name) => {
      const live = await browser.newPage();
      const errors = [];
      live.on('pageerror', error => errors.push(error.message));
      await authorLayer(live);
      const pin = live.getByTestId('ink');
      const read = () => paint(live, ['ink']).then(([ink]) => ink);
      try {
        for (const dev of [false, true]) {
          const url = state => address(`pin-ink-${state}-${dev}/`);
          await live.goto(url('off'));
          await live.mouse.move(0, 700);
          expect(await read()).toBe(off);
          await pin.hover();
          const hover = await read();
          console.log(name, dev, 'activated author hover', hover);
          expect(hover).toBe('#ff0000');
          await live.getByTestId('flip').click();
          expect(await read()).toBe(on);
          await pin.hover();
          expect(await read()).toBe('#ff0000');

          await live.goto(url('on') + '?seed');
          await live.mouse.move(0, 700);
          expect(await read()).toBe(on);
          await pin.hover();
          const seeded = await read();
          expect(seeded).toBe(on);
          expect(() => expect(seeded).toBe('#ff0000')).toThrow();
          console.log(name, dev, 'author hover without prelude', seeded);
        }
        expect(errors).toEqual([]);
      } finally {
        await live.close();
      }
    });
  }, 120000);

  test('awaited: the cold pin gives author hover precedence while keeping resting colour', async () => {
    await publish('pinned_ink_publications');
    const [, [on]] = await fixture('pin-ink-off.json').json();
    await inBrowsers(async (browser, name) => {
      const cold = await browser.newPage({ javaScriptEnabled: false });
      await authorLayer(cold);
      const pin = cold.getByTestId('ink');
      const read = () => paint(cold, ['ink']).then(([ink]) => ink);
      try {
        for (const dev of [false, true]) {
          await cold.goto(address(`pin-ink-on-${dev}/`));
          await cold.mouse.move(0, 700);
          expect(await read()).toBe(on);
          await pin.hover();
          // The cold implied colour is inline and takes precedence over a normal rule.
          const hover = await read();
          expect(hover).toBe(on);
          expect(() => expect(hover).toBe('#ff0000')).toThrow();
          expect(await pin.evaluate(node => node.style.removeProperty('color'))).toBeTruthy();
          expect(await read()).toBe('#ff0000');
          await cold.mouse.move(0, 700);
          const withoutInline = await read();
          expect(withoutInline).toBe('#112233');
          expect(() => expect(withoutInline).toBe(on)).toThrow();
          console.log(name, dev, 'cold hover', hover, 'resting colour without inline', withoutInline);
        }
      } finally {
        await cold.close();
      }
    });
  }, 120000);

  test('awaited: an embedded pin respects a host author layer', async () => {
    await publish('pinned_ink_publications');
    const [, [on]] = await fixture('pin-ink-off.json').json();
    await inBrowsers(async (browser, name) => {
      const live = await browser.newPage();
      const errors = [];
      live.on('pageerror', error => errors.push(error.message));
      const pin = live.getByTestId('ink');
      const read = () => paint(live, ['ink']).then(([ink]) => ink);
      try {
        for (const dev of [false, true]) {
          const html = await fixture(`fragment-pin-layer-${dev}`, 'index.html').text();
          for (const order of ['app,exact-host', 'exact-host,app']) {
            await live.goto(address('away'));
            await live.setContent(`<!doctype html><head><style>${layerHover(order)}</style></head><body><main id="layer-mount"></main>`);
            await live.locator('#layer-mount').evaluate((node, html) => { node.innerHTML = html; }, html);
            await live.locator('#layer-mount > script').evaluate(old => {
              const script = document.createElement('script');
              script.textContent = old.textContent;
              old.replaceWith(script);
            });
            await live.mouse.move(0, 700);
            expect(await read()).toBe(on);
            await pin.hover();
            const hover = await read();
            // The host establishes order before the fragment mounts.
            if (order === 'app,exact-host') {
              expect(hover).toBe(on);
              expect(() => expect(hover).toBe('#ff0000')).toThrow();
            } else {
              expect(hover).toBe('#ff0000');
            }
            console.log(name, dev, 'fragment layer order', order, 'hover', hover);
          }
        }
        expect(errors).toEqual([]);
      } finally {
        await live.close();
      }
    });
  }, 120000);

  test('a literal tint keeps the engine text colours at boundaries below it', async () => {
    await publish('tint_boundary_publications');
    const [before, after] = await fixture('ink-tint.json').json();
    await inBrowsers(async (browser, name) => {
      const failures = [];
      for (const dev of [false, true]) {
        const cold = await browser.newPage({ javaScriptEnabled: false });
        const page = await browser.newPage();
        const errors = [];
        page.on('pageerror', error => errors.push(error.message));
        try {
          const url = on => address(`ink-tint-${on}-${dev}/`);
          const read = p => paint(p, ['tint', 'scheme', 'pin', 'spacing-tint', 'spacing']);
          await cold.goto(url(false));
          await page.goto(url(false));
          const initial = await read(cold), activated = await read(page);
          await page.getByTestId('flip').click();
          await cold.goto(url(true));
          const flipped = await read(page), rebuilt = await read(cold);
          console.log(name, dev, 'tint', JSON.stringify({ engine: [before, after], initial, activated, flipped, rebuilt, errors }));
          try {
            expect([initial, activated, flipped, rebuilt, errors]).toEqual([before, before, after, after, []]);
          } catch (error) {
            failures.push({ dev, message: error.message });
            continue;
          }
          await page.getByTestId('tint').evaluate(node => {
            node.style.setProperty('--exact-mode-c', 'initial');
            node.style.setProperty('--exact-mode-c-1', 'initial');
          });
          const tintSeed = await read(page);
          expect(tintSeed.slice(1, 3)).toEqual(['#f09000', '#f09000']);
          expect(() => expect(tintSeed).toEqual(after)).toThrow();
          await removeReread(page.getByTestId('spacing'));
          const [spacingSeed] = await paint(page, ['spacing']);
          expect(spacingSeed).toBe('#f09000');
          expect(() => expect(spacingSeed).toBe(after[4])).toThrow();
          console.log(name, dev, 'tint seeds inherited the literal tint', tintSeed.slice(1, 3), spacingSeed);
        } finally {
          await cold.close();
          await page.close();
        }
      }
      expect(failures).toEqual([]);
    });
  }, 120000);

  test('awaited: activation retains a fragment stylesheet with a scheme and no tuples', async () => {
    await publish('scheme_only_fragment_publications');
    const [light, dark] = await fixture('fragment-scheme.json').json();
    await inBrowsers(async (browser, name) => {
      const page = await browser.newPage();
      try {
        for (const dev of [false, true]) {
          const html = await fixture(`fragment-scheme-${dev}`, 'index.html').text();
          const errors = [];
          const onError = error => errors.push(error.message);
          page.on('pageerror', onError);
          try {
            await page.goto(address('fragment-scheme-host/'));
            const mount = page.locator('#scheme-mount');
            await mount.evaluate((node, html) => { node.innerHTML = html; }, html);
            const text = page.getByTestId('fragment-text');
            const read = () => text.evaluate(node => ({
              scheme: getComputedStyle(node).colorScheme,
              ink: '#' + getComputedStyle(node).color.match(/\d+/g).slice(0, 3)
                .map(n => Number(n).toString(16).padStart(2, '0')).join(''),
              text: node.textContent,
            }));
            const sheet = mount.locator(':scope > style');
            const css = await sheet.textContent();
            expect(css).toContain('color-scheme:dark');
            expect(css).not.toContain('data-exact-mode');
            const cold = await read();
            await mount.locator(':scope > script').evaluate(old => {
              const script = document.createElement('script');
              script.textContent = old.textContent;
              old.replaceWith(script);
            });
            const live = await read();
            await page.getByTestId('flip').click();
            const flipped = await read(), remainingSheets = await sheet.count();
            console.log(name, dev, 'scheme-only fragment', JSON.stringify({ cold, live, flipped, remainingSheets, errors }));
            expect(errors).toEqual([]);
            expect(cold).toEqual({ scheme: 'dark', ink: dark, text: 'Off' });
            expect(live).toEqual({ scheme: 'light', ink: light, text: 'Off' });
            expect(flipped).toEqual({ scheme: 'light', ink: light, text: 'On' });
            expect(remainingSheets).toBe(0);
            // Awaited: the scheme has a scoped sheet in cold markup and no tuple rule to retain it.
            expect(() => expect(live).toEqual(cold)).toThrow();
            await mount.evaluate((node, css) => {
              const style = document.createElement('style');
              style.textContent = css;
              node.prepend(style);
            }, css);
            expect(await read()).toEqual({ scheme: 'dark', ink: dark, text: 'On' });
          } finally {
            page.off('pageerror', onError);
          }
        }
      } finally {
        await page.close();
      }
    });
  }, 120000);
}
