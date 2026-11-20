import assert from 'node:assert/strict';
import {copyFileSync, mkdirSync, mkdtempSync, rmSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join, resolve} from 'node:path';
import {suiteBrowser} from '../../../tools/browser/launch.mjs';
import {tool} from '../../../tools/browser/paths.mjs';
import {site} from '../routed-turn-differential/browser.mjs';

const modes = ['development', 'release'];
export const detailBackCheck = 'Detail restores to the origin after a link before its reset frame';
const engines = ['chromium', 'firefox', 'webkit'];

function installProbe() {
  const node = id => document.querySelector(`[data-testid="${id}"]:not([inert] *)`);
  const click = id => node(id).click();
  const read = () => [location.pathname, node('route')?.textContent, scrollY];
  const set = top => scrollTo({top, behavior:'instant'});
  const next = () => new Promise(resolve => requestAnimationFrame(resolve));
  const settle = async () => { await next(); await next(); return read(); };
  function finished(path) {
    return new Promise((resolve, reject) => {
      const timeout = setTimeout(() => {
        navigation.removeEventListener('navigatesuccess', arrived);
        reject(Error(`Navigation to ${path} did not finish`));
      }, 5000);
      function arrived() {
        const view = read();
        if (view[0] !== path || view[1] !== path) return;
        clearTimeout(timeout);
        navigation.removeEventListener('navigatesuccess', arrived);
        resolve(view);
      }
      navigation.addEventListener('navigatesuccess', arrived);
    });
  }
  window.scrollProbe = {node, click, read, set, settle, finished};
}

function at(actual, path, offset) {
  assert.deepEqual(actual, [path, path, offset]);
}

async function savedAddress(page) {
  const {first, departing, other, returned, visits} = await page.evaluate(async () => {
    const {click, read, set, settle} = scrollProbe;
    const visit = () => [navigation.currentEntry.key, navigation.currentEntry.getState().router.stack.at(-1)[0]];
    click('save');
    click('push');
    const first = await settle(), firstVisit = visit();
    set(600);
    const departing = read();
    click('other');
    const other = await settle();
    click('push');
    return {first, departing, other, visits:[firstVisit, visit()], returned:await settle()};
  });
  at(first, '/a', 0);
  at(departing, '/a', 600);
  at(other, '/other', 0);
  assert.notEqual(visits[0][0], visits[1][0], 'the second push creates a browser entry');
  assert.notEqual(visits[0][1], visits[1][1], 'the second push creates a fresh visit');
  return returned;
}

async function linkBeforeReset(page) {
  const {home, detail, commit, linked, order} = await page.evaluate(async () => {
    const {click, read, set, finished, settle} = scrollProbe;
    set(600);
    const home = read(), order = [];
    click('push');
    const detail = read();
    requestAnimationFrame(() => order.push('frame'));
    let commit;
    function entered(event) {
      if (event.navigationType !== 'push' || location.pathname !== '/other') return;
      commit = read();
      order.push('link');
      navigation.removeEventListener('currententrychange', entered);
    }
    navigation.addEventListener('currententrychange', entered);
    const success = finished('/other');
    click('other');
    const linked = await success;
    await settle();
    return {home, detail, commit, linked, order};
  });
  at(home, '/', 600);
  at(detail, '/detail', 600);
  assert.deepEqual(commit, ['/other', '/detail', 600], 'the link commits while Detail still shows Home’s offset');
  assert.deepEqual(linked.slice(0, 2), ['/other', '/other']);
  assert.deepEqual(order, ['link', 'frame'], 'the link commits before the first reset frame');
}

async function returnToTab(page) {
  await linkBeforeReset(page);
  return page.evaluate(() => {
    scrollProbe.click('home');
    return scrollProbe.settle();
  });
}

async function backToDetail(page) {
  await linkBeforeReset(page);
  const captured = await page.evaluate(() => navigation.entries()
    .findLast(entry => new URL(entry.url).pathname === '/detail')
    ?.getState()?.scroll?.window?.[1]);
  await page.goBack();
  const returned = await page.evaluate(() => scrollProbe.settle());
  assert.deepEqual(returned.slice(0, 2), ['/detail', '/detail']);
  if (returned[2] !== 0) {
    assert.equal(captured, 600, 'the pre-reset departure records Home’s offset on Detail');
    at(returned, '/detail', 600);
  }
  return returned;
}

