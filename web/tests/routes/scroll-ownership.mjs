import assert from 'node:assert/strict';
import {isDeepStrictEqual} from 'node:util';
import {copyFileSync, mkdirSync, mkdtempSync, rmSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join, resolve} from 'node:path';
import {suiteBrowser} from '../../../tools/browser/launch.mjs';
import {tool} from '../../../tools/browser/paths.mjs';
import {site} from '../routed-turn-differential/browser.mjs';

const modes = ['development', 'release'];
const detailBackCheck = 'Detail restores to the origin after a link before its reset frame';
const engines = ['chromium', 'firefox', 'webkit'];

function installProbe() {
  const request = window.requestAnimationFrame.bind(window);
  const cancel = window.cancelAnimationFrame.bind(window);
  const pending = new Map();
  let holding = false, nextId = 0;
  function schedule(id, frame) {
    frame.nativeId = request(function (time) {
      pending.delete(id);
      frame.callback.call(this, time);
    });
  }
  window.requestAnimationFrame = callback => {
    const id = ++nextId, frame = {callback};
    pending.set(id, frame);
    if (!holding) schedule(id, frame);
    return id;
  };
  window.cancelAnimationFrame = id => {
    const frame = pending.get(id);
    if (frame?.nativeId !== undefined) cancel(frame.nativeId);
    pending.delete(id);
  };
  // A departure can cross browser tasks while its arrival frame must still be pending.
  function hold() {
    holding = true;
    for (const frame of pending.values()) {
      if (frame.nativeId !== undefined) cancel(frame.nativeId);
      frame.nativeId = undefined;
    }
  }
  function release() {
    if (!holding) return;
    holding = false;
    for (const [id, frame] of pending) schedule(id, frame);
  }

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
  function countWindowWrites() {
    const native = window.scrollTo.bind(window);
    const calls = [];
    window.scrollTo = (...args) => { calls.push(args); native(...args); };
    return calls;
  }
  window.scrollProbe = {node, click, read, set, settle, finished, hold, release, countWindowWrites,
    browserFrame: () => new Promise(resolve => request(resolve))};
}

function releaseAndSettle(frame) {
  return frame.evaluate(() => {
    scrollProbe.release();
    return scrollProbe.settle();
  });
}

function at(actual, path, offset) {
  assert.deepEqual(actual, [path, path, offset]);
}

async function readWindow(page, seed) {
  await releaseAndSettle(page);
  return page.evaluate(seed => {
    if (seed) scrollProbe.set(1);
    return scrollProbe.read();
  }, seed);
}

async function savedAddress(page, seed) {
  const {first, departing, other, returned, visits} = await page.evaluate(async seed => {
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
    await settle();
    if (seed) set(1);
    return {first, departing, other, visits:[firstVisit, visit()], returned:read()};
  }, seed);
  at(first, '/a', 0);
  at(departing, '/a', 600);
  at(other, '/other', 0);
  assert.notEqual(visits[0][0], visits[1][0], 'the second push creates a browser entry');
  assert.notEqual(visits[0][1], visits[1][1], 'the second push creates a fresh visit');
  return returned;
}

async function linkBeforeReset(page) {
  const {home, detail, commit, linked, order} = await page.evaluate(async () => {
    const {click, read, set, finished, hold} = scrollProbe;
    set(600);
    const home = read(), order = scrollProbe.order = [];
    hold();
    click('push');
    const detail = read();
    requestAnimationFrame(() => order.push('frame'));
    cancelAnimationFrame(requestAnimationFrame(() => order.push('cancelled')));
    requestAnimationFrame(() => order.push('next'));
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
    return {home, detail, commit, linked, order:[...order]};
  });
  at(home, '/', 600);
  assert.deepEqual(detail.slice(0, 2), ['/detail', '/detail']);
  assert.deepEqual(commit.slice(0, 2), ['/other', '/detail'], 'the link commits while Detail is mounted');
  assert.deepEqual(linked.slice(0, 2), ['/other', '/other']);
  assert.deepEqual(order, ['link'], 'the link commits before the first reset frame');
  await releaseAndSettle(page);
  assert.deepEqual(await page.evaluate(() => scrollProbe.order), ['link', 'frame', 'next'],
    'the hold releases callbacks in order and skips a cancelled callback');
}

