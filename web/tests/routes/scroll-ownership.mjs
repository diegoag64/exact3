import assert from 'node:assert/strict';
import {isDeepStrictEqual} from 'node:util';
import {copyFileSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join, resolve} from 'node:path';
import {suiteBrowser} from '../../../tools/browser/launch.mjs';
import {tool} from '../../../tools/browser/paths.mjs';
import {site} from '../routed-turn-differential/browser.mjs';
import {once} from '../support/differential.mjs';

const modes = ['development', 'release'];
const detailBackCheck = 'Detail restores to the origin after a link before its reset frame';
const engines = ['chromium', 'firefox', 'webkit'];
const earlyReset = "for(const node of routeScrollers()){node.scrollLeft=0;node.scrollTop=0;}scrollTo({left:0,top:0,behavior:'instant'});";

function installProbe() {
  const request = window.requestAnimationFrame.bind(window);
  const cancel = window.cancelAnimationFrame.bind(window);
  const pending = new Map();
  let holding = false, nextId = 0, placementFrames = 0;
  function schedule(id, frame) {
    frame.nativeId = request(function (time) {
      pending.delete(id);
      frame.callback.call(this, time);
    });
  }
  window.requestAnimationFrame = callback => {
    if (String(callback).includes('routeScrollEpoch')) placementFrames++;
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
  function countPositionWrites() {
    const windowWrites = countWindowWrites();
    let paneWrites = 0;
    for (const axis of ['scrollLeft', 'scrollTop']) {
      const descriptor = Object.getOwnPropertyDescriptor(Element.prototype, axis);
      Object.defineProperty(Element.prototype, axis, {...descriptor, set(value) {
        paneWrites++;
        descriptor.set.call(this, value);
      }});
    }
    return () => windowWrites.length + paneWrites;
  }
  function countRootRefusals() {
    const errors = [], native = window.Error;
    window.Error = new Proxy(native, {apply(target, receiver, args) {
      if (args[0] === 'replace cannot change the root route') errors.push(args[0]);
      return Reflect.apply(target, receiver, args);
    }});
    return errors;
  }
  window.scrollProbe = {node, click, read, set, settle, finished, hold, release,
    countWindowWrites, countPositionWrites, countRootRefusals,
    placementFrames: () => placementFrames,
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
      hold();
      click(abort ? 'push' : 'other-tab');
      set(600);
      node('shared-scroll').scrollTop = 320;
      const snapshot = () => ({
        view:read(), pane:node('shared-scroll').scrollTop,
        keys:navigation.entries().map(entry => entry.key), current:navigation.currentEntry.key,
        visit:navigation.currentEntry.getState().router.stack.at(-1)[0],
      });
      const before = snapshot();
      const writes = scrollProbe.countPositionWrites();
      const refusals = scrollProbe.countRootRefusals();
      let cancelled = false;
      if (abort) {
        navigation.addEventListener('navigate', event => {
          event.preventDefault();
          cancelled = event.defaultPrevented;
        }, {once:true});
      }
      click(abort ? 'other' : 'replace');
      if (seed) node('shared-scroll').scrollTop = node('shared-scroll').scrollTop;
      const after = snapshot(), placementWrites = writes();
      release();
      await settle();
      return {before, after, cancelled, placementWrites, refusals, settled:snapshot()};
    }, {abort, seed});
    const path = abort ? '/detail' : '/other';
    assert.equal(trace.cancelled, abort);
    assert.deepEqual(trace.refusals, abort ? [] : ['replace cannot change the root route'],
      'the replacement reports its root refusal');
    at(trace.before.view, path, 600);
    assert.equal(trace.before.pane, 320);
    at(trace.settled.view, path, 0);
    assert.equal(trace.settled.pane, 0, 'the pending placement still resets the pane');
    for (const state of [trace.after, trace.settled]) {
      assert.deepEqual(state.keys, trace.before.keys, 'the refused departure keeps the history keys');
      assert.equal(state.current, trace.before.current, 'the refused departure keeps the current entry');
      assert.equal(state.visit, trace.before.visit, 'the refused departure keeps the accepted visit');
    }
    return [...trace.after.view, trace.after.pane, trace.placementWrites];
  };
}