async function narrowSplit(page) {
  await page.evaluate(async () => {
    const frame = document.createElement('iframe');
    Object.assign(frame, {name:'split', width:'900', height:'700', src:'/'});
    frame.style.border = '0';
    const loaded = new Promise((resolve, reject) => {
      const timeout = setTimeout(() => reject(Error('The split iframe did not load')), 5000);
      frame.addEventListener('load', () => { clearTimeout(timeout); resolve(); }, {once:true});
    });
    document.body.append(frame);
    await loaded;
  });
  const trace = await page.frame({name:'split'}).evaluate(async () => {
    const {click, node, read, settle} = scrollProbe;
    await settle();
    click('detail');
    await settle();
    const original = node('detail-scroll');
    original.scrollTop = 250;
    const detail = original.scrollTop;
    click('next');
    const next = await settle(), detached = !original.isConnected;

    const breakpoint = matchMedia('(min-width: 900px)'), wide = breakpoint.matches;
    let receipt;
    navigation.addEventListener('currententrychange', function arrived(event) {
      if (event.navigationType !== 'traverse') return;
      navigation.removeEventListener('currententrychange', arrived);
      const pane = node('detail-scroll');
      const recorded = navigation.currentEntry.getState()?.scroll?.nodes;
      receipt = [read()[0], pane.scrollTop, breakpoint.matches, recorded?.some(row => row[2] === 250)];
      frameElement.width = '899';
      frameElement.getBoundingClientRect();
      receipt.push(innerWidth, breakpoint.matches, pane.scrollTop);
    });
    await navigation.back().finished;
    const settled = await settle();
    return {detail, next, detached, wide, receipt, settled, pane:node('detail-scroll').scrollTop};
  });
  assert.equal(trace.detail, 250);
  assert.equal(trace.next[0], '/next');
  assert.equal(trace.detached, true);
  assert.equal(trace.wide, true);
  assert.deepEqual(trace.receipt, ['/detail', 0, true, true, 899, false, 0],
    'Back recreates the detail pane at zero and the viewport narrows before restoration');
  assert.deepEqual(trace.settled.slice(0, 2), ['/detail', '/detail']);
  return trace.pane;
}

async function manualBack(page) {
  const before = await page.evaluate(async () => {
    const {click, read, set, settle} = scrollProbe;
    history.scrollRestoration = 'manual';
    click('home');
    await settle();
    set(600);
    return read();
  });
  at(before, '/', 600);
  await page.goBack();
  const {traversed, mode, home, returned} = await page.evaluate(async () => {
    const {click, read, settle} = scrollProbe;
    await settle();
    await new Promise(resolve => setTimeout(resolve, 0));
    const traversed = read(), mode = history.scrollRestoration;
    click('home');
    const home = read();
    click('other');
    return {traversed, mode, home, returned:await settle()};
  });
  assert.equal(mode, 'manual');
  assert.deepEqual(traversed.slice(0, 2), ['/other', '/other']);
  assert.deepEqual(home.slice(0, 2), ['/', '/']);
  return returned;
}

async function nestedTabChanges(page) {
  const {before, nested, outer, detached, returned} = await page.evaluate(async () => {
    const {click, node, read, set, settle} = scrollProbe;
    const input = node('field');
    input.focus({preventScroll:true});
    if (document.activeElement !== input) throw Error('The field did not receive focus');
    set(600);
    const before = read(), nested = [];
    let patch = true;
    input.addEventListener('blur', event => {
      nested.push([patch, event.isTrusted]);
      click('b');
      nested.push(read().slice(0, 2));
      click('c');
      nested.push(read().slice(0, 2));
    }, {once:true});
    click('outer');
    patch = false;
    const outer = read(), detached = !input.isConnected;
    await settle();
    click('b');
    return {before, nested, outer, detached, returned:await settle()};
  });
  at(before, '/', 600);
  assert.deepEqual(nested, [[true, true], ['/b', '/b'], ['/c', '/c']], 'removal blur nests two tab changes in the patch');
  assert.deepEqual(outer.slice(0, 2), ['/c', '/c']);
  assert.equal(detached, true);
  return returned;
}

async function windowLink(page) {
  const {home, other, finished, returned} = await page.evaluate(async () => {
    const {click, read, set, settle, finished} = scrollProbe;
    set(600);
    const home = read();
    click('other');
    const other = await settle();
    const success = finished('/');
    click('home-link');
    return {home, other, finished:await success, returned:await settle()};
  });
  at(home, '/', 600);
  at(other, '/other', 0);
  assert.deepEqual(finished.slice(0, 2), ['/', '/']);
  return returned;
}