async function returnToTab(page, seed) {
  await linkBeforeReset(page);
  return page.evaluate(async seed => {
    scrollProbe.click('home');
    await scrollProbe.settle();
    if (seed) scrollProbe.set(1);
    return scrollProbe.read();
  }, seed);
}

async function backToDetail(page) {
  await linkBeforeReset(page);
  await page.goBack();
  return page.evaluate(() => scrollProbe.settle());
}

async function narrowSplit(page, seed) {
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
  const frame = page.frame({name:'split'});
  const trace = await frame.evaluate(async () => {
    const {click, node, read, settle, hold} = scrollProbe;
    await settle();
    click('detail');
    await settle();
    const original = node('detail-scroll');
    original.scrollTop = 250;
    const detail = original.scrollTop;
    click('next');
    const next = await settle(), detached = !original.isConnected;

    const breakpoint = matchMedia('(min-width: 900px)'), wide = breakpoint.matches;
    const arrived = new Promise(resolve => {
      navigation.addEventListener('currententrychange', function changed(event) {
        if (event.navigationType !== 'traverse') return;
        navigation.removeEventListener('currententrychange', changed);
        const pane = node('detail-scroll');
        const recorded = navigation.currentEntry.getState()?.scroll?.nodes;
        const receipt = [read()[0], pane.scrollTop, breakpoint.matches, recorded?.some(row => row[2] === 250)];
        frameElement.width = '899';
        frameElement.getBoundingClientRect();
        resolve([...receipt, innerWidth, breakpoint.matches, pane.scrollTop]);
      });
    });
    hold();
    const back = navigation.back();
    const [receipt] = await Promise.all([arrived, back.finished]);
    return {detail, next, detached, wide, receipt};
  });
  assert.equal(trace.detail, 250);
  assert.equal(trace.next[0], '/next');
  assert.equal(trace.detached, true);
  assert.equal(trace.wide, true);
  assert.deepEqual(trace.receipt, ['/detail', 0, true, true, 899, false, 0],
    'Back recreates the detail pane at zero and the viewport narrows before restoration');
  assert.deepEqual((await releaseAndSettle(frame)).slice(0, 2), ['/detail', '/detail']);
  return frame.evaluate(seed => {
    const pane = scrollProbe.node('detail-scroll');
    if (seed) pane.scrollTop = 0;
    return pane.scrollTop;
  }, seed);
}

async function manualBack(page, seed) {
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
  const {traversed, mode, home} = await page.evaluate(async () => {
    const {click, read, settle, hold} = scrollProbe;
    await settle();
    const traversed = read(), mode = history.scrollRestoration;
    hold();
    click('home');
    const home = read();
    click('other');
    return {traversed, mode, home};
  });
  assert.equal(mode, 'manual');
  assert.deepEqual(traversed.slice(0, 2), ['/other', '/other']);
  assert.deepEqual(home.slice(0, 2), ['/', '/']);
  return readWindow(page, seed);
}

async function nestedTabChanges(page, seed) {
  const {before, nested, outer, detached} = await page.evaluate(() => {
    const {click, node, read, set, hold} = scrollProbe;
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
    hold();
    click('outer');
    patch = false;
    const outer = read(), detached = !input.isConnected;
    return {before, nested, outer, detached};
  });
  at(before, '/', 600);
  assert.deepEqual(nested, [[true, true], ['/b', '/b'], ['/c', '/c']], 'removal blur nests two tab changes in the patch');
  assert.deepEqual(outer.slice(0, 2), ['/c', '/c']);
  assert.equal(detached, true);
  await releaseAndSettle(page);
  await page.evaluate(() => scrollProbe.click('b'));
  return readWindow(page, seed);
}

async function windowLink(page, seed) {
  const {home, other, finished} = await page.evaluate(async () => {
    const {click, read, set, settle, finished} = scrollProbe;
    set(600);
    const home = read();
    click('other');
    const other = await settle();
    const success = finished('/');
    click('home-link');
    return {home, other, finished:await success};
  });
  at(home, '/', 600);
  at(other, '/other', 0);
  assert.deepEqual(finished.slice(0, 2), ['/', '/']);
  return readWindow(page, seed);
}