async function tabInsideReceipt(page, seed) {
  const trace = await page.evaluate(async seed => {
    const {click, set, settle, hold, release, browserFrame, countWindowWrites} = scrollProbe;
    set(420);
    const initial = scrollY;
    const homePane = scrollProbe.node('scroller');
    homePane.scrollTop = 340;
    const first = navigation.currentEntry.key;
    scrollProbe.node('push-product').focus({preventScroll:true});
    click('push-product');
    await settle();
    const saved = navigation.entries().find(entry => entry.key === first).getState().scroll?.nodes[0][2];
    const detail = scrollY, writes = countWindowWrites();
    const receipt = new Promise(resolve => {
      navigation.addEventListener('currententrychange', function arrived(event) {
        if (event.navigationType !== 'traverse') return;
        navigation.removeEventListener('currententrychange', arrived);
        click(seed === 'home' ? 'tab-home' : 'tab-cart');
        resolve([location.pathname, scrollY, writes.length]);
      });
    });
    hold();
    history.back();
    const task = await receipt;
    await browserFrame();
    const beforeFrame = scrollY;
    release();
    await settle();
    const pane = scrollProbe.node('scroller'), heading = scrollProbe.node('heading');
    const frame = heading?.closest('[data-route-frame]');
    if (seed === 'stale-pane') pane.scrollTop = saved;
    if (seed === 'wrong-window') window.scroll(0,421);
    return {initial, detail, task, beforeFrame, saved, path:location.pathname, final:scrollY,
      shown:heading?.textContent, cartPane:!!frame && pane?.closest('[data-route-frame]') === frame,
      pane:pane?.scrollTop, calls:writes.map(([{left, top}]) => [left, top])};
  }, seed);
  assert.equal(trace.initial, 420, 'Home has a position for the browser to restore');
  assert.equal(trace.detail, 0, 'Product starts at the origin before Back');
  assert.deepEqual([trace.path, trace.shown], ['/cart','cart'], 'the selected Cart screen supersedes Back');
  return trace;
}

async function placementWork(page, {rows, count}) {
  return page.evaluate(async ({rows, count}) => {
    const {node, click, set, hold, release, settle} = scrollProbe;
    click('load-' + rows);
    await settle();
    const present = document.querySelectorAll('[data-testid^="ordinary-"]').length;
    const work = {task:0, frame:0, quiet:0};
    let phase = 'task';
    if (count) {
      const children = Object.getOwnPropertyDescriptor(Element.prototype, 'children');
      Object.defineProperty(Element.prototype, 'children', {...children, get() {
        if (this.dataset.testid?.startsWith('ordinary-') &&
            new Error().stack.includes('routeScrollers')) work[phase]++;
        return children.get.call(this);
      }});
    }
    set(600);
    node('scroller').scrollTop = 320;
    hold();
    const start = performance.now();
    click('push-product');
    const task = [scrollY, node('scroller').scrollTop];
    const pane = node('list-scroller');
    const late = pane.cloneNode(true);
    pane.replaceWith(late);
    late.scrollTop = 250;
    const arrived = late.scrollTop;
    phase = 'frame';
    release();
    await settle();
    const after = [scrollY, node('scroller').scrollTop, late.scrollTop];
    const elapsed = performance.now() - start;
    phase = 'quiet';
    const writes = scrollProbe.countPositionWrites(), frames = scrollProbe.placementFrames();
    click('update-list');
    await settle();
    return {present, work, task, quietWrites:writes(), quietFrames:scrollProbe.placementFrames()-frames,
      arrived, after, elapsed};
  }, {rows, count});
}

async function sameAddressLink(page, gesture) {
  return page.evaluate(async gesture => {
    const {click, node, set, hold, release, settle, finished, placementFrames} = scrollProbe;
    history.scrollRestoration = 'manual';
    const pane = node('shared-scroll');
    const offsets = () => [scrollY, pane.scrollTop];
    set(600);
    pane.scrollTop = 320;
    const before = offsets(), firstVisit = navigation.currentEntry.getState().router.stack.at(-1)[0];
    hold();
    const frames = placementFrames();
    const success = finished('/');
    click('same');
    await success;
    const task = offsets(), requests = placementFrames() - frames;
    const {key} = navigation.currentEntry;
    const visit = navigation.currentEntry.getState().router.stack.at(-1)[0];
    if (gesture === 'wheel') pane.dispatchEvent(new WheelEvent('wheel', {bubbles:true}));
    if (gesture === 'touchmove') dispatchEvent(new Event('touchmove', {bubbles:true}));
    release();
    await settle();
    const settled = offsets();
    click('push');
    await settle();
    const saved = navigation.entries().find(entry => entry.key === key).getState().scroll;
    return {before, task, settled, requests, sameVisit:visit === firstVisit,
      saved:[saved.window[1], saved.nodes[0][2]], destination:location.pathname};
  }, gesture);
}

async function detachedPublication(page) {
  return page.evaluate(async () => {
    const {click, set, hold, release, settle} = scrollProbe;
    let placed;
    navigation.addEventListener('currententrychange', event => {
      if (event.navigationType !== 'push') return;
      const body = document.createElement('body');
      body.style.height = '3000px';
      body.textContent = 'Host replacement';
      document.body.replaceWith(body);
      set(420);
      placed = scrollY;
    });
    hold();
    click('push');
    const task = scrollY;
    release();
    await settle();
    return {placed, task, settled:scrollY, displayed:document.body.textContent};
  });
}

