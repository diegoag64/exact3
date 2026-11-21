import {afterAll, beforeAll, expect, test} from 'bun:test';
import {mkdirSync, mkdtempSync, rmSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join, resolve} from 'node:path';
import {suiteBrowser} from '../../../tools/browser/launch.mjs';
import {tool} from '../../../tools/browser/paths.mjs';
import awaited from './awaited.json';

const root = resolve(import.meta.dir, '../../..');
const modes = ['release', 'development'];
const fixtures = ['interaction', 'route', 'delivery', 'scalar-delivery', 'handoff'];
const sites = new Map();
const caseIds = new Set();
let browser, temp;

beforeAll(async () => {
  expect(Object.keys(awaited).filter(id => !caseIds.has(id))).toEqual([]);
  temp = mkdtempSync(join(tmpdir(), 'exact-commit-windows-'));
  const publisher = process.env.EXACT_COMMIT_WINDOWS_PUBLISHER ||
    tool(root, 'exact', ['-p', 'exact-cli', '--bin', 'exact']);
  const drawing = Bun.spawn(['cargo', 'test', '-q', '-p', 'exact-static-web', '--test',
    'commit-window-drawing', '--', '--ignored'], {
    cwd: root, env: {...process.env, CARGO_INCREMENTAL: '0', EXACT_COMMIT_WINDOWS_DRAWING: join(temp, 'drawing')},
    stdout: 'inherit', stderr: 'inherit',
  });
  expect(await drawing.exited).toBe(0);
  for (const fixture of [...fixtures, 'drawing']) for (const mode of modes) {
    const out = join(temp, fixture, mode);
    if (fixture !== 'drawing') {
      mkdirSync(join(temp, fixture), {recursive: true});
      const args = ['--static-web', 'build', join(import.meta.dir, fixture), '--out', out];
      if (mode === 'development') args.push('--dev');
      const built = Bun.spawnSync([publisher, ...args], {cwd: root});
      expect(built.exitCode, built.stdout.toString() + built.stderr.toString()).toBe(0);
    }
    const site = Bun.serve({hostname: '127.0.0.1', port: 0, async fetch(request) {
      const path = new URL(request.url).pathname;
      const file = Bun.file(join(out, path.endsWith('/') ? path + 'index.html' :
        path.includes('.') ? path : path + '/index.html'));
      return await file.exists() ? new Response(file) : new Response(null, {status: 404});
    }});
    sites.set(fixture + '/' + mode, site);
  }
  browser = await suiteBrowser();
}, 120000);

afterAll(async () => {
  try { await browser?.close(); }
  finally {
    for (const site of sites.values()) site.stop(true);
    if (temp) rmSync(temp, {recursive: true, force: true});
  }
});

function observe() {
  const by = id => document.querySelector('[data-testid="' + id + '"]');
  const faults = [], errors = [];
  addEventListener('error', event => errors.push(event.error?.name ?? event.message));
  addEventListener('unhandledrejection', event => errors.push(event.reason?.name ?? String(event.reason)));
  const press = id => {
    const button = by(id);
    if (!button?.onclick) throw Error('Missing activated button ' + id);
    button.click();
    return document.body.exact?.verdict ?? null;
  };
  let field, pane;
  const snapshot = () => {
    const input = by('draft'), scroll = by('pane');
    const nav = navigation.currentEntry;
    return {
      draftNode: input === field && field?.isConnected,
      paneNode: scroll === pane && pane?.isConnected,
      value: input?.value ?? null,
      selection: input ? [input.selectionStart, input.selectionEnd, input.selectionDirection] : null,
      focus: document.activeElement === field,
      scroll: scroll ? [scroll.scrollLeft, scroll.scrollTop, window.scrollX, window.scrollY] : null,
      inert: !!input?.closest('[inert]'),
      address: location.pathname + location.search + location.hash,
      history: [history.length, nav.key, nav.index,
        navigation.entries().map(entry => [entry.url, entry.getState() ?? null])],
      storage: [Object.entries(sessionStorage), Object.entries(localStorage), document.cookie],
      count: by('count')?.textContent,
      route: by('address')?.textContent ?? null,
      detail: by('detail')?.textContent ?? null,
      pending: by('pending')?.textContent ?? null,
      failed: by('failed')?.textContent ?? null,
      last: by('last')?.textContent ?? null,
      extra: !!by('extra'),
    };
  };
  globalThis.probe = {
    by, press, faults, errors, snapshot,
    remember() {
      field = by('draft'); pane = by('pane');
      field.setSelectionRange(1, 5, 'backward');
      pane.scrollTop = 37;
      return snapshot();
    },
  };
}