async function tabOwned(page, seed) {
  const {initial, home, other, mounted, hidden, same, returned, pane} = await page.evaluate(async seed => {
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
    if (seed) scroller.scrollTop = 0;
    return {initial, home, other, mounted, hidden, same:node('tab-scroll') === scroller, returned, pane:scroller.scrollTop};
  }, seed);
  assert.equal(initial, 600);
  at(home, '/', 600);
  at(other, '/other', 0);
  assert.equal(mounted, true, 'the scroller stays mounted');
  assert.equal(hidden, true, 'the departing tab is hidden');
  assert.equal(same, true);
  at(returned, '/', 0);
  return pane;
}

function departureTrace(arrive, leave, from, destination) {
  return async page => {
    const trace = await page.evaluate(async ({arrive, leave, from}) => {
      const {click, node, read, set, settle, finished, hold} = scrollProbe;
      history.scrollRestoration = 'manual';
      if (from === '/detail') { click('push'); await settle(); }
      set(600);
      node('shared-scroll').scrollTop = 320;
      const source = [...read(), node('shared-scroll').scrollTop];
      hold();
      click(arrive);
      const arrival = [...read(), node('shared-scroll').scrollTop];
      const key = navigation.currentEntry.key;
      const success = leave === 'other' ? finished('/other') : null;
      click(leave);
      if (success) await success;
      const record = navigation.entries().find(entry => entry.key === key).getState().scroll;
      return {source, arrival, key, offsets:[record.window[1], record.nodes[0][2]]};
    }, {arrive, leave, from});
    assert.deepEqual(trace.source, [from, from, 600, 320], 'the source scrolls before departure');
    assert.deepEqual(trace.arrival.slice(0, 2), [destination, destination], 'the departing screen publishes before the held frame');
    await releaseAndSettle(page);
    return backOffsets(page, trace.key, destination, trace.offsets);
  };
}

async function backOffsets(page, key, destination, recorded) {
  const trace = await page.evaluate(async () => {
    await navigation.back().finished;
    const view = await scrollProbe.settle();
    return {view, pane:scrollProbe.node('shared-scroll').scrollTop, key:navigation.currentEntry.key};
  });
  assert.equal(trace.key, key, 'Back returns to the departing entry');
  assert.deepEqual(trace.view.slice(0, 2), [destination, destination]);
  const offsets = [trace.view[2], trace.pane];
  assert.deepEqual(offsets, recorded, 'Back restores both recorded offsets');
  return offsets;
}

async function departBeforeRestore(page) {
  const trace = await page.evaluate(async () => {
    const {click, node, read, set, settle, hold} = scrollProbe;
    history.scrollRestoration = 'manual';
    click('push');
    await settle();
    set(600);
    node('shared-scroll').scrollTop = 320;
    const entry = navigation.currentEntry;
    click('next');
    await settle();
    const offsets = () => {
      const {window, nodes} = entry.getState().scroll;
      return [window[1], nodes[0][2]];
    };
    const saved = offsets();
    hold();
    await navigation.back().finished;
    const before = [...read(), node('shared-scroll').scrollTop];
    click('other-tab');
    return {saved, before, after:offsets(), key:entry.key};
  });
  assert.deepEqual(trace.saved, [600, 320], 'the entry has both offsets before traversal');
  assert.deepEqual(trace.before.slice(0, 2), ['/detail', '/detail'], 'the traversal publishes before the held frame');
  await releaseAndSettle(page);
  return backOffsets(page, trace.key, '/detail', trace.after);
}

async function retainedBeforeRestore(page, seed) {
  const trace = await page.evaluate(async seed => {
    const {click, node, settle, hold, release} = scrollProbe;
    history.scrollRestoration = 'manual';
    click('detail');
    await settle();
    click('next');
    await settle();
    const list = node('list-scroll');
    list.scrollTop = 500;
    hold();
    await navigation.back().finished;
    const entry = navigation.currentEntry;
    const before = [node('list-scroll').scrollTop, node('detail-scroll').scrollTop];
    if (seed) list.scrollTop = 250;
    click('other');
    const saved = entry.getState().scroll.nodes.map(row => row[2]);
    const detached = !list.isConnected;
    release();
    await settle();
    await navigation.back().finished;
    await settle();
    return {before, saved, detached, returned:[node('list-scroll').scrollTop,node('detail-scroll').scrollTop]};
  }, seed);
  assert.deepEqual(trace.before, [500, 0], 'the retained list is live while Detail waits at the origin');
  assert.equal(trace.detached, true, 'the other tab unmounts the list');
  assert.deepEqual(trace.returned, trace.saved, 'Back restores both recorded split offsets');
  return trace.returned;
}