async function tabOwned(page) {
  const {initial, home, other, mounted, hidden, same, returned, pane} = await page.evaluate(async () => {
    const {click, node, read, set, settle} = scrollProbe;
    const scroller = node('tab-scroll');
    scroller.scrollTop = 600;
    const initial = scroller.scrollTop;
    set(600);
    const home = read();
    click('other');
    const other = await settle(), mounted = scroller.isConnected;
    const hidden = !!scroller.closest('[inert],[hidden]') || getComputedStyle(scroller).visibility === 'hidden';
    click('home');
    const returned = await settle();
    return {initial, home, other, mounted, hidden, same:node('tab-scroll') === scroller, returned, pane:scroller.scrollTop};
  });
  assert.equal(initial, 600);
  at(home, '/', 600);
  at(other, '/other', 0);
  assert.equal(mounted, true, 'the scroller stays mounted');
  assert.equal(hidden, true, 'the departing tab is hidden');
  assert.equal(same, true);
  at(returned, '/', 0);
  return pane;
}

// The seed changes only the final expected offset, after the journey and its setup assertions.
const journeys = [
  ['saved-same-address', '/', savedAddress, '/a', 0],
  ['link-before-reset', '/', returnToTab, '/detail', 0],
  ['split-narrow-before-restore', '/', narrowSplit, null, 250],
  ['manual-window-back', '/other', manualBack, '/other', 0],
  ['blur-two-tabs', '/', nestedTabChanges, '/b', 0],
  ['window-link-home', '/', windowLink, '/', 0],
  ['tab-owned', '/', tabOwned, null, 600],
];

export function scrollOwnershipTests({test, afterAll}) {
  let root, host;
  const browsers = new Map();
  afterAll(async () => {
    for (const browser of browsers.values()) await (await browser).close();
    host?.close();
    if (root) rmSync(root, {recursive:true, force:true});
  });

  function publish() {
    const repo = resolve(import.meta.dir, '../../..');
    const exact = tool(repo, 'exact', ['-p', 'exact-cli', '--bin', 'exact']);
    root = mkdtempSync(join(tmpdir(), 'exact-scroll-ownership-'));
    for (const [fixture] of journeys) {
      const app = join(root, fixture);
      mkdirSync(app);
      copyFileSync(join(import.meta.dir, 'history-app.json'), join(app, 'app.json'));
      copyFileSync(join(import.meta.dir, 'scroll-ownership', fixture + '.contract'), join(app, 'app.contract'));
      for (const mode of modes) {
        const command = [exact, '--static-web', 'build', app, '--out', join(root, 'sites', fixture, mode)];
        if (mode === 'development') command.push('--dev');
        const result = Bun.spawnSync(command);
        assert.equal(result.exitCode, 0, result.stdout.toString() + result.stderr.toString());
      }
    }
    host = site(root);
  }

  function register(name, fixture, entry, journey, path, expected, engine, mode) {
    test(`scroll ownership ${name}/${engine}/${mode}`, async () => {
      if (!host) publish();
      if (!browsers.has(engine)) browsers.set(engine, suiteBrowser(engine));
      const context = await (await browsers.get(engine)).newContext({viewport:{width:1100, height:850}});
      const served = host.open({fixture, mode, entry});
      const page = await context.newPage();
      const errors = [];
      page.on('pageerror', error => errors.push(error.message));
      try {
        await page.addInitScript(installProbe);
        assert.equal((await page.goto(served.url)).status(), 200);
        await page.evaluate(() => scrollProbe.settle());
        const result = await journey(page);
        assert.deepEqual(errors, []);
        assert.deepEqual(host.failures, []);
        if (path) assert.deepEqual(result.slice(0, 2), [path, path]);
        const offset = path ? result[2] : result;
        const seed = name !== 'back-to-detail' && process.env.EXACT_SCROLL_OWNERSHIP_SEED === '1';
        const reason = name === 'back-to-detail' ? detailBackCheck : 'the settled scroll position matches its owner';
        assert.equal(offset, seed ? expected + 1 : expected, reason);
      } finally {
        served.close();
        await context.close();
      }
    }, 30_000);
  }
  for (const engine of engines) {
    for (const mode of modes) {
      for (const [fixture, entry, journey, path, expected] of journeys) {
        if (fixture === 'blur-two-tabs' && engine !== 'chromium') continue;
        register(fixture, fixture, entry, journey, path, expected, engine, mode);
      }
      register('back-to-detail', 'link-before-reset', '/', backToDetail, '/detail', 0, engine, mode);
    }
  }
}