async function draft(page) {
  await page.getByTestId('draft').focus();
  await page.keyboard.insertText('typed draft');
  const before = await page.evaluate(() => probe.remember());
  expect(before).toMatchObject({
    draftNode: true, paneNode: true, focus: true, value: 'typed draft',
    selection: [1, 5, 'backward'], scroll: [0, 37, 0, 0],
  });
  return before;
}

const settled = page => page.evaluate(() => new Promise(resolve =>
  requestAnimationFrame(() => requestAnimationFrame(resolve))));
const press = (page, id) => page.evaluate(id => probe.press(id), id);
function developmentVerdict(mode, observed, expected) {
  if (mode === 'development') expect(observed).toBe(expected);
}

function expectFields(failures, entry = []) {
  if (Array.isArray(entry)) expect(failures).toEqual(entry);
  else expect(failures.filter(field => !Object.hasOwn(entry.either, field))).toEqual(entry.required);
}

test('awaited fields reject a newly passing case or a different change', () => {
  const entry = awaited['handoff install stamp/release'];
  expectFields(['history'], entry);
  expectFields(['focus', 'history'], entry);
  for (const failures of [[], ['focus'], ['focus', 'history', 'value']]) {
    expect(() => expectFields(failures, entry)).toThrow('expect(received).toEqual(expected)');
  }
});

function add(name, fixture, run, selectedModes = modes) {
  for (const mode of selectedModes) {
    const id = name + '/' + mode;
    caseIds.add(id);
    test((awaited[id] ? 'awaited: ' : '') + id, async () => {
      const page = await browser.newPage();
      try {
        await page.addInitScript(observe);
        const url = sites.get(fixture + '/' + mode).url.href;
        const {before, after, extra = {}, detail = {}} = await run(page, url, mode);
        const failures = Object.keys(before).filter(key =>
          JSON.stringify(before[key]) !== JSON.stringify(after[key]));
        for (const [key, agrees] of Object.entries(extra)) if (!agrees) failures.push(key);
        failures.sort();
        console.info('COMMIT_WINDOW ' + id + ' ' + JSON.stringify({failures, ...detail}));
        expectFields(failures, process.env.EXACT_WEB_COMMIT_WINDOWS_STRICT === '1' ? [] : awaited[id]);
      } finally {
        await page.context().close();
      }
    }, 20000);
  }
}

async function ready(page, url) {
  await page.goto(url);
  await page.waitForFunction(() => !!probe.by('advance')?.onclick);
}

async function recover(page, before) {
  const verdict = await press(page, 'advance');
  await settled(page);
  const after = await page.evaluate(() => probe.snapshot());
  return {verdict, count: after.count, fromSavedCount: after.count === String(Number(before.count) + 1)};
}

async function showPopover(page) {
  await page.evaluate(() => {
    const dialog = probe.by('dialog');
    dialog.setAttribute('popover', 'manual');
    dialog.showPopover();
    if (!dialog.matches(':popover-open') || dialog.open) throw Error('Expected a live nonmodal popover');
    const native = dialog.showModal;
    dialog.showModal = function () {
      try { return native.call(this); }
      catch (error) { probe.faults.push(error.name); throw error; }
    };
  });
}

add('preparation refusal control', 'interaction', async (page, url, mode) => {
  await ready(page, url);
  const before = await draft(page);
  const verdict = await press(page, 'invalid');
  developmentVerdict(mode, verdict, 'CommitRefused');
  const after = await page.evaluate(() => probe.snapshot());
  const recovery = await recover(page, before);
  return {before, after, extra: {recovery: recovery.fromSavedCount}, detail: {verdict, recovery}};
});

add('releaseDialogs', 'interaction', async (page, url, mode) => {
  await ready(page, url);
  await showPopover(page);
  const before = await draft(page);
  const verdict = await press(page, 'reveal');
  developmentVerdict(mode, verdict, 'CommitRefused');
  expect(await page.evaluate(() => probe.faults)).toEqual(['InvalidStateError']);
  const after = await page.evaluate(() => probe.snapshot());
  const recovery = await recover(page, before);
  return {before, after, extra: {recovery: recovery.fromSavedCount}, detail: {verdict, recovery}};
});

