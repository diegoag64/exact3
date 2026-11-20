// Reuses the named walks with a real Navigation API and the emitted DOM.
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import {join, resolve} from 'node:path';
import {chromium, firefox, webkit} from 'playwright-core';
import {namedOrders} from './delivery-orders-named.mjs';

const checkedOrders = new Set([
  'committed rejects before late arrival',
  'finished rejects before late arrival',
  'Firefox rejection then two arrivals',
  'late folded Back',
  'late arrival after accepted push',
  'silent push edit then reload',
  'held tab then two pushes, refused',
  'held replace of arrival then push',
  'held fragment then push with draft',
  'correction throw',
  'correction missing',
  'correction committed',
  'cache first then entry change',
  'entry change then cache with newer request',
  'promise before entry change',
  'initial traversal throws',
  'intermediate settlement push throws',
  'nested publication from push listener',
  'focus changed before held replacement arrives',
]);

function setup(controlled) {
  const {navigation} = window;
  if (!navigation) throw Error('Navigation API is unavailable');
  const native = navigation.traverseTo.bind(navigation);
  const requests = [], events = [];
  let refuse, fault, writes = 0, nested, notice, lastEntry, time = 0;
  const address = raw => { const url = new URL(raw); return url.pathname + url.search + url.hash; };
  const current = () => address(location.href);
  const click = name => {
    const button = document.querySelector('[data-testid="'+name+'"]');
    if (!button) throw Error('missing authored control ' + name);
    button.click();
  };
  const log = (...args) => events.push(args);
  addEventListener('pageshow', event => log('pageshow', event.persisted, current(), event.isTrusted));
  navigation.addEventListener('navigate', event => log('navigate', event.navigationType,
    address(event.destination.url), event.userInitiated, event.isTrusted));
  navigation.addEventListener('currententrychange', event => {
    log('entry-change', event.navigationType, current(), event.isTrusted);
    if (event.navigationType !== 'traverse') return;
    lastEntry = event;
    if (notice) {
      event.stopImmediatePropagation();
      if (notice === 'cache-first') dispatchEvent(new PageTransitionEvent('pageshow', {persisted:true}));
    }
  });
  const navigatorPush = history.pushState.bind(history);
  if (controlled) history.pushState = (...args) => {
    if (++writes === fault) {
      log('push threw', writes, args[2]);
      throw new DOMException('scheduled history push '+writes, 'SecurityError');
    }
    navigatorPush(...args);
    const action = nested;
    nested = null;
    if (action) click(action);
  };
  if (controlled) {
    const realTime = performance.now.bind(performance);
    performance.now = () => realTime() + time;
    navigation.traverseTo = key => {
      const entry = navigation.entries().find(item => item.key === key);
      const target = entry && address(entry.url);
      const exception = refuse;
      refuse = null;
      log('submitted', target, exception ?? null);
      if (exception === 'throw') throw new DOMException('scheduled submit', 'InvalidStateError');
      if (exception === 'missing') return {};
      const committed = Promise.withResolvers(), finished = Promise.withResolvers();
      committed.promise.catch(() => {});
      finished.promise.catch(() => {});
      requests.push({key, committed, finished, delivered:false});
      return {committed:committed.promise, finished:finished.promise};
    };
  }
  const turn = () => new Promise(resolve => setTimeout(resolve, 0));
  function settled(promises) {
    let deadline;
    return Promise.race([
      Promise.allSettled(promises),
      new Promise(resolve => { deadline = setTimeout(() => resolve([]), 1600); }),
    ]).finally(() => clearTimeout(deadline));
  }
  async function browserArrival(index, mode) {
    const request = requests[index];
    if (!request) return 'no submission';
    if (!navigation.entries().some(entry => entry.key === request.key)) return 'disposed destination';
    request.delivered = true;
    notice = mode === 'entry' ? null : mode;
    try {
      const {committed, finished} = native(request.key);
      const [result] = await settled([committed, finished]);
      if (!result) { log('native delivery stayed pending', current()); return 'no native receipt'; }
      log('native committed', result.status, current());
      if (mode === 'promise-first' && result.status === 'fulfilled') request.committed.resolve(result.value);
      return result.status;
    } finally { notice = null; }
  }
  async function toolbar(delta) {
    const target = navigation.entries()[navigation.currentEntry.index + delta];
    if (!target) return 'no toolbar destination';
    // The History API requests the browser's actual Back or Forward without a toolbar window.
    return new Promise(resolve => {
      const done = status => {
        clearTimeout(timeout);
        navigation.removeEventListener('currententrychange', onChange);
        resolve(status);
      };
      const onChange = () => { if (navigation.currentEntry.key === target.key) done('delivered'); };
      const timeout = setTimeout(() => done('native history.go did not reach its offered entry'), 1600);
      navigation.addEventListener('currententrychange', onChange);
      history.go(delta);
    });
  }
  window.deliveryProbe = {
    read: () => ({
      address:current(), view: document.querySelector('[data-testid=top]')?.textContent,
      value:document.querySelector('[data-testid=count]')?.textContent,
      focus:document.activeElement?.dataset.testid,
      entries:navigation.entries().map(entry => [address(entry.url), entry.getState()?.router?.stack.at(-1)?.[2]]),
      events:events.slice(),
    }),
    async group(steps) {
      const results = [];
      for (const [kind, arg, mode] of steps) {
        let result = 'delivered';
        if (kind === 'action') click(arg);
        else if (kind === 'link') click('fragment-link');
        else if (kind === 'advance') time += arg;
        else if (kind === 'refuse-traversal') refuse = arg;
        else if (kind === 'focus-control') document.querySelector('[data-testid='+arg+']').focus();
        else if (kind === 'push-fault') { fault = arg; writes = 0; }
        else if (kind === 'nested-push') nested = arg;
        else if (kind === 'toolbar') result = await toolbar(arg);
        else if (kind === 'arrival') result = controlled ? await browserArrival(arg, mode) : 'native schedules its own arrival';
        else if (kind === 'reject-phase' || kind === 'promise') {
          const request = requests[arg];
          if (!request) result = 'no submission';
          else if (kind === 'reject-phase') request[mode[0]].reject(new DOMException('scheduled reject', mode[1]));
          else request[mode].resolve(navigation.currentEntry);
        } else if (kind === 'cache-notice') dispatchEvent(new PageTransitionEvent('pageshow', {persisted:true}));
        else if (kind === 'repeat' && lastEntry) navigation.dispatchEvent(new NavigationCurrentEntryChangeEvent(
          'currententrychange', {navigationType:'traverse', from:lastEntry.from}));
        else if (kind === 'drain') {
          for (let i = 0; i < requests.length && i < 8; i++)
            if (!requests[i].delivered) await browserArrival(i, 'entry');
        }
        results.push(result);
      }
      await turn();
      return {results, ...deliveryProbe.read()};
    },
  };
}