async function fallbackBack(page, raced = false) {
  await page.setViewportSize({width:900, height:850});
  const trace = await page.evaluate(async raced => {
    const {click, node, read, hold, release, settle} = scrollProbe;
    const pane = node('list-scroll');
    const offsets = () => [scrollY, pane.scrollTop];
    pane.scrollTop = 500;
    const before = [location.pathname, pane.scrollTop, navigation.entries().length];
    const key = navigation.currentEntry.key;
    hold();
    click('back');
    const fallback = read().slice(0,2);
    const replaced = navigation.currentEntry.key === key;
    if (raced) click('list-next');
    const task = offsets();
    release();
    await settle();
    return {before, fallback, route:read().slice(0,2), replaced, task,
      samePane:node('list-scroll') === pane, settled:offsets()};
  }, raced);
  assert.deepEqual(trace.before, ['/first',500,1], 'the cold detail has a shown list and no Back entry');
  assert.deepEqual(trace.fallback, ['/','/'], 'app Back replaces the address with the list');
  assert.ok(trace.replaced && trace.samePane, 'the fallback keeps the entry key and mounted list');
  if (!raced) return trace.settled[1];
  assert.deepEqual(trace.route, ['/second','/second'], 'the second navigation reaches its own detail');
  return [trace.task, trace.settled];
}

async function splitListLink(page, race) {
  await page.setViewportSize({width:900, height:850});
  const trace = await page.evaluate(async race => {
    const {click, node, read, finished, hold, release, settle} = scrollProbe;
    click('first');
    await settle();
    const pane = node('list-scroll');
    pane.scrollTop = 500;
    const before = [location.pathname, pane.scrollTop, navigation.entries().length];
    hold();
    const linked = finished('/');
    click('list-link');
    await linked;
    const linkedOffset = pane.scrollTop;
    if (race === 'wheel') pane.dispatchEvent(new WheelEvent('wheel', {bubbles:true}));
    if (race === 'push') click('list-next');
    release();
    await settle();
    return {before, linkedOffset, route:read().slice(0,2), samePane:node('list-scroll') === pane,
      settled:pane.scrollTop};
  }, race);
  assert.deepEqual(trace.before, ['/first',500,2], 'the split list stays shown alongside the pushed detail');
  const path = race === 'push' ? '/second' : '/';
  assert.deepEqual(trace.route, [path,path], 'the raced view settles at its own address');
  assert.ok(trace.samePane, 'the list pane stays mounted throughout');
  return [trace.linkedOffset, trace.settled];
}

async function literalRoute(page, fixture, mode) {
  const {before, after, offsets, opacity, presses} = await page.evaluate(async ({fixture, mode}) => {
    const {node, click, finished, hold, release, settle} = scrollProbe;
    const snapshot = () => {
      const {key} = navigation.currentEntry;
      return [location.pathname, key, navigation.currentEntry.getState().router];
    };
    const before = snapshot();
    if (fixture === 'apple-appearance') {
      if (mode === 'development') document.body.routeCheck.move('push', '/');
      click('advance');
      await settle();
      return {before, after:snapshot(), opacity:getComputedStyle(node('faded')).opacity};
    }
    const pane = node('pane');
    pane.scrollTop = 500;
    const first = pane.scrollTop;
    hold();
    if (fixture === 'literal-link') {
      const linked = finished('/');
      click('link');
      await linked;
    } else click('push');
    const task = pane.scrollTop;
    release();
    await settle();
    return {before, after:snapshot(), offsets:[first,task,pane.scrollTop], presses:node('presses')?.textContent};
  }, {fixture, mode});
  assert.equal(before[0], '/');
  assert.equal(before[2].stack.length, 1);
  if (fixture === 'literal-link') {
    assert.deepEqual(after, before, 'the same-address link keeps the entry, visit and allocation counter');
    assert.deepEqual(offsets, [500,500,0], 'the link places the unchanged visit in the frame');
  } else {
    assert.deepEqual(after, before, 'push to the only address allocates no visit or browser entry');
    if (fixture === 'literal-store') {
      assert.deepEqual(offsets, [500,500,500]);
      assert.equal(presses, '1', 'the push action publishes its accompanying edit');
    } else assert.equal(opacity, '0.5', 'an ordinary press still publishes its change');
  }
}

async function postWriteRefusal(page, mode, wheel) {
  const trace = await page.evaluate(async wheel => {
    const {click, node, set, hold, release, settle} = scrollProbe;
    const pane = node('pane'), dialog = node('dialog'), errors = [];
    let retiredOn;
    // The command requires a declared target. Detach it after the new view is written.
    navigation.addEventListener('currententrychange', event => {
      if (event.navigationType !== 'push') return;
      retiredOn = [location.pathname, node('route')?.textContent, !!node('detail')];
      dialog.remove();
    });
    const show = dialog.showModal;
    dialog.showModal = function () {
      try { return show.call(this); }
      catch (error) { errors.push([error.name, dialog.isConnected]); throw error; }
    };
    const offsets = () => [scrollY, pane.scrollTop];
    set(600);
    pane.scrollTop = 320;
    const before = offsets();
    hold();
    click('refuse');
    const task = offsets();
    if (wheel) pane.dispatchEvent(new WheelEvent('wheel', {bubbles:true}));
    release();
    await settle();
    return {before, task, settled:offsets(), retiredOn, errors, samePane:pane === node('pane'),
      verdict:document.body.exact?.verdict};
  }, wheel);
  assert.deepEqual(trace.before, [600,320], 'the departing shared pane and window reach their offsets');
  assert.deepEqual(trace.retiredOn, ['/detail','/detail',true], 'the dialog departs after Detail is written');
  assert.deepEqual(trace.errors, [['InvalidStateError',false]], 'the native modal effect refuses the detached dialog');
  if (mode === 'development') assert.equal(trace.verdict, 'CommitRefused');
  assert.ok(trace.samePane, 'the shared pane is still mounted');
  return [trace.task, trace.settled];
}