for (const fault of ['moved cursor', 'invalid attribute', 'invalid tag']) {
  add('patch ' + fault, 'interaction', async (page, url, mode) => {
    await ready(page, url);
    const before = await draft(page);
    await page.evaluate(fault => {
      const cursor = probe.by('cursor'), parent = cursor.parentNode;
      const setAttribute = Element.prototype.setAttribute, create = document.createElement;
      const insert = Node.prototype.insertBefore, count = probe.by('count');
      if (fault === 'invalid tag') {
        document.createElement = function (tag, ...args) {
          if (count.textContent === '0') return create.call(this, tag, ...args);
          document.createElement = create;
          try { return create.call(this, 'invalid tag'); }
          catch (error) { probe.faults.push(error.name); throw error; }
        };
      } else {
        Element.prototype.setAttribute = function (name, value) {
          if (name !== 'data-testid' || value !== 'extra') return setAttribute.call(this, name, value);
          Element.prototype.setAttribute = setAttribute;
          if (fault === 'moved cursor') {
            const listener = () => document.createDocumentFragment().append(cursor);
            parent.addEventListener('before-row-connect', listener, {once: true});
            parent.dispatchEvent(new Event('before-row-connect'));
          }
          try { return setAttribute.call(this, fault === 'invalid attribute' ? 'invalid name' : name, value); }
          catch (error) { probe.faults.push(error.name); throw error; }
        };
        if (fault === 'moved cursor') Node.prototype.insertBefore = function (node, sibling) {
          try { return insert.call(this, node, sibling); }
          catch (error) {
            if (this === parent && sibling === cursor) {
              probe.faults.push(error.name);
              Node.prototype.insertBefore = insert;
              insert.call(parent, cursor, null);
            }
            throw error;
          }
        };
      }
    }, fault);
    const verdict = await press(page, 'insert');
    developmentVerdict(mode, verdict, 'CommitRefused');
    expect(await page.evaluate(() => probe.faults)).toEqual([
      fault === 'moved cursor' ? 'NotFoundError' : 'InvalidCharacterError',
    ]);
    const after = await page.evaluate(() => probe.snapshot());
    const recovery = await recover(page, before);
    return {before, after, extra: {recovery: recovery.fromSavedCount}, detail: {verdict, recovery}};
  });
}

add('tick clock release', 'interaction', async (page, url, mode) => {
  await page.addInitScript(() => {
    const original = setTimeout.bind(window);
    globalThis.clockCalls = [];
    globalThis.exactClock = {
      now: () => globalThis.clockNow ?? performance.now(),
      clear: handle => clearTimeout(handle),
      set(callback, delay) {
        clockCalls.push(delay);
        if (globalThis.refuseClock) {
          globalThis.refuseClock = false;
          try { return original(Symbol('uncoercible handler'), delay); }
          catch (error) { probe.faults.push(error.name); throw error; }
        }
        return original(callback, delay);
      },
    };
  });
  await ready(page, url);
  const before = await draft(page);
  await page.evaluate(() => {
    globalThis.refuseClock = true;
    globalThis.clockNow = 0;
  });
  const verdict = await press(page, 'arm');
  developmentVerdict(mode, verdict, 'CommitRefused');
  const trigger = await page.evaluate(() => ({faults: probe.faults, calls: clockCalls}));
  expect(trigger.faults).toEqual(['TypeError']);
  expect(trigger.calls).toEqual([300]);
  const after = await page.evaluate(() => probe.snapshot());
  const retry = await page.evaluate(() => {
    globalThis.clockNow = 100;
    const verdict = probe.press('arm');
    return {verdict, count: probe.snapshot().count, delays: clockCalls.slice()};
  });
  developmentVerdict(mode, retry.verdict, 'Accepted');
  expect(retry.delays).toHaveLength(2);
  return {before, after, extra: {deadline: retry.delays[1] === 300, recovery: retry.count === '1'},
    detail: {verdict, retry}};
});

add('timer turn releaseDialogs', 'interaction', async (page, url, mode) => {
  await ready(page, url);
  await showPopover(page);
  await draft(page);
  const {before, verdict} = await page.evaluate(() => ({
    verdict: probe.press('arm'), before: probe.snapshot(),
  }));
  developmentVerdict(mode, verdict, 'Accepted');
  expect(before.count).toBe('1');
  await page.waitForFunction(() => probe.faults.length === 1);
  expect(await page.evaluate(() => probe.faults)).toEqual(['InvalidStateError']);
  const after = await page.evaluate(() => probe.snapshot());
  await page.evaluate(() => probe.by('dialog').hidePopover());
  const recovery = await recover(page, before);
  return {before, after, extra: {recovery: recovery.fromSavedCount}, detail: {recovery}};
});

