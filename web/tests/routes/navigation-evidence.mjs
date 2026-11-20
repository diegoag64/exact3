// Run with a private X display for native toolbar input. Each case has a fresh tab.
import assert from 'node:assert/strict';
import {execFileSync} from 'node:child_process';
import {mkdtemp, rm, writeFile} from 'node:fs/promises';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {chromium, firefox, webkit} from 'playwright-core';

function install() {
  const events = [];
  const documentId = crypto.randomUUID();
  let sequence = 0;
  const nav = window.navigation;
  const keys = new Map();
  const tokens = new Map();
  const key = value => {
    if (!value) return null;
    if (!keys.has(value)) keys.set(value, 'k' + keys.size);
    return keys.get(value);
  };
  const url = value => {
    const address = new URL(value);
    return address.pathname + address.hash;
  };
  const record = (name, ...fields) => {
    const row = [name, ...fields];
    events.push(row);
    console.debug('navigation-evidence ' + JSON.stringify([documentId, sequence++, row]));
  };
  const here = () => url(location.href);
  let cancel;
  nav?.addEventListener('navigate', event => {
    const {navigationType, info, destination, userInitiated, canIntercept} = event;
    const token = info === undefined ? null : tokens.get(info) ?? 'foreign';
    record('navigate', navigationType, token, key(destination.key), url(destination.url),
      userInitiated, canIntercept, event.isTrusted);
    if (cancel && token === cancel) {
      record('cancel', token, event.cancelable);
      event.preventDefault();
    }
  });
  nav?.addEventListener('currententrychange', event => record('currententrychange',
    event.navigationType, key(nav.currentEntry.key), here(), key(event.from.key)));
  nav?.addEventListener('navigatesuccess', () => record('navigatesuccess', here()));
  nav?.addEventListener('navigateerror', event => record('navigateerror', event.error?.name, here()));
  addEventListener('popstate', () => record('popstate', here()));
  addEventListener('pageshow', event => record('pageshow', event.persisted, here()));
  addEventListener('pagehide', event => record('pagehide', event.persisted, here()));
  addEventListener('load', () => {
    document.querySelector('button').onclick = () => history.pushState(null, '', '/' + document.querySelector('input').value);
  });
  window.probe = {
    events,
    clear() { events.length = 0; },
    record,
    submit(target, name, canceled = false) {
      const info = {};
      tokens.set(info, name);
      if (canceled) cancel = name;
      record('submit', name, key(target));
      const {committed, finished} = nav.traverseTo(target, {info});
      for (const [phase, promise] of Object.entries({committed, finished})) promise.then(
        entry => record(phase, name, key(entry.key), url(entry.url)),
        error => record(phase + ' rejected', name, error.name, here()),
      );
    },
    at: index => nav.entries()[index].key,
  };
}

const toolbar = process.argv.includes('--toolbar');
const cacheOnly = process.argv.includes('--cache-only');
const requested = process.argv.slice(2).filter(arg => !['--toolbar','--cache-only'].includes(arg));
const engines = {chromium, firefox, webkit};
assert.ok(requested.every(name => Object.hasOwn(engines, name)), 'choose chromium, firefox or webkit');
assert.ok(!toolbar || process.env.DISPLAY, '--toolbar needs a private X display');
let clickToolbar;
let cacheReport, reportedAway;
const server = Bun.serve({hostname:'127.0.0.1', port:0, async fetch(request) {
  const {pathname:path, search} = new URL(request.url);
  if (path === '/cache-report') {
    cacheReport({...await request.json(), reportedAway});
    return new Response(null, {status:204});
  }
  if (path === '/cache-go') {
    reportedAway = await request.json();
    return new Response(null, {status:204});
  }
  if (path.startsWith('/cache/'))
    return new Response('<!doctype html><input><button>Push</button><script>' +
      `(${install})();(${cachePage})(${JSON.stringify(path)},${search === '?earlier' ? -2 : -1});</script>`,
    {headers:{'content-type':'text/html'}});
  if (path.startsWith('/toolbar/')) {
    clickToolbar(path.slice('/toolbar/'.length));
    // The native input is submitted while the document task that requested a traversal is held.
    return new Response('input sent');
  }
  return new Response('<!doctype html><title>Traversal evidence</title><input><button>Push</button> <a href="/away">Away</a>',
    {headers:{'content-type':'text/html'}});
}});