async function coldLinkPlacement(page, {dir, regions}) {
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

async function deferredRefusal(page, {dir, regions}, seed) {
  assert.ok(regions?.templates.other, 'the publication emits the deferred destination');
  const reply = Promise.withResolvers();
  await page.route('**/regions/*.js', async route => {
    const path = new URL(route.request().url()).pathname;
    if (path === regions.templates.other) {
      await reply.promise;
      return route.fulfill({status:404});
    }
    if (seed && path === regions.continuation) {
      const precommit = 'async precommitHandler(){await regionLoad(routeURL(destination).row.name);';
      const source = readFileSync(join(dir, path), 'utf8');
      const body = once(source, precommit,
        'async precommitHandler(){' + earlyReset + 'await regionLoad(routeURL(destination).row.name);');
      return route.fulfill({body, contentType:'text/javascript'});
    }
    return route.fulfill({path:join(dir, path), contentType:'text/javascript'});
  });
  try {
    await page.evaluate(() => scrollProbe.click('open'));
    await page.getByTestId('item').waitFor();
    const transfer = page.waitForRequest('**' + regions.templates.other, {timeout:5000});
    await page.evaluate(async () => {
      const {click, node, set, hold, settle} = scrollProbe;
      await settle();
      set(600);
      node('pane').scrollTop = 320;
      const entries = () => navigation.entries().map(entry => [entry.key, entry.getState()]);
      scrollProbe.beforeDeferred = JSON.stringify([location.pathname, navigation.currentEntry.key, entries()]);
      scrollProbe.deferredEntries = entries;
      navigation.addEventListener('navigateerror', event => { window.failedTransfer = event.message; }, {once:true});
      hold();
      click('deferred');
    });
    await transfer;
    const task = await page.evaluate(() => {
      const pane = scrollProbe.node('pane');
      const offsets = [scrollY, pane.scrollTop];
      pane.dispatchEvent(new WheelEvent('wheel', {bubbles:true}));
      return offsets;
    });
    reply.resolve();
    await page.waitForFunction(() => !!window.failedTransfer, undefined, {polling:20});
    const settled = await page.evaluate(async () => {
      const {node, release, settle} = scrollProbe;
      release();
      await settle();
      const current = JSON.stringify([location.pathname, navigation.currentEntry.key, scrollProbe.deferredEntries()]);
      return {error:window.failedTransfer, view:node('item')?.textContent, window:scrollY, pane:node('pane').scrollTop,
        unchanged:current === scrollProbe.beforeDeferred};
    });
    assert.match(settled.error, /Region HTTP 404/);
    assert.equal(settled.view, 'Item', 'the failed delivery leaves the current view');
    assert.ok(settled.unchanged, 'failed precommit keeps the address, entries and saved records');
    return {task, settled:[settled.window, settled.pane]};
  } finally { reply.resolve(); }
}

async function retainedTabWork(page, {rows, count}) {
  return page.evaluate(async ({rows, count}) => {
    const {click, node, settle, hold, release} = scrollProbe;
    click('load-' + rows);
    await settle();
    const span = document.querySelectorAll('[data-testid^="ordinary-"]').length;
    const pane = node('scroller');
    pane.scrollTop = 320;
    click('tab-cart');
    await settle();
    const work = {task:0, frame:0, ordinary:0};
    let phase = 'task';
    if (count) {
      const parent = Object.getOwnPropertyDescriptor(Node.prototype, 'parentElement');
      Object.defineProperty(Node.prototype, 'parentElement', {...parent, get() {
        if (this === pane && new Error().stack.includes('routeScrollReset')) work[phase]++;
        return parent.get.call(this);
      }});
      const children = Object.getOwnPropertyDescriptor(Element.prototype, 'children');
      Object.defineProperty(Element.prototype, 'children', {...children, get() {
        if (phase === 'task' && this.dataset.testid?.startsWith('ordinary-') &&
            new Error().stack.includes('routeScrollRestore')) work.ordinary++;
        return children.get.call(this);
      }});
    }
    hold();
    const start = performance.now();
    click('tab-home');
    const task = pane.scrollTop;
    const taskMs = performance.now()-start;
    phase = 'frame';
    release();
    await settle();
    return {span, work, task, taskMs, settled:node('scroller')?.scrollTop, same:pane === node('scroller'),
      elapsed:performance.now()-start};
  }, {rows, count});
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
  ['refuse-before-reset', departures, '/', unchangedBeforeReset(false), ['/other','/other',600,320,0], 'a refused replacement leaves the live offsets without writing a position', ['/other','/other',600,320,1]],
  ['abort-before-reset', departures, '/', unchangedBeforeReset(true), ['/detail','/detail',600,320,0], 'an aborted link leaves the live offsets without writing a position', ['/detail','/detail',600,320,1]],
];

const taskPlacement = [
  // Name, fixture, journey, expected result, assertion, result with the task reset removed.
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
];
const placementChecks = [
  // Name, fixture, journey, intended result, assertion, observed result.
  ['depart-before-restore', departures, departBeforeRestore, [600,320], 'Back restores the saved window and shared scroller after an early departure', [0,0]],
  ['keyboard-no-departure', keyboard, page => keyboardBeforeReset(page, false, false), [true,true], 'the reset leaves the tabbed-to control in view', [true,false]],
  ['fallback-back', 'fallback-back', page => fallbackBack(page), 500, 'a fallback Back keeps a list that stays shown', 0, '/first'],
  ['fallback-back-raced', 'fallback-back', page => fallbackBack(page, true), [[0,500],[0,500]],
    'a fallback Back followed by another navigation keeps the shown list', undefined, '/first'],
  ...[false,true].map(wheel => [
    'post-write-refusal' + (wheel ? '-wheel' : ''), 'post-write-refusal',
    (page, mode) => postWriteRefusal(page, mode, wheel), [[600,320],[600,320]],
    'a turn refused after the page is written preserves the live offsets', [[0,0],[0,0]],
  ]),
  ['cold-link-placement', 'cold-link-placement', coldLinkPlacement, [[0,0,0],true],
    "a cold document's first link places its screen in the frame as well", [[0,0,250],false], '/', ['release']],
];

const label = (name, engine, mode) => `scroll ownership ${name}/${engine}/${mode}`;
export function scrollOwnershipAwaited(rows) {
  const assertions = new Map(placementChecks.map(([name, , , , assertion, , , profiles = modes]) =>
    [name, {assertion, profiles}]));
  return Object.fromEntries(rows.flatMap(([id, name]) => {
    assert.ok(assertions.has(name), `unknown awaited scroll ownership journey ${name}`);
    const {assertion, profiles} = assertions.get(name);
    return engines.flatMap((engine, index) => profiles.map((mode, leg) =>
      [label(name, engine, mode), [id + profiles.length * index + leg, assertion]]));
  }));
}

export function scrollOwnershipTests({test, afterAll}) {
  let root, host;
  const browsers = new Map();
  const deliveries = new Map();
  afterAll(async () => {
    for (const browser of browsers.values()) await (await browser).close();
    host?.close();
    if (root) rmSync(root, {recursive:true, force:true});
  });

  function publish() {
    const repo = resolve(import.meta.dir, '../../..');
    const exact = tool(repo, 'exact', ['-p', 'exact-cli', '--bin', 'exact']);
    root = mkdtempSync(join(tmpdir(), 'exact-scroll-ownership-'));
    const fixtures = new Set([...asserted, ...taskPlacement, ...placementChecks].map(([, fixture]) => fixture));
    fixtures.add('receipt');
    fixtures.add('receipt-window-only');
    fixtures.add('deferred-refusal');
    for (const fixture of ['apple-appearance', 'literal-store', 'literal-link']) fixtures.add(fixture);
    for (const fixture of fixtures) {
      const deferred = fixture === 'deferred-refusal' || fixture === 'cold-link-placement';
      const appearance = fixture === 'apple-appearance';
      const app = appearance ? join(repo, 'apps', fixture) : join(root, fixture);
      if (!appearance) {
        mkdirSync(app);
        copyFileSync(join(import.meta.dir, 'history-app.json'), join(app, 'app.json'));
        const contract = join(app, 'app.contract');
        if (fixture === 'receipt' || fixture === 'receipt-window-only') {
          const history = readFileSync(join(import.meta.dir, 'history.contract'), 'utf8');
          writeFileSync(contract, fixture === 'receipt' ? history : once(once(history,
            'scroll height=180 overflow="auto"', 'column height=180'),
            'scroll height=120 overflow="auto"', 'column height=120'));
        } else copyFileSync(join(import.meta.dir, 'scroll-ownership', fixture + '.contract'), contract);
      }
      for (const mode of modes) {
        if (deferred && mode === 'development') continue;
        const dir = join(root, 'sites', fixture, mode);
        const command = [exact, '--static-web', 'build', app, '--out', dir];
        if (mode === 'development') command.push('--dev');
        if (deferred) command.push('--json');
        const result = Bun.spawnSync(command);
        assert.equal(result.exitCode, 0, fixture + '/' + mode + '\n' + result.stdout.toString() + result.stderr.toString());
        if (deferred) deliveries.set(fixture, {dir, regions:JSON.parse(result.stdout).result.regions});
      }
    }
    host = site(root);
  }

  async function observe(fixture, entry, journey, engine, mode, seed, mutate) {
    if (!host) publish();
    if (!browsers.has(engine)) browsers.set(engine, suiteBrowser(engine));
    const context = await (await browsers.get(engine)).newContext({viewport:{width:1100, height:850}});
    const served = host.open({fixture, mode, entry, mutate, fault:mutate?.name});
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

  // Remove only the publication-task pass, retaining frame placement and restores.
  const taskGuard = 'if(published&&traversing!==true&&r.isConnected){';
  const omitTask = html => once(html, taskGuard, 'if(false){');
  const seedNoRefusal = html => once(html, "throw Error('replace cannot change the root route');", 'return out;');
  const seedQuietFrame = html => once(html, 'const tabChanged=published?.tab!==nav.tab,changed=tabChanged||prev?.[0]!==top[0]||prev?.[2]!==url;',
    'const tabChanged=published?.tab!==nav.tab,changed=tabChanged||prev?.[0]!==top[0]||prev?.[2]!==url;if(published&&!changed)routeScrollRestore(false);');
  const seedRetainedRead = html => once(html, 'for(const [node,mount] of routeScrollNodes){',
    'for(const [node,mount] of routeScrollNodes){void node.parentElement;');
  const seedRetainedWalk = html => once(html, 'function routeScrollRestore(restore,task){',
    'function routeScrollRestore(restore,task){if(task)routeScrollers();');
  const seedEarlyLink = html => once(html,
    '}finally{traversing=false;routeScrollRestore(false);',
    '}finally{traversing=false;' + earlyReset + 'routeScrollRestore(false);');
  const seedDetachedReset = html => once(html, taskGuard, 'if(published&&traversing!==true){');
  const seedSplitListTask = html => once(html,
    '&&!(routeSplitRetained&&now.length<old.length&&!tabChanged)', '');
  const seedLiteralTask = html => once(html, 'function routeScrollRestore(restore)',
    'function routeScrollRestore(restore,task)');
  const seedMissingTaskCall = html => once(html, 'routeScrollRestore(false,true);', '');
  function seededFailure(check, assertion, actual, expected) {
    return assert.rejects(check, error => error.code === 'ERR_ASSERTION'
      && error.message.split('\n', 1)[0] === assertion
      && isDeepStrictEqual(error.actual, actual) && isDeepStrictEqual(error.expected, expected));
  }

  for (const mode of modes) for (const rows of [8, 64]) {
    const law = 'capture and task reset each visit R rows, frame reset visits R, and a same-route turn visits none';
    const quietLaw = 'a same-route turn schedules no placement frame';
    const count = mode === 'development';
    const check = async mutate => {
      const actual = await observe('receipt', '/', page => placementWork(page, {rows, count}),
        'chromium', mode, false, mutate);
      assert.equal(actual.present, rows, 'the publication contains all offered rows');
      assert.deepEqual(actual.task, [0,0], 'the new detail resets the window and scroller in the task');
      assert.equal(actual.quietFrames, 0, quietLaw);
      assert.equal(actual.quietWrites, 0, 'a same-route turn writes no window or pane position');
      assert.equal(actual.arrived, 250, 'the late scroller accepts an offset before the frame');
      assert.deepEqual(actual.after, [0,0,0], 'the frame also resets a scroller that arrived after the task');
      if (count) {
        assert.deepEqual(actual.work, {task:2*rows, frame:rows, quiet:0}, law);
        console.info('ROUTE_PLACEMENT_WORK', {rows, ...actual.work, ms:actual.elapsed});
      }
    };
    test(label('placement-work-' + rows, 'chromium', mode), () => check(), 30_000);
    test(label('seed-quiet-frame-' + rows, 'chromium', mode), () =>
      seededFailure(() => check(seedQuietFrame), quietLaw, 1, 0), 30_000);
    if (count) {
      const extraWalk = html => once(html, taskGuard, taskGuard + 'routeScrollers();');
      test(label('seed-placement-work-' + rows, 'chromium', mode), () =>
        seededFailure(() => check(extraWalk), law, {task:3*rows, frame:rows, quiet:0},
          {task:2*rows, frame:rows, quiet:0}), 30_000);
    }
    const retainedLaw = 'a retained scroller has one ownership consideration per pass and task placement reads zero ordinary rows';
    const retainedWork = {task:1,frame:1,ordinary:0};
    const checkRetained = async mutate => {
      const actual = await observe('receipt', '/', page => retainedTabWork(page, {rows, count}),
        'chromium', mode, false, mutate);
      assert.deepEqual([actual.span,actual.task,actual.settled,actual.same], [rows,320,320,true],
        'the returning tab keeps its mounted pane at its offset');
      if (count) {
        assert.deepEqual(actual.work, retainedWork, retainedLaw);
        console.info('ROUTE_RETAINED_PLACEMENT_WORK', {rows, ...actual.work, taskMs:actual.taskMs, ms:actual.elapsed});
      }
    };
    test(label('retained-work-' + rows, 'chromium', mode), () => checkRetained(), 30_000);
    if (count) {
      test(label('seed-retained-work-' + rows, 'chromium', mode), () => seededFailure(
        () => checkRetained(seedRetainedRead), retainedLaw, {task:2,frame:2,ordinary:0}, retainedWork), 30_000);
      test(label('seed-retained-walk-' + rows, 'chromium', mode), () => seededFailure(
        () => checkRetained(seedRetainedWalk), retainedLaw, {task:1,frame:1,ordinary:rows}, retainedWork), 30_000);
    }
  }

  const deferredCheck = 'a failed deferred link leaves the window and pane in place';
  const checkDeferred = async seed => {
    const trace = await observe('deferred-refusal', '/', page => deferredRefusal(page, deliveries.get('deferred-refusal'), seed),
      'chromium', 'release');
    assert.deepEqual(trace, {task:[600,320], settled:[600,320]}, deferredCheck);
  };
  test(label('deferred-refusal', 'chromium', 'release'), () => checkDeferred(), 30_000);
  test(label('seed-deferred-refusal', 'chromium', 'release'), () => seededFailure(
    () => checkDeferred(true), deferredCheck, {task:[0,0], settled:[0,0]}, {task:[600,320], settled:[600,320]}), 30_000);

  for (const engine of engines) for (const mode of modes) {
    for (const fixture of ['apple-appearance', 'literal-store', 'literal-link']) {
      const name = 'route-selection-' + fixture;
      const selected = fixture !== 'apple-appearance';
      const assertion = 'the publication selects task placement only for plans with route input or writes';
      const expected = [selected, selected, selected];
      const check = async mutate => {
        await observe(fixture, '/', page => literalRoute(page, fixture, mode), engine, mode, false, mutate);
        const html = readFileSync(join(root, 'sites', fixture, mode, 'index.html'), 'utf8');
        const source = mutate ? mutate(html) : html;
        const taskParts = ['function routeScrollRestore(restore,task)', '(task?apply=>apply():requestAnimationFrame)',
          'routeScrollRestore(false,true);'];
        assert.deepEqual(taskParts.map(part => source.includes(part)), expected, assertion);
      };
      test(label(name, engine, mode), () => check(), 30_000);
      if (engine === 'chromium') {
        const mutate = selected ? seedMissingTaskCall : seedLiteralTask;
        test(label('seed-' + name, engine, mode), () => seededFailure(
          () => check(mutate), assertion, [true, selected, false], expected), 30_000);
      }
    }
    for (const [name, fixture, entry, journey, expected, assertion, seeded] of asserted) {
      if (name === 'blur-two-tabs' && engine !== 'chromium') continue;
      const check = async seed => assert.deepEqual(
        await observe(fixture, entry, journey, engine, mode, seed), expected, assertion);
      test(label(name, engine, mode), () => check(false), 30_000);
      test(label('seed-' + name, engine, mode),
        () => seededFailure(() => check(true), assertion, seeded, expected), 30_000);
    }
    for (const [name, fixture, journey, expected, assertion, stale] of taskPlacement) {
      const check = async mutate => assert.deepEqual(
        await observe(fixture, '/', journey, engine, mode, false, mutate), expected, assertion);
      test(label(name, engine, mode), () => check(), 30_000);
      test(label('seed-' + name, engine, mode),
        () => seededFailure(() => check(omitTask), assertion, stale, expected), 30_000);
    }
    const refusal = 'the replacement reports its root refusal';
    test(label('seed-missing-root-refusal', engine, mode), () => seededFailure(
      () => observe(departures, '/', unchangedBeforeReset(false), engine, mode, false, seedNoRefusal),
      refusal, [], ['replace cannot change the root route']), 30_000);
    for (const gesture of [null, 'wheel', 'touchmove']) {
      const name = gesture ?? 'same-address-link';
      const taskCheck = 'the unchanged link performs no task reset';
      const inputCheck = 'input before the frame cancels the reset';
      const check = async mutate => {
        const trace = await observe(departures, '/', page => sameAddressLink(page, gesture), engine, mode, false, mutate);
        assert.deepEqual(trace.before, [600,320]);
        assert.ok(trace.sameVisit, 'the link keeps the current visit');
        assert.equal(trace.requests, 1, 'the link retains its cancellable frame');
        const offsets = gesture ? [600,320] : [0,0];
        assert.deepEqual(trace.settled, offsets, inputCheck);
        assert.deepEqual(trace.task, [600,320], taskCheck);
        assert.deepEqual(trace.saved, offsets, 'the next departure saves the settled pixels');
        assert.equal(trace.destination, '/detail');
      };
      test(label(name, engine, mode), () => check(), 30_000);
      test(label('seed-early-' + name, engine, mode), () =>
        seededFailure(() => check(seedEarlyLink), gesture ? inputCheck : taskCheck, [0,0], [600,320]), 30_000);
    }
    const detached = 'a disconnected root leaves its replacement at 420 px';
    const detachedResult = offset => ({placed:420,task:offset,settled:offset,displayed:'Host replacement'});
    const checkDetached = async mutate => assert.deepEqual(
      await observe(departures, '/', detachedPublication, engine, mode, false, mutate), detachedResult(420), detached);
    test(label('detached-publication', engine, mode), () => checkDetached(), 30_000);
    test(label('seed-detached-publication', engine, mode), () =>
      seededFailure(() => checkDetached(seedDetachedReset), detached, detachedResult(0), detachedResult(420)), 30_000);
    for (const race of ['wheel', 'push', null]) {
      const expected = [500, race ? 500 : 0];
      const assertion = 'the shown split list places only in the frame after the link';
      const name = 'split-list-link-' + (race ?? 'settled');
      const check = async mutate => assert.deepEqual(await observe('fallback-back', '/',
        page => splitListLink(page, race), engine, mode, false, mutate), expected, assertion);
      test(label(name, engine, mode), () => check(), 30_000);
      if (race) test(label('seed-' + name, engine, mode), () =>
        seededFailure(() => check(seedSplitListTask), assertion, [0,0], expected), 30_000);
    }
    const receiptTask = 'the tab selected inside Back resets the window in the publication task';
    const receiptFinal = 'the tab selected inside Back settles at the origin';
    const receiptPane = 'the selected tab’s scroller settles at the origin';
    const checkReceipt = async (mutate, seed) => {
      const trace = await observe('receipt', '/', tabInsideReceipt, engine, mode, seed, mutate);
      assert.equal(trace.saved, 340, 'Back visits a record with a nonzero saved pane position');
      assert.deepEqual(trace.task, ['/cart',0,1], receiptTask);
      assert.equal(trace.beforeFrame, engine === 'chromium' ? 420 : 0,
        'the browser can restore Home after the task and before the frame');
      assert.equal(trace.final, 0, receiptFinal);
      assert.ok(trace.cartPane, 'the visible pane belongs to Cart');
      assert.equal(trace.pane, 0, receiptPane);
      assert.deepEqual(trace.calls, engine === 'chromium' ? [[0,0],[0,0]] : [[0,0]],
        'the frame corrects the window only if the browser restored it');
    };
    test(label('tab-inside-back-receipt', engine, mode), () => checkReceipt(), 30_000);
    test(label('seed-tab-inside-back-receipt', engine, mode), () =>
      seededFailure(() => checkReceipt(omitTask), receiptTask, ['/cart',0,0], ['/cart',0,1]), 30_000);
    test(label('seed-back-receipt-stale-pane', engine, mode), () =>
      seededFailure(() => checkReceipt(undefined, 'stale-pane'), receiptPane, 340, 0), 30_000);
    test(label('seed-back-receipt-wrong-tab', engine, mode), () =>
      seededFailure(() => checkReceipt(undefined, 'home'), 'the selected Cart screen supersedes Back', ['/', 'home'], ['/cart','cart']), 30_000);
    const nativeOffset = 'the window-only receipt retains exactly the native restoration offset';
    const checkWindowOnly = async seed => {
      const trace = await observe('receipt-window-only', '/', tabInsideReceipt, engine, mode, seed);
      assert.deepEqual(trace.task, ['/cart',0,1], receiptTask);
      assert.deepEqual(trace.calls, [[0,0]], 'the window-only publication writes the window once');
      assert.equal(trace.beforeFrame, engine === 'chromium' ? 420 : 0,
        'the browser can restore Home after the sole reset');
      if (engine === 'chromium' && trace.final !== 0) assert.equal(trace.final, 420, nativeOffset);
      assert.equal(trace.final, 0, receiptFinal);
    };
    test(label('tab-inside-back-window-only', engine, mode), () => checkWindowOnly(), 30_000);
    if (engine === 'chromium') test(label('seed-back-receipt-window-offset', engine, mode), () =>
      seededFailure(() => checkWindowOnly('wrong-window'), nativeOffset, 421, 420), 30_000);
    for (const [name, fixture, journey, expected, assertion, observed, entry = '/', profiles = modes] of placementChecks) {
      if (!profiles.includes(mode)) continue;
      test(label(name, engine, mode), async () => {
        const actual = await observe(fixture, entry, page => journey(page, deliveries.get(fixture) ?? mode), engine, mode, false);
        if (observed !== undefined && !isDeepStrictEqual(actual, expected)) {
          assert.deepEqual(actual, observed, `${name} observes the listed placement failure`);
        }
        assert.deepEqual(actual, expected, assertion);
      }, 30_000);
    }
  }
}