function fieldStatus() {
  const node = document.activeElement, box = node.getBoundingClientRect();
  return [node.dataset.testid === 'offscreen', box.top >= 0 && box.bottom <= innerHeight];
}

async function keyboardBeforeReset(page, seed, followLink = true) {
  await page.evaluate(() => {
    const {click, node, hold} = scrollProbe;
    history.scrollRestoration = 'manual';
    hold();
    click('push');
    node('before-field').focus({preventScroll:true});
  });
  await page.keyboard.press('Tab');
  await page.evaluate(() => scrollProbe.browserFrame());
  assert.deepEqual(await page.evaluate(fieldStatus), [true, true], 'Tab brings the off-screen control into view before placement');
  await page.evaluate(async ({seed, followLink}) => {
    const {click, set, settle, release, finished} = scrollProbe;
    if (followLink) {
      const other = finished('/other');
      click('other');
      await other;
    }
    release();
    await settle();
    if (followLink) {
      await navigation.back().finished;
      await settle();
    }
    if (seed) set(0);
  }, {seed, followLink});
  return page.evaluate(fieldStatus);
}

async function jumpBeforeRestore(page, seed) {
  const trace = await page.evaluate(async seed => {
    const {click, node, set, settle, hold, release} = scrollProbe;
    history.scrollRestoration = 'manual';
    click('detail');
    await settle();
    click('next');
    await settle();
    node('pane-next').scrollTop = 340;
    set(600);
    const entry = navigation.currentEntry;
    const old = entry.getState().router.stack.at(-1)[0];
    await navigation.traverseTo(navigation.entries().at(0).key).finished;
    await settle();
    hold();
    await navigation.traverseTo(entry.key).finished;
    const fresh = entry.getState().router.stack.at(-1)[0];
    const pane = node('pane-next'), path = [];
    for (let from = pane; from?.dataset.k; from = from.parentElement) path.unshift(from.dataset.k);
    const update = navigation.updateCurrentEntry;
    if (seed) navigation.updateCurrentEntry = function ({state}) {
      if (state.scroll?.visit === fresh) state = {...state, scroll:{...state.scroll, visit:old}};
      return update.call(this, {state});
    };
    click('other');
    if (seed) navigation.updateCurrentEntry = update;
    const saved = entry.getState().scroll;
    release();
    await settle();
    await navigation.back().finished;
    await settle();
    return {old, fresh, saved, path, returned:[scrollY,node('pane-next').scrollTop]};
  }, seed);
  assert.notEqual(trace.old, trace.fresh, 'the Forward jump creates a fresh visit');
  assert.deepEqual(trace.saved.nodes[0][0], trace.path, 'the departure records the current pane path');
  assert.deepEqual(trace.returned, [trace.saved.window[1], trace.saved.nodes[0][2]], 'Back restores the recreated entry');
  return [trace.saved.visit === trace.fresh, ...trace.returned];
}

function unchangedBeforeReset(abort) {
  return async (page, seed) => {
    const trace = await page.evaluate(async ({abort, seed}) => {
      const {click, node, read, set, hold, release, settle} = scrollProbe;
      set(600);
      node('shared-scroll').scrollTop = 320;
      hold();
      click(abort ? 'push' : 'other-tab');
      const snapshot = () => ({
        view:read(), pane:node('shared-scroll').scrollTop,
        keys:navigation.entries().map(entry => entry.key), current:navigation.currentEntry.key,
      });
      const before = snapshot();
      let cancelled = false;
      if (abort) {
        navigation.addEventListener('navigate', event => {
          event.preventDefault();
          cancelled = event.defaultPrevented;
        }, {once:true});
      }
      click(abort ? 'other' : 'replace');
      if (seed) {
        set(0);
        node('shared-scroll').scrollTop = 0;
      }
      const after = snapshot();
      release();
      await settle();
      return {before, after, cancelled, settled:[scrollY,node('shared-scroll').scrollTop]};
    }, {abort, seed});
    const path = abort ? '/detail' : '/other';
    assert.equal(trace.cancelled, abort);
    at(trace.before.view, path, 600);
    assert.equal(trace.before.pane, 320);
    assert.deepEqual(trace.settled, [0, 0], 'the pending placement still runs after the refusal');
    assert.deepEqual(trace.after.keys, trace.before.keys, 'the refused departure keeps the history keys');
    assert.equal(trace.after.current, trace.before.current, 'the refused departure keeps the current entry');
    return [...trace.after.view, trace.after.pane];
  };
}

