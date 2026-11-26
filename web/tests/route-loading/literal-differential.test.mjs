import assert from 'node:assert/strict';
import {test} from 'bun:test';
import {mkdtempSync, readFileSync, rmSync, writeFileSync} from 'node:fs';
import {join, resolve} from 'node:path';
import {suiteBrowser} from '../../../tools/browser/launch.mjs';
import {inBrowser, publicationCLI, publishLiteral} from './literal-browser.mjs';
import {literalInputs} from './literal-generate.mjs';

const root = resolve(import.meta.dir, '../../..');
const reference = process.env.EXACT_ROUTE_LOADING_MAIN;

async function observe(page, errors) {
  const result = await page.evaluate(() => ({
    address: location.pathname + location.search + location.hash,
    text: document.body.innerText,
    scheme: getComputedStyle(document.documentElement).colorScheme,
    sizes: Array.from(document.querySelectorAll('body,body *')).filter(
      node => !['SCRIPT', 'STYLE', 'TEMPLATE'].includes(node.tagName),
    ).map(node => {
      const css = getComputedStyle(node);
      return [node.tagName, node.dataset.testid, css.width, css.height, node.value];
    }),
  }));
  return {...result, errors: [...errors]};
}

async function controls(page) {
  for (const button of await page.getByRole('button').all()) await button.click();
  for (const input of await page.getByRole('textbox').all()) await input.fill('Generated draft');
}

async function links(page) {
  const entries = await page.getByRole('link').evaluateAll(nodes =>
    nodes.map(node => [node.dataset.testid, new URL(node.href).pathname]));
  return entries.filter(([id]) => id);
}

async function follow(page, [id, pathname], routes) {
  await page.getByTestId(id).click({noWaitAfter: true});
  await page.getByTestId('page-' + routes.find(route => route.path === pathname).name).waitFor();
}

async function journey(browser, site, specimen, mode) {
  return inBrowser(browser, site, mode, async ({page, open, errors}) => {
    const observations = {};
    const step = async (key, action) => {
      try {
        await action();
        observations[key] = await observe(page, errors);
        return true;
      } catch (error) {
        observations[key] = {failed: error.name, ...await observe(page, errors)};
        return false;
      }
    };
    for (const route of specimen.routes) {
      errors.length = 0;
      await step('cold ' + route.path, () => open(route.path));
      if (specimen.settings.query) {
        await step('query ' + route.path, () => open(route.path + specimen.settings.query));
        await open(route.path);
      }
      if (await page.getByRole('button').count() + await page.getByRole('textbox').count() === 0) {
        if (specimen.settings.opening !== 'read-only' || route.path !== '/') continue;
      }
      for (const link of await links(page)) {
        const key = route.path + ' → ' + link[1];
        await open(route.path);
        await step(key + ' source controls', () => controls(page));
        if (!await step(key + ' first link', () => follow(page, link, specimen.routes))) continue;
        await step(key + ' destination controls', () => controls(page));
        await step(key + ' first Back', () => page.goBack());
        await step(key + ' first Forward', () => page.goForward());
        const second = await links(page);
        if (second.length) await step(key + ' second link', () => follow(page, second[0], specimen.routes));
        await step(key + ' Back', () => page.goBack());
        await step(key + ' after Back controls', () => controls(page));
        await step(key + ' Forward', () => page.goForward());
        if (new URL(page.url()).pathname === '/') {
          const next = (await links(page))[0];
          if (next) await step(key + ' revisit', () => follow(page, next, specimen.routes));
        }
        await step(key + ' reload', () => page.reload());
        await step(key + ' after reload controls', () => controls(page));
      }
    }
    // Give the later visit its own browser entry without a preceding write.
    const home = specimen.routes[0];
    await open(home.path);
    let moved = 0;
    while (moved < 3) {
      const link = (await links(page))[0];
      if (!link || !await step('visit ' + (moved + 1), () => follow(page, link, specimen.routes))) break;
      moved++;
    }
    if (moved === 3) {
      await step('later visit reload', () => page.reload());
      await step('later visit controls', () => controls(page));
    }
    return observations;
  }, {coarse: specimen.settings.viewport === 'pointer'});
}