function rejectHistory(api, when) {
  const object = api === 'updateCurrentEntry' ? Navigation.prototype : History.prototype;
  const native = object[api];
  object[api] = function (...args) {
    if (!when(...args)) return native.apply(this, args);
    object[api] = native;
    try {
      if (api === 'updateCurrentEntry') {
        return native.call(this, {state: {...args[0].state, uncloneable: () => {}}});
      }
      return native.call(this, args[0], '', 'https://publication.example/detail');
    } catch (error) {
      probe.faults.push(error.name);
      throw error;
    }
  };
}

for (const api of ['pushState', 'updateCurrentEntry']) {
  add('stamp ' + api, 'route', async (page, url, mode) => {
    await ready(page, url);
    const before = await draft(page);
    await page.evaluate(`(${rejectHistory})(${JSON.stringify(api)}, () => ${api === 'pushState' ? 'true' : 'location.pathname === "/detail"'})`);
    const verdict = await press(page, 'move');
    developmentVerdict(mode, verdict, 'CommitRefused');
    expect(await page.evaluate(() => probe.faults)).toEqual([api === 'pushState' ? 'SecurityError' : 'DataCloneError']);
    // Chromium clears focus from the covered draft after updating layout.
    await settled(page);
    const after = await page.evaluate(() => probe.snapshot());
    const recovery = await recover(page, before);
    return {before, after, extra: {recovery: recovery.fromSavedCount}, detail: {verdict, recovery}};
  });
}

add('scopeRetire before releaseDialogs', 'route', async (page, url, mode) => {
  await page.addInitScript(() => {
    const remove = Map.prototype.delete;
    Map.prototype.delete = function (key) {
      const retired = globalThis.probe?.retired;
      if (retired && String(key).startsWith('binding:') && this.get(key)?.value === 'typed draft') {
        retired.push(String(key));
      }
      return remove.call(this, key);
    };
  });
  await ready(page, url);
  await showPopover(page);
  const before = await draft(page);
  await page.evaluate(() => {probe.retired = [];});
  const verdict = await press(page, 'retire');
  developmentVerdict(mode, verdict, 'CommitRefused');
  const {faults, retired} = await page.evaluate(() => ({faults: probe.faults, retired: probe.retired}));
  expect(faults).toEqual(['InvalidStateError']);
  const after = await page.evaluate(() => probe.snapshot());
  const recovery = await recover(page, before);
  return {before, after, extra: {recovery: recovery.fromSavedCount, retired: retired.length === 0},
    detail: {verdict, retired, recovery}};
});

add('currententrychange re-entrant preparation', 'route', async (page, url, mode) => {
  await ready(page, url);
  const before = await draft(page);
  const {verdict, nested, capturedHistory} = await page.evaluate(() => {
    const nested = [];
    let capturedHistory;
    navigation.addEventListener('currententrychange', () => {
      capturedHistory = probe.snapshot().history;
      const count = probe.by('count').textContent;
      const verdict = probe.press('advance');
      nested.push([count, probe.by('count').textContent, verdict]);
    }, {once: true});
    const verdict = probe.press('refuse-move');
    return {verdict, nested, capturedHistory};
  });
  expect(nested).toHaveLength(1);
  developmentVerdict(mode, verdict, 'CommitRefused');
  expect(nested[0][0]).toBe(before.count);
  expect(capturedHistory.slice(0, 3)).toEqual(before.history.slice(0, 3));
  // The listener runs after departure captures focus and scroll for the current entry.
  before.history = capturedHistory;
  before.count = String(Number(before.count) + 1);
  const after = await page.evaluate(() => probe.snapshot());
  const recovery = await recover(page, before);
  return {before, after, extra: {recovery: recovery.fromSavedCount, synchronousWrite: nested[0][0] === nested[0][1]},
    detail: {verdict, nested, recovery}};
});