async function tabInsideReceipt(page, seed) {
  const trace = await page.evaluate(async seed => {
    const {click, node, read, set, settle, hold, release, countWindowWrites} = scrollProbe;
    history.scrollRestoration = 'manual';
    click('push');
    await settle();
    set(600);
    node('shared-scroll').scrollTop = 320;
    click('next');
    await settle();
    set(400);
    const writes = countWindowWrites();
    const selected = new Promise(resolve => {
      const observer = new MutationObserver(() => {
        if (read().slice(0, 2).every(path => path === '/other')) {
          observer.disconnect();
          resolve();
        }
      });
      observer.observe(document.body, {childList:true, characterData:true, subtree:true});
    });
    let receipt;
    navigation.addEventListener('currententrychange', function arrived(event) {
      if (event.navigationType !== 'traverse') return;
      navigation.removeEventListener('currententrychange', arrived);
      receipt = read();
      click('other-tab');
    });
    hold();
    await navigation.back().finished.catch(error => {
      if (error.name !== 'AbortError' || !receipt) throw error;
    });
    await selected;
    const before = [scrollY, writes.length];
    release();
    await settle();
    if (seed) scrollTo({top:0,behavior:'instant'});
    return {receipt, before, after:read(), pane:node('shared-scroll').scrollTop, writes:writes.length};
  }, seed);
  at(trace.receipt, '/detail', 400);
  assert.deepEqual(trace.before, [400, 0], 'no app window write runs while Back’s frames are held');
  at(trace.after, '/other', 0);
  assert.equal(trace.pane, 0);
  return trace.writes;
}

const split = 'split-narrow-before-restore';
const departures = 'departures-before-placement';
const keyboard = 'keyboard-before-reset';
const asserted = [
  // name, fixture, cold entry, journey, expected, assertion, seeded result
  ['saved-same-address', 'saved-same-address', '/', savedAddress, ['/a','/a',0], 'a fresh visit at the same address starts at the origin', ['/a','/a',1]],
  ['link-before-reset', 'link-before-reset', '/', returnToTab, ['/detail','/detail',0], 'the returning tab starts at the origin after the held link', ['/detail','/detail',1]],
  [split, split, '/', narrowSplit, 250, 'narrowing before placement preserves the detail offset', 0],
  ['manual-window-back', 'manual-window-back', '/other', manualBack, ['/other','/other',0], 'manual Back and the next tab changes settle at the origin', ['/other','/other',1]],
  ['blur-two-tabs', 'blur-two-tabs', '/', nestedTabChanges, ['/b','/b',0], 'the tab revisited after nested blur starts at the origin', ['/b','/b',1]],
  ['window-link-home', 'window-link-home', '/', windowLink, ['/','/',0], 'a new entry through the Home link starts at the origin', ['/','/',1]],
  ['tab-owned', 'tab-owned', '/', tabOwned, 600, 'the returning tab preserves its own scroller', 0],
  ['retained-before-restore', split, '/', retainedBeforeRestore, [500,0], 'Back restores the live list and untouched detail', [250,0]],
  ['keyboard-link-back', keyboard, '/', keyboardBeforeReset, [true,true], 'Back focuses the tabbed-to control in view', [true,false]],
  ['jump-before-restore', 'jump-before-restore', '/', jumpBeforeRestore, [true,0,0], 'the recreated visit owns the departure record at the origin', [false,0,0]],
  ['refuse-before-reset', departures, '/', unchangedBeforeReset(false), ['/other','/other',600,320], 'a refused replacement leaves the live offsets', ['/other','/other',0,0]],
  ['abort-before-reset', departures, '/', unchangedBeforeReset(true), ['/detail','/detail',600,320], 'a cancelled link leaves the live offsets', ['/detail','/detail',0,0]],
  ['tab-inside-back-receipt', departures, '/', tabInsideReceipt, 1, 'the tab selected inside Back uses one window write', 2],
];

