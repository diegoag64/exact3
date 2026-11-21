import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import {join} from 'node:path';
import {once} from '../../support/differential.mjs';

export async function coldLinkPlacement(page, {dir, regions}) {
  assert.ok(regions?.templates.item, 'the first link needs a deferred template and continuation');
  const transfers = new Set();
  await page.route('**/regions/*.js', route => {
    const path = new URL(route.request().url()).pathname;
    transfers.add(path);
    return route.fulfill({path:join(dir, path), contentType:'text/javascript'});
  });
  const trace = await page.evaluate(async () => {
    const {click, node, set, hold, release, settle, placementFrames} = scrollProbe;
    const pane = node('pane'), offsets = () => [scrollY, pane.scrollTop];
    set(600);
    pane.scrollTop = 320;
    const before = offsets(), frames = placementFrames();
    const finished = new Promise((resolve, reject) => {
      const timeout = setTimeout(() => reject(Error('The deferred first link did not finish')), 5000);
      navigation.addEventListener('navigatesuccess', () => {
        clearTimeout(timeout);
        resolve(offsets());
      }, {once:true});
    });
    hold();
    click('open');
    const task = await finished;
    const path = location.pathname, screen = node('item')?.textContent;
    const beforeMount = !!node('late-pane');
    click('increment');
    const late = node('late-pane');
    late.scrollTop = 250;
    const placed = late.scrollTop;
    release();
    await settle();
    return {before, task, path, screen, beforeMount, placed, settled:[...offsets(), late.scrollTop],
      frames:placementFrames()-frames, samePane:node('pane') === pane};
  });
  assert.ok(transfers.has(regions.continuation) && transfers.has(regions.templates.item),
    'the first link installs the continuation and loads its destination');
  assert.deepEqual([trace.path,trace.screen], ['/items/one','Item']);
  assert.deepEqual(trace.before, [600,320]);
  assert.deepEqual(trace.task, [0,0], 'the first link places the window and shared pane in the task');
  assert.deepEqual([trace.beforeMount,trace.placed,trace.samePane], [false,250,true]);
  return [trace.settled, trace.frames > 0];
}

export function publishUnsplit(root, fixture) {
  const name = fixture + '-full';
  const app = join(root, fixture), out = join(root, 'sites', name, 'release');
  const result = Bun.spawnSync(['cargo', 'test', '-q', '-p', 'exact-static-web', '--test',
    'cold-entries', 'route_loading_publication', '--', '--ignored', '--exact'], {
    env:{...Bun.env, CARGO_INCREMENTAL:'0', EXACT_ROUTE_LOADING_BUILD:JSON.stringify([app, out, false, false])},
  });
  assert.equal(result.exitCode, 0, result.stdout.toString() + result.stderr.toString());
  return name;
}

export async function fragmentHandoff(page, publication, seed) {
  if (publication) await page.route('**/regions/*.js', route => {
    const path = new URL(route.request().url()).pathname;
    const file = join(publication.dir, path);
    if (!seed || path !== publication.regions.continuation)
      return route.fulfill({path:file, contentType:'text/javascript'});
    const body = once(readFileSync(file, 'utf8'), 'regionState.entry||location.pathname+location.search,true)',
      'regionState.entry||location.pathname+location.search+location.hash,true)');
    return route.fulfill({body, contentType:'text/javascript'});
  });
  const step = await page.evaluate(async () => {
    await navigation.navigate('#stay').finished;
    const entry = navigation.currentEntry;
    const result = await new Promise((resolve, reject) => {
      const timeout = setTimeout(() => reject(Error('The first routed link did not settle')), 5000);
      const settle = result => { clearTimeout(timeout); resolve(result); };
      navigation.addEventListener('navigatesuccess', () => settle({}), {once:true});
      navigation.addEventListener('navigateerror', ({error}) => {
        settle({refusal:[error?.reason, error?.detail]});
      }, {once:true});
      scrollProbe.click('open');
    });
    return {...result, entry:entry.key};
  });
  if (step.refusal) return {refusal:step.refusal};
  const addresses = [], screens = [];
  const record = async id => {
    addresses.push(await page.evaluate(() => location.pathname + location.search + location.hash));
    screens.push(await page.getByTestId(id).textContent({timeout:5000}));
  };
  const fragment = await page.evaluate(key =>
    navigation.entries().find(entry => entry.key === key)?.getState()?.router?.stack.at(-1)?.[5] ?? null, step.entry);
  await record('item');
  await page.goBack({timeout:5000});
  await record('open');
  await page.goForward({timeout:5000});
  await record('item');
  return {addresses, screens, fragment};
}