for (const fixture of ['delivery', 'scalar-delivery']) {
  add('failedTurn ' + fixture, fixture, async (page, url, mode) => {
    let respond;
    const offered = new Promise(resolve => respond = resolve);
    await page.route('https://publication.example/reply', route => {
      respond(route);
    });
    await ready(page, url);
    await draft(page);
    const before = await page.evaluate(() => {
      const set = Map.prototype.set, report = console.error, fetch = window.fetch, then = Promise.prototype.then;
      const deliveries = new WeakSet();
      window.fetch = function (address, ...args) {
        const pending = fetch.call(this, address, ...args);
        if (address === 'https://publication.example/reply') deliveries.add(pending);
        return pending;
      };
      Promise.prototype.then = function (accept, refuse) {
        if (!deliveries.has(this)) return then.call(this, accept, refuse);
        const next = then.call(this, typeof accept === 'function' ? value => {
          const result = accept(value);
          if (value?.status === 200) then.call(Promise.resolve(result), verdict => {
            if (typeof verdict === 'string') probe.deliveryVerdict = verdict;
          }, () => {});
          return result;
        } : accept, refuse);
        deliveries.add(next);
        return next;
      };
      probe.cache = [];
      probe.reported = [];
      Map.prototype.set = function (key, entry) {
        if (entry?.value?.attrs?.['data-testid'] === 'failed') probe.cache.push({map: this, key, entry});
        return set.call(this, key, entry);
      };
      console.error = function (error, ...rest) {
        probe.reported.push(error?.message ?? String(error));
        return report.call(this, error, ...rest);
      };
      const verdict = probe.press('request');
      return {verdict, snapshot: probe.snapshot()};
    });
    developmentVerdict(mode, before.verdict, 'Accepted');
    const reply = await offered;
    expect(before.snapshot.pending).toBe('true');
    await reply.fulfill({json: fixture === 'delivery' ? {divisor: 0} : 0,
      headers: {'access-control-allow-origin': '*'}});
    await page.waitForFunction(() => probe.reported.length > 0 && typeof probe.deliveryVerdict === 'string');
    const outcome = await page.evaluate(() => ({
      errors: probe.reported,
      unpublished: probe.cache.some(({map, key, entry}) => map.get(key) === entry && entry.value.text === 'true'),
      verdict: probe.deliveryVerdict,
      exposedVerdict: document.body.exact?.verdict ?? null,
    }));
    expect(outcome.errors).toEqual(['RangeCount']);
    expect(['CommitRefused', 'Accepted']).toContain(outcome.verdict);
    developmentVerdict(mode, outcome.exposedVerdict, outcome.verdict);
    const after = await page.evaluate(() => probe.snapshot());
    const blocked = await recover(page, before.snapshot);
    developmentVerdict(mode, blocked.verdict, 'CommitRefused');
    expect(blocked.count).toBe(before.snapshot.count);
    const reset = await press(page, 'reset');
    developmentVerdict(mode, reset, 'Accepted');
    expect(await page.getByTestId('pending').textContent()).toBe('false');
    const recovery = await recover(page, before.snapshot);
    return {before: before.snapshot, after, extra: {unpublishedCache: !outcome.unpublished,
      recovery: recovery.fromSavedCount, deliveryVerdict: outcome.verdict === 'CommitRefused'}, detail: {outcome, recovery}};
  });
}

for (const abort of [false, true]) {
  add(abort ? 'delivery native abort control' : 'delivery accepted control', 'delivery',
    async (page, url, mode) => {
      const urlOfReply = 'https://publication.example/reply';
      let receive;
      const offered = new Promise(resolve => receive = resolve);
      await page.route(urlOfReply, route => { receive(route); });
      await ready(page, url);
      const before = await draft(page);
      developmentVerdict(mode, await press(page, 'request'), 'Accepted');
      const route = await offered;
      if (abort) {
        const failed = page.waitForEvent('requestfailed', request => request.url() === urlOfReply);
        developmentVerdict(mode, await press(page, 'reset'), 'Accepted');
        expect((await failed).failure()?.errorText).toBe('net::ERR_ABORTED');
      } else {
        await route.fulfill({json: {divisor: 4}, headers: {'access-control-allow-origin': '*'}});
        await page.waitForFunction(() => probe.by('last')?.textContent === '3');
        before.last = '3';
      }
      await settled(page);
      const after = await page.evaluate(() => probe.snapshot());
      const recovery = await recover(page, before);
      return {before, after, extra: {recovery: recovery.fromSavedCount}, detail: {recovery}};
    });
}