function cachePage(path, offset) {
  const save = key => sessionStorage.setItem(key, JSON.stringify(probe.events));
  const read = key => JSON.parse(sessionStorage.getItem(key) || '[]');
  if (path === '/cache/away') {
    addEventListener('pagehide', () => save('away'));
    addEventListener('pageshow', () => setTimeout(async () => {
      probe.record('history.go', offset);
      await fetch('/cache-go', {method:'POST',body:JSON.stringify(probe.events)});
      history.go(offset);
    }, 150));
    return;
  }
  if (path === '/cache/start') addEventListener('pagehide', () => save('departure'));
  addEventListener('pageshow', event => {
    if (path === '/cache/start' && !event.persisted) {
      setTimeout(() => {
        for (const path of ['/cache/a','/cache/b','/cache/c','/cache/d']) history.pushState(null,'',path);
        setTimeout(() => {
          probe.clear();
          location.href = '/cache/away' + (offset === -2 ? '?earlier' : '');
        }, 150);
      }, 0);
      return;
    }
    setTimeout(() => {
      const departure = read('departure');
      const returned = probe.events.slice(event.persisted ? departure.length : 0);
      fetch('/cache-report', {method:'POST',body:JSON.stringify({departure, away:read('away'), returned})});
    }, 300);
  });
}

const cases = {
  single: () => probe.submit(probe.at(3), 'A'),
  'already-current': () => probe.submit(probe.at(4), 'A'),
  distinct: () => { probe.submit(probe.at(3), 'A'); probe.submit(probe.at(2), 'B'); },
  'three-distinct': () => {
    probe.submit(probe.at(3), 'A'); probe.submit(probe.at(2), 'B'); probe.submit(probe.at(1), 'C');
  },
  'two-same': () => { probe.submit(probe.at(3), 'A'); probe.submit(probe.at(3), 'B'); },
  repeated: () => {
    probe.submit(probe.at(3), 'A'); probe.submit(probe.at(2), 'B'); probe.submit(probe.at(3), 'C');
  },
  'repeated-canceled': () => {
    probe.submit(probe.at(3), 'A', true); probe.submit(probe.at(2), 'B'); probe.submit(probe.at(3), 'C');
  },
  canceled: () => probe.submit(probe.at(3), 'A', true),
  push: () => { probe.submit(probe.at(3), 'A'); history.pushState(null, '', '/push'); },
  replace: () => { probe.submit(probe.at(3), 'A'); history.replaceState(null, '', '/replace'); },
  fragment: () => { probe.submit(probe.at(3), 'A'); location.hash = 'fragment'; },
  'disposed-queued': () => {
    probe.submit(probe.at(4), 'A');
    history.pushState(null, '', '/push');
  },
  disposed: target => probe.submit(target, 'A'),
  'history-back': () => history.back(),
  'history-go': () => history.go(-2),
};

async function open(browser, name) {
  const context = await browser.newContext({viewport:null});
  const page = await context.newPage();
  const events = [];
  const seen = new Map();
  const tag = 'navigation-evidence ';
  page.on('console', message => {
    if (!message.text().startsWith(tag)) return;
    const [documentId, sequence, event] = JSON.parse(message.text().slice(tag.length));
    // Restoring a document can replay its previous console messages to the automation client.
    if (sequence <= (seen.get(documentId) ?? -1)) return;
    seen.set(documentId, sequence);
    events.push(event);
  });
  await page.addInitScript(install);
  await page.goto(server.url.href);
  const supported = await page.evaluate(() => !!window.navigation);
  if (!supported) {
    await context.close();
    return null;
  }
  for (const letter of ['a', 'b', 'c', 'd']) {
    await page.locator('input').fill(letter);
    await page.locator('button').click();
  }
  assert.equal(new URL(page.url()).pathname, '/d', name + ' starts with four real pushes');
  return {context, page, events};
}

