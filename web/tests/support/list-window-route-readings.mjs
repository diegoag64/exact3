import { expect, test } from 'bun:test';
import { readFileSync } from 'node:fs';
import { once, rejectionMessage } from './differential.mjs';

export const routeReadings = new Map([
  ['-retained-port', 'element'],
  ['-document-ports', 'document'],
  ['-refused-write', 'element'],
]);

export function routeReadingSource(source, selection) {
  if (!routeReadings.has(selection)) return source;
  return readFileSync(new URL(`../fixtures/list-window/${selection.slice(1)}.contract`, import.meta.url), 'utf8');
}

const click = (page, id) => page.getByTestId(id).evaluate(node => node.click());
const frames = (page, count = 6) => page.evaluate(count => new Promise(resolve => {
  const step = () => --count ? requestAnimationFrame(step) : resolve();
  requestAnimationFrame(step);
}), count);

function exposeScrollState(html) {
  return once(html, 'function windowRows(node,row){', `
    window.scrollReading={
      state:node=>windowLists.get(node),
      waiting:()=>routeScrollWaiting!==null,
      capture:()=>routeCapture(),
      shown:node=>Array.from(routeScrollers()).includes(node),
    };
    function windowRows(node,row){`);
}

const record = page => page.evaluate(() => navigation.currentEntry.getState()?.scroll);

async function leave(page) {
  await click(page, 'leave');
  await page.getByTestId('detail').waitFor();
  expect(new URL(page.url()).pathname).toBe('/detail');
}

async function back(page, id) {
  await page.goBack();
  await page.getByTestId(id).waitFor({state: 'attached'});
  expect(new URL(page.url()).pathname).toBe('/');
}

const position = (page, id, documentPort = false) => page.getByTestId(id).evaluate((node, documentPort) => {
  const edge = documentPort ? 0 : node.getBoundingClientRect().top + node.clientTop;
  const bottom = documentPort ? innerHeight : edge + node.clientHeight;
  const row = [...node.querySelectorAll('[data-testid^=row-]')].find(row => {
    const rect = row.getBoundingClientRect();
    return rect.bottom > edge && rect.top < bottom;
  });
  return [documentPort ? scrollY : node.scrollTop, row?.dataset.testid,
    row && edge - row.getBoundingClientRect().top];
}, documentPort);

async function measureTo(page, id, index, documentPort = false, begin = 0) {
  for (let i = begin; i <= index; i += 2) {
    await page.getByTestId(id).evaluate((node, [i, documentPort]) => {
      const state = window.scrollReading.state(node);
      const pixel = state.offsetAt(i) + 12;
      if (documentPort) scrollTo(0, pixel + state.rail.getBoundingClientRect().top + scrollY);
      else node.scrollTop = pixel;
    }, [i, documentPort]);
    await frames(page);
  }
}

async function retainedPort(page, control) {
  await measureTo(page, 'list', 12);
  expect(await position(page, 'list')).toEqual([931, 'row-12', 12]);
  const list = page.getByTestId('list');
  await list.evaluate(node => { window.originalPort = node; });
  await click(page, 'collapse');
  await frames(page);
  expect(await list.evaluate(node => [node.clientHeight, window.scrollReading.shown(node)])).toEqual([0, true]);
  await leave(page);
  expect(await list.evaluate(node => [node === window.originalPort, window.scrollReading.shown(node)])).toEqual([true, false]);
  await click(page, 'away-prepend');
  await frames(page);
  await back(page, 'list');
  await frames(page, 6);
  const closed = await list.evaluate(node => {
    const state = window.scrollReading.state(node);
    return {
      retained: node === window.originalPort, height: node.clientHeight, pixel: node.scrollTop,
      waiting: window.scrollReading.waiting(),
      indexed: state.indexed === undefined ? null : state.indexed === state.next,
    };
  });
  expect(closed, 'a retained port with changed rows waits for height').toEqual({
    retained: true, height: 0, pixel: 931, waiting: !control, indexed: control ? null : false,
  });
  await click(page, 'reopen');
  await frames(page, 12);
  expect(await list.evaluate(node => [node === window.originalPort, node.clientHeight,
    window.scrollReading.waiting()])).toEqual([true, 480, false]);
  expect(await position(page, 'list'), 'reopening places the retained row').toEqual([1187, 'row-12', 12]);
}