function differences(before, after) {
  const report = {};
  for (const step of new Set([...Object.keys(before), ...Object.keys(after)])) {
    const a = before[step], b = after[step];
    const fields = !a || !b ? ['checkpoint'] :
      Object.keys({...a, ...b}).filter(key => !Bun.deepEquals(a[key], b[key]));
    if (fields.length) report[step] = fields;
  }
  return report;
}

const emptyFunction = /function j\d+\([^)]*\)\{return \[\]\}/g;

async function compareMode(browser, main, head, specimen, mode, candidateMode = mode) {
  const before = await journey(browser, main, specimen, mode);
  const after = await journey(browser, head, specimen, candidateMode);
  const routed = differences(before, after);
  if (head.regions && mode === 'without-precommit') {
    const native = await journey(browser, main, specimen, 'native');
    return {routed, native: differences(native, after)};
  }
  return {routed};
}

test('generated literal sites match the routed and native document behavior in Chromium', async () => {
  assert.ok(reference, 'Set EXACT_ROUTE_LOADING_MAIN to the control CLI');
  const candidate = await publicationCLI();
  const work = mkdtempSync(join(root, 'target/literal-differential-'));
  const browser = await suiteBrowser('chromium');
  const rows = [];
  let accepted = 0, seedRun = false;
  try {
    for (const [index, specimen] of Array.from(literalInputs()).entries()) {
      const build = (side, cli, source) => publishLiteral(work, index + '-' + side, source, cli);
      let source = specimen.source();
      if (specimen.settings.path === 'generated') {
        const discovery = build('discover', candidate, source);
        const destination = specimen.routes.at(-1);
        const pathname = discovery.regions?.templates[destination.name];
        assert.ok(pathname, 'the discovery graph must publish its destination template');
        source = specimen.source(pathname);
        destination.path = pathname;
      }
      const main = build('main', reference, source), head = build('head', candidate, source);
      const row = {name: specimen.name, main: main.ok, head: head.ok, admitted: !!head.regions, differences: {}};
      rows.push(row);
      if (!main.ok || !head.ok) {
        row.publication = [main.findings ?? [], head.findings ?? []];
        continue;
      }
      accepted++;
      if (head.regions) {
        row.emptyFunctions = Object.values(head.regions.templates).reduce((sum, path) =>
          sum + [...readFileSync(join(head.out, path), 'utf8').matchAll(emptyFunction)].length, 0);
      }
      for (const mode of ['precommit', 'without-precommit']) {
        const {routed, native} = await compareMode(browser, main, head, specimen, mode);
        row.differences[mode] = routed;
        if (native) row.nativeFallback = native;
      }
      if (row.admitted && specimen.name === 'draft=true') {
        const seed = await compareMode(browser, main, head, specimen, 'without-precommit', 'precommit');
        assert.deepEqual(seed.routed, {}, 'the seed preserves drafts just like the full session');
        assert.ok(Object.keys(seed.native).length, 'the native reference refuses a same-document draft on Back');
        seedRun = true;
      }
    }
  } finally {
    if (process.env.EXACT_LITERAL_DIFFERENTIAL_REPORT) {
      writeFileSync(process.env.EXACT_LITERAL_DIFFERENTIAL_REPORT, JSON.stringify({accepted, rows}, null, 2) + '\n');
    }
    await browser.close();
    rmSync(work, {recursive: true, force: true});
  }
  assert.ok(accepted >= 25, `only ${accepted} generated inputs reached Chromium`);
  assert.ok(rows.some(row => row.admitted), 'a generated input must select the literal door');
  assert.ok(seedRun, 'the native document comparison runs with an edited draft');
  assert.deepEqual(rows.filter(row => !row.main || !row.head || row.emptyFunctions ||
    Object.keys(row.differences.precommit).length ||
    Object.keys(row.admitted ? row.nativeFallback : row.differences['without-precommit']).length), []);
}, 360000);