function serve(publication) {
  const rows = JSON.parse(readFileSync(join(publication, 'routes.json'), 'utf8'));
  return Bun.serve({hostname:'127.0.0.1', port:0, fetch(request) {
    const {pathname} = new URL(request.url);
    const row = rows.find(row => row.pattern === pathname);
    return row ? new Response(Bun.file(join(publication, row.document)), {headers:{'content-type':'text/html'}})
      : new Response(null, {status:404});
  }});
}

function within(work, name) {
  let deadline;
  return Promise.race([
    work,
    new Promise((_, reject) => { deadline = setTimeout(() => reject(Error(name + ' deadline')), 6500); }),
  ]).finally(() => clearTimeout(deadline));
}

async function run(browser, engine, tree, root, profile, walk, controlled) {
  const server = serve(join(root, 'delivery-' + walk.fixture, profile));
  const context = await within(browser.newContext(), 'new context');
  const page = await within(context.newPage(), 'new page'), errors = [], trace = [];
  page.on('pageerror', error => errors.push(error.message));
  try {
    await page.addInitScript(setup, controlled);
    await page.goto(server.url.href, {waitUntil:'domcontentloaded', timeout:5000});
    assert.equal(await page.locator('[data-testid=top]').textContent({timeout:2000}), '/');
    const steps = [];
    const play = async () => trace.push(await within(
      page.evaluate(events => deliveryProbe.group(events), steps.splice(0)), 'delivery'));
    for (const step of walk.events) {
      if (step[0] === 'reload') {
        await play();
        await page.reload({waitUntil:'domcontentloaded', timeout:5000});
      } else if (step[0] !== 'carrier') {
        steps.push(step);
        if (controlled && !['action','refuse-traversal','advance','push-fault'].includes(step[0]))
          await play();
      }
    }
    if (steps.length) await play();
    if (!controlled) {
      await page.waitForFunction(() => location.pathname === '/a');
      const native = await page.evaluate(() => deliveryProbe.read());
      assert.deepEqual(errors, [], 'native navigation did not throw');
      assert.equal(native.view, '/a', 'native Back shows its destination');
      assert.deepEqual(native.entries, [['/','/'], ['/a','/a'], ['/b','/b']], 'native Back preserves Forward');
      assert.equal(native.events.filter(([type, kind]) => type === 'entry-change' && kind === 'traverse').length,
        1, 'one native traversal reaches the session');
      trace.push(native);
    }
    console.info(JSON.stringify({engine, tree, profile, walk:walk.name, controlled, errors, trace}));
  } finally {
    await server.stop(true);
    await within(context.close(), 'close context');
  }
}

const nativeOnly = process.argv.includes('--native-only');
const trees = process.argv.slice(2).filter(arg => arg !== '--native-only').map(input => {
  const [tree, root] = input.split('=', 2);
  return [tree, resolve(root)];
});
assert.ok(trees.length, 'supply publication roots as tree=directory');
const engines = {chromium, firefox, webkit};
const selected = (process.env.EXACT_ROUTE_ORDER_ENGINES ?? Object.keys(engines).join(',')).split(',');
assert.ok(selected.every(engine => Object.hasOwn(engines, engine)), 'choose chromium, firefox or webkit');
let failures = 0;
for (const engine of selected) {
  let browser;
  try {
    browser = await engines[engine].launch({
      headless:engine !== 'webkit' || !process.env.DISPLAY,
      args:engine === 'chromium' ? ['--no-sandbox'] : [],
    });
    for (const [tree, root] of trees) for (const profile of ['development','release']) {
      const control = {name:'native Back', fixture:'order-tabs',
        events:[['action','push-a'], ['action','push-b'], ['action','back']]};
      const walks = nativeOnly ? [control] : [control, ...namedOrders.filter(item => checkedOrders.has(item.name))];
      for (const walk of walks) {
        const controlled = walk !== control;
        try { await run(browser, engine, tree, root, profile, walk, controlled); }
        catch (error) {
          failures++;
          console.error(JSON.stringify({engine, tree, profile, walk:walk.name, error:error.message}));
        }
      }
    }
  } catch (error) {
    failures++;
    console.error(JSON.stringify({engine, error:error.message}));
  } finally { await browser?.close(); }
}
process.exitCode = failures ? 1 : 0;