async function documentPorts(page, side, control) {
  const read = () => Promise.all(['first', 'second'].map(id => position(page, id, true)));
  await measureTo(page, 'first', 10, true);
  expect(await read()).toEqual([[852, 'row-10', 12], [852, 'row-10', 12]]);
  await leave(page);
  if (side !== 'second') await click(page, 'prepend-first');
  if (side !== 'first') await click(page, 'prepend-second');
  if (side === 'both') await click(page, 'prepend-second');
  await frames(page);
  await back(page, 'first');
  await frames(page, 16);
  const saved = (await record(page)).window[1];
  expect(saved).toBe(852);
  const chosen = side === 'second' ? 'second' : 'first';
  const pixel = control ? saved : await page.getByTestId(chosen).evaluate(node => {
    const state = window.scrollReading.state(node);
    return scrollY + state.rail.getBoundingClientRect().top + state.offsetAt(14) + 12;
  });
  const rows = side === 'both' ? (control ? [6, 2] : [10, 6]) : (control ? [6, 10] : [10, 14]);
  if (side === 'second') rows.reverse();
  const positions = await read();
  console.log(JSON.stringify({ check: 'document ports', side, saved, pixel, positions }));
  expect(positions[0][0], 'the first changed sample in recorded order selects the document pixel').toBe(pixel);
  expect(positions.map(([, row]) => row)).toEqual(rows.map(row => 'row-' + row));
  expect(positions[chosen === 'first' ? 0 : 1][2]).toBe(12);
}

async function refusedWrite(page, prepend, control) {
  await measureTo(page, 'list', 8);
  expect(await position(page, 'list')).toEqual([1067, 'row-8', 12]);
  const key = await page.evaluate(() => {
    window.scrollReading.capture();
    return navigation.currentEntry.key;
  });
  const saved = await record(page);
  expect(saved.nodes.some(([, , y]) => y === 1067)).toBe(true);
  await measureTo(page, 'list', 11, false, 11);
  expect(await position(page, 'list')).toEqual([1463, 'row-11', 12]);
  await page.getByTestId('list').evaluate((node, key) => {
    window.departingTable = window.scrollReading.state(node).heights;
    const write = navigation.updateCurrentEntry;
    navigation.updateCurrentEntry = function (options) {
      if (navigation.currentEntry.key !== key || !options.state.scroll) return write.call(this, options);
      navigation.updateCurrentEntry = write;
      try {
        return write.call(this, { state: { ...options.state, uncloneable() {} } });
      } catch (error) {
        window.refusedScrollWrite = [error.name, options.state.scroll.nodes[0][2]];
        throw error;
      }
    };
    window.addEventListener('error', event => {
      if (event.error?.name === 'DataCloneError' && window.refusedScrollWrite) event.preventDefault();
    });
  }, key);
  await leave(page);
  expect(await page.evaluate(key => [
    window.refusedScrollWrite,
    window.departingTable?.leading?.[0] === key,
    window.departingTable?.leading?.[3],
  ], key), 'the refused write leaves its sample beside the earlier record').toEqual(
    [['DataCloneError', 1463], !control, control ? undefined : 1463]);
  if (prepend) await click(page, 'away-prepend');
  await frames(page);
  await back(page, 'list');
  await frames(page, 16);
  expect(await record(page)).toEqual(saved);
  expect(await position(page, 'list'), 'refused capture restores the earlier recorded pixel')
    .toEqual([1067, prepend ? 'row--4' : 'row-8', 12]);
}

export function registerRouteReadings({ engine, withPage, changeDocument }) {
  const control = process.env.EXACT_WINDOW_COMPARE === 'main';
  for (const mode of control ? ['release'] : ['release', 'development']) {
    const run = (selection, journey, seed) => {
      const port = routeReadings.get(selection);
      const suffix = seed ? '-reverse' : '-probe';
      changeDocument(port + '-' + mode + selection, suffix, html => exposeScrollState(seed ? seed(html) : html));
      return withPage(port, mode, journey, selection + suffix);
    };
    for (const side of ['first', 'second', 'both']) test(`F3 document-port prepend ${side}/${mode}`, () =>
      run('-document-ports', page => documentPorts(page, side, control)));
    if (engine !== 'chromium') continue;
    test(`F2 retained port waits for height/${mode}`, () =>
      run('-retained-port', page => retainedPort(page, control)));
    if (!control && mode === 'release') test('F3 seed reverses the recorded document ports', async () => {
      const reverse = html => once(html, 'of saved?.nodes||[]){const node=routeNode(path',
        'of [...saved?.nodes||[]].reverse()){const node=routeNode(path');
      expect(await rejectionMessage(run('-document-ports', page => documentPorts(page, 'both', false), reverse)))
        .toMatch('the first changed sample in recorded order selects the document pixel');
    });
    for (const prepend of [false, true]) test(`F4 refused scroll write prepend=${prepend}/${mode}`, () =>
      run('-refused-write', page => refusedWrite(page, prepend, control)));
  }
}