add('drawing commitView wrapper', 'drawing', async (page, url) => {
  await ready(page, url);
  await page.waitForFunction(() => probe.by('first-canvas')?.querySelector('canvas')?.getAttribute('aria-hidden') === 'true');
  const before = await draft(page);
  await page.evaluate(() => {
    const observe = ResizeObserver.prototype.observe;
    ResizeObserver.prototype.observe = function (target) {
      if (target !== probe.by('next-canvas')) return observe.call(this, target);
      ResizeObserver.prototype.observe = observe;
      try { return observe.call(this, null); }
      catch (error) { probe.faults.push(error.name); throw error; }
    };
  });
  const verdict = await press(page, 'redraw');
  const faults = await page.evaluate(() => ({faults: probe.faults, errors: probe.errors}));
  expect(faults.faults).toEqual(['TypeError']);
  const after = await page.evaluate(() => probe.snapshot());
  const recovery = await recover(page, before);
  return {before, after, extra: {unhandledError: faults.errors.length === 0, recovery: recovery.fromSavedCount},
    detail: {verdict, recovery, faults}};
});

add('startup route stamp', 'route', async (page, url) => {
  const html = await (await fetch(url)).text();
  const activation = [...html.matchAll(/<script>([\s\S]*?)<\/script>/g)]
    .filter(([, script]) => script.includes('function commitView()'));
  expect(activation).toHaveLength(1);
  let resume;
  const held = new Promise(resolve => resume = resolve);
  await page.route(url, route => route.fulfill({contentType: 'text/html', body:
    html.replace(activation[0][0], '<script src="/activation.js"></script>')}));
  await page.route(url + 'activation.js', async route => {
    await held;
    await route.fulfill({contentType: 'text/javascript', body: activation[0][1]});
  });
  await page.goto(url, {waitUntil: 'commit'});
  let before;
  try {
    before = await draft(page);
    await page.evaluate(`(${rejectHistory})('updateCurrentEntry', () => true)`);
  } finally { resume(); }
  await page.waitForLoadState();
  await page.waitForFunction(() => probe.faults.length === 1);
  expect(await page.evaluate(() => probe.faults)).toEqual(['DataCloneError']);
  const after = await page.evaluate(() => probe.snapshot());
  const recovery = await recover(page, before);
  const record = await page.evaluate(() => navigation.currentEntry.getState());
  expect(record.router.stack.at(-1)[2]).toBe('/');
  return {before, after, extra: {recovery: recovery.fromSavedCount}, detail: {recovery}};
});

add('handoff install stamp', 'handoff', async (page, url, mode) => {
  await ready(page, url);
  const before = await draft(page);
  await page.evaluate(`(${rejectHistory})('updateCurrentEntry', options => !!options.state.router)`);
  const result = await page.evaluate(() => navigation.navigate('/detail').finished.then(
    () => 'finished', error => error.name));
  expect(await page.evaluate(() => probe.faults)).toEqual(['DataCloneError']);
  if (mode === 'release') expect(result).toBe('DataCloneError');
  await settled(page);
  const after = await page.evaluate(() => probe.snapshot());
  const recovery = await recover(page, before);
  return {before, after, extra: {recovery: recovery.fromSavedCount}, detail: {result, recovery}};
});

add('handoff aborted fetch control', 'handoff', async (page, url) => {
  let begin, resume;
  const started = new Promise(resolve => begin = resolve);
  const held = new Promise(resolve => resume = resolve);
  await page.route('**/regions/*.js', async route => {
    begin();
    await held;
    try { await route.continue(); } catch (error) {
      if (!/closed|abort|handled/i.test(error.message)) throw error;
    }
  });
  try {
    await ready(page, url);
    const before = await draft(page);
    await page.evaluate(() => {
      navigation.addEventListener('navigate', event => {
        if (new URL(event.destination.url).pathname === '/detail') {
          event.signal.addEventListener('abort', () => { probe.aborted = true; }, {once: true});
        }
      }, {once: true});
      probe.finished = navigation.navigate('/detail').finished.then(() => 'finished', error => error.name);
    });
    await started;
    await page.evaluate(() => window.stop());
    expect(await page.evaluate(() => probe.finished)).toBe('AbortError');
    expect(await page.evaluate(() => probe.aborted)).toBe(true);
    const after = await page.evaluate(() => probe.snapshot());
    const recovery = await recover(page, before);
    return {before, after, extra: {recovery: recovery.fromSavedCount}, detail: {recovery}};
  } finally { resume(); }
}, ['release']);