async function traces(browser, engine) {
  async function run(name, exercise) {
    const tab = await open(browser, name);
    if (!tab) return false;
    try {
      await exercise(tab.page, tab.events);
      return true;
    } finally { await tab.context.close(); }
  }
  async function record(events, name) {
    // Read after the browser task queue has drained. A second read checks that the trace settled.
    await Bun.sleep(180);
    const first = events.slice();
    await Bun.sleep(100);
    assert.deepEqual(events, first, name + ' trace settled');
    const start = first.findIndex(([kind]) => kind === 'trace start');
    assert.ok(start >= 0, name + ' reached the observer');
    const trace = first.slice(start + 1);
    console.log(JSON.stringify({engine, case:name, events:trace}));
    return trace;
  }
  if (!cacheOnly) for (const [name, exercise] of Object.entries(cases)) {
    const available = await run(name, async (page, events) => {
      let stale;
      if (name.startsWith('disposed')) {
        stale = await page.evaluate(() => probe.at(4));
        await page.evaluate(() => history.back());
        await page.waitForFunction(() => location.pathname === '/c' && probe.events.at(-1)?.[0] === 'popstate');
        if (name === 'disposed') await page.evaluate(() => history.pushState(null, '', '/branch'));
      }
      await page.evaluate(() => probe.record('trace start'));
      await page.evaluate(exercise, stale);
      const trace = await record(events, name);
      assert.ok(trace.length, name + ' produced an observed event');
      if (name === 'already-current') {
        assert.equal(trace.filter(([kind]) => kind === 'currententrychange').length, 0);
        for (const phase of ['committed', 'finished']) {
          assert.ok(trace.some(([kind, label, , path]) => kind === phase && label === 'A' && path === '/d'),
            engine + ' settles ' + phase + ' without a new entry');
        }
      }
    });
    if (!available) {
      console.log(JSON.stringify({engine, unavailable:'Navigation API is absent'}));
      return;
    }
  }
  if (!cacheOnly) await run('reload', async (page, events) => {
    await page.evaluate(() => probe.record('trace start'));
    await page.evaluate(() => { location.reload(); });
    await page.waitForFunction(() => probe.events.some(([name]) => name === 'pageshow'));
    const trace = await record(events, 'reload');
    assert.ok(trace.some(([name]) => name === 'pageshow'), 'reload displayed the document');
  });
  if (engine === 'chromium') for (const [offset, path] of [[-1,'/d'], [-2,'/c']]) {
    await run('cache', async (page, events) => {
      await page.evaluate(() => probe.record('trace start'));
      await page.getByRole('link', {name:'Away'}).click();
      await page.waitForURL('**/away');
      await page.evaluate(offset => { history.go(offset); }, offset);
      await page.waitForFunction(path => location.pathname === path && probe.events.some(([name]) => name === 'pageshow'), path);
      const name = offset === -1 ? 'cache-return' : 'cache-return-earlier';
      const trace = await record(events, name);
      assert.ok(trace.some(([kind, , url]) => kind === 'pageshow' && url === path), 'return displayed the document');
    });
  }
  if (!toolbar || cacheOnly) return;
  for (const direction of ['back', 'forward']) {
    for (const queued of [false, true]) {
      const name = 'toolbar-' + direction + (queued ? '-queued' : '');
      await run(name, async (page, events) => {
        await page.bringToFront();
        const window = execFileSync('xdotool', ['search', '--onlyvisible', '--name', 'Traversal evidence'],
          {encoding:'utf8'}).trim().split('\n').at(-1);
        assert.ok(window, 'browser window with a toolbar');
        const [back, forward, y] = {chromium:[20,52,60], firefox:[60,95,66], webkit:[20,52,26]}[engine];
        clickToolbar = which => execFileSync('xdotool', ['mousemove', '--window', window,
          String(which === 'back' ? back : forward), String(y), 'click', '--delay', '0', '1']);
        if (direction === 'forward' || queued) {
          await page.evaluate(() => history.go(-2));
          await page.waitForFunction(() => location.pathname === '/b' && probe.events.at(-1)?.[0] === 'popstate');
        }
        await page.evaluate(() => probe.record('trace start'));
        if (queued) await page.evaluate(async ([direction, target]) => {
          probe.submit(probe.at(target), 'A');
          probe.record('toolbar requested', direction);
          const sent = fetch('/toolbar/' + direction);
          // A synchronous XHR opens a nested event loop in Firefox.
          const end = performance.now() + 160;
          while (performance.now() < end) {}
          if (!(await sent).ok) throw Error('toolbar input was not sent');
        }, [direction, engine === 'webkit' ? (direction === 'back' ? 0 : 4) : (direction === 'back' ? 1 : 3)]);
        else clickToolbar(direction);
        const trace = await record(events, name);
        if (queued) assert.deepEqual(trace.slice(0, 2).map(([kind]) => kind), ['submit','toolbar requested'],
          name + ' queued both operations before the document received them');
        else assert.ok(trace.some(([kind, type, info, , , , , trusted]) =>
          kind === 'navigate' && type === 'traverse' && info === null && trusted),
          name + ' reached the native toolbar');
      });
    }
  }
}