const placementChecks = [
  // Name, fixture, journey, intended result, assertion, observed result.
  ['back-to-detail', 'link-before-reset', backToDetail, ['/detail','/detail',0], detailBackCheck, ['/detail','/detail',600]],
  ...[
    ['push-then-link', 'push', 'other', '/', '/detail'],
    ['tab-then-tab', 'other-tab', 'home', '/', '/other'],
    ['tab-then-push', 'other-tab', 'next', '/', '/other'],
    ['replace-then-link', 'replace', 'other', '/detail', '/replacement'],
    ['two-pushes', 'push', 'next', '/', '/detail'],
  ].flatMap(([name, ...steps]) => {
    const journey = departureTrace(...steps);
    return ['window', 'pane'].map((target, axis) => [
      `${name}-${target}`, departures, async page => (await journey(page))[axis], 0,
      `${name} resets the ${target} before its next departure`, [600,320][axis],
    ]);
  }),
  ['depart-before-restore', departures, departBeforeRestore, [600,320], 'Back restores the saved window and shared scroller after an early departure', [0,0]],
  ['keyboard-no-departure', keyboard, page => keyboardBeforeReset(page, false, false), [true,true], 'the reset leaves the tabbed-to control in view', [true,false]],
];

const label = (name, engine, mode) => `scroll ownership ${name}/${engine}/${mode}`;
export function scrollOwnershipAwaited(rows) {
  const assertions = new Map(placementChecks.map(([name, , , , assertion]) => [name, assertion]));
  return Object.fromEntries(rows.flatMap(([id, name]) => {
    assert.ok(assertions.has(name), `unknown awaited scroll ownership journey ${name}`);
    return engines.flatMap((engine, index) => modes.map((mode, leg) =>
      [label(name, engine, mode), [id + 2 * index + leg, assertions.get(name)]]));
  }));
}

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
    const fixtures = new Set([...asserted, ...placementChecks].map(([, fixture]) => fixture));
    for (const fixture of fixtures) {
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

  async function observe(fixture, entry, journey, engine, mode, seed) {
    if (!host) publish();
    if (!browsers.has(engine)) browsers.set(engine, suiteBrowser(engine));
    const context = await (await browsers.get(engine)).newContext({viewport:{width:1100, height:850}});
    const served = host.open({fixture, mode, entry});
    try {
      const page = await context.newPage();
      const errors = [];
      page.on('pageerror', error => errors.push(error.message));
      await page.addInitScript(installProbe);
      assert.equal((await page.goto(served.url)).status(), 200);
      await page.evaluate(() => scrollProbe.settle());
      const result = await journey(page, seed);
      assert.deepEqual(errors, []);
      assert.deepEqual(host.failures, []);
      return result;
    } finally {
      served.close();
      await context.close();
    }
  }

  for (const engine of engines) for (const mode of modes) {
    for (const [name, fixture, entry, journey, expected, assertion, seeded] of asserted) {
      if (name === 'blur-two-tabs' && engine !== 'chromium') continue;
      const check = async seed => assert.deepEqual(
        await observe(fixture, entry, journey, engine, mode, seed), expected, assertion);
      test(label(name, engine, mode), () => check(false), 30_000);
      test(label('seed-' + name, engine, mode), async () => {
        await assert.rejects(() => check(true), error => error.code === 'ERR_ASSERTION'
          && error.message.split('\n', 1)[0] === assertion
          && isDeepStrictEqual(error.actual, seeded) && isDeepStrictEqual(error.expected, expected));
      }, 30_000);
    }
    for (const [name, fixture, journey, expected, assertion, observed] of placementChecks) {
      test(label(name, engine, mode), async () => {
        const actual = await observe(fixture, '/', journey, engine, mode, false);
        if (!isDeepStrictEqual(actual, expected)) {
          assert.deepEqual(actual, observed, `${name} observes the listed placement failure`);
        }
        assert.deepEqual(actual, expected, assertion);
      }, 30_000);
    }
  }
}