async function standaloneCache(engine, version) {
  // The automation controller disables the cache in these engines.
  for (const earlier of [false, true]) {
    const profile = await mkdtemp(join(tmpdir(), 'exact-navigation-cache-'));
    let child, timer;
    try {
      const address = new URL(earlier ? '/cache/start?earlier' : '/cache/start', server.url).href;
      reportedAway = [];
      let command;
      if (engine === 'firefox') {
        await writeFile(join(profile, 'user.js'),
          'user_pref("fission.bfcacheInParent", true);\nuser_pref("browser.sessionhistory.max_total_viewers", 8);\n');
        const executable = process.env.EXACT_ROUTE_FIREFOX_CACHE_EXECUTABLE ?? firefox.executablePath();
        version = execFileSync(executable, ['--version'], {encoding:'utf8', stdio:['ignore','pipe','ignore']})
          .trim().split(' ').at(-1);
        command = [executable, '--headless', '--no-remote', '--profile', profile, address];
      } else {
        const executable = process.env.EXACT_ROUTE_WEBKIT_EXECUTABLE ?? webkit.executablePath();
        command = [executable, '--enable-page-cache=true', address];
      }
      const received = new Promise((resolve, reject) => {
        cacheReport = resolve;
        timer = setTimeout(() => reject(Error(engine + ' cache report timed out')), 8000);
      });
      child = Bun.spawn(command, {
        env:{...process.env, XDG_CACHE_HOME:profile, XDG_DATA_HOME:profile, XDG_CONFIG_HOME:profile},
        stdout:'ignore', stderr:'ignore',
      });
      const {departure, away, returned, reportedAway:awayBeforeTraversal} = await Promise.race([received, child.exited.then(code => {
        throw Error('Standalone ' + engine + ' exited with ' + code);
      })]);
      const events = [...departure, ...(away.length ? away : awayBeforeTraversal), ...returned];
      const path = earlier ? '/cache/c' : '/cache/d';
      console.log(JSON.stringify({engine, version, standalone:true, case:earlier ? 'cache-return-earlier' : 'cache-return',
        target:path, events}));
      assert.ok(events.some(([name, , url]) => name === 'pageshow' && url !== '/cache/away'),
        engine + ' displayed the returning document');
    } finally {
      clearTimeout(timer);
      if (child) { child.kill(); await child.exited; }
      await rm(profile, {recursive:true, force:true});
    }
  }
}

let failed = false;
try {
  for (const engine of requested.length ? requested : Object.keys(engines)) {
    let browser;
    try {
      if (cacheOnly && engine === 'firefox') {
        await standaloneCache(engine);
        continue;
      }
      const options = {headless:!toolbar};
      if (engine === 'chromium') {
        options.ignoreDefaultArgs = ['--disable-back-forward-cache'];
        options.args = ['--window-position=0,0', '--window-size=1100,800'];
      }
      if (engine === 'webkit') {
        options.args = ['--enable-page-cache=true'];
        if (process.env.EXACT_ROUTE_WEBKIT_EXECUTABLE)
          options.executablePath = process.env.EXACT_ROUTE_WEBKIT_EXECUTABLE;
      }
      browser = await engines[engine].launch(options);
    } catch (error) {
      console.log(JSON.stringify({engine, unavailable:String(error)}));
      failed ||= engine !== 'webkit';
      continue;
    }
    try {
      const version = browser.version();
      if (!cacheOnly || engine === 'chromium') {
        console.log(JSON.stringify({engine, version, toolbar}));
        await traces(browser, engine);
      }
      if (engine === 'firefox' || engine === 'webkit' && toolbar) await standaloneCache(engine, version);
    } catch (error) {
      console.error(engine, error);
      failed = true;
    } finally { await browser.close(); }
  }
} finally { server.stop(true); }
process.exitCode = Number(failed);
