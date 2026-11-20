// The emitted route session beside its model: `bun web/tests/routes/model/emitted.mjs`.
//
// A fixture app is published for a routes table, in development so the page offers its route
// hook, and its script runs over an in-memory session history. After every event the address, the
// entries, the live router, and each entry's recorded router and kept values are compared with the
// model under TODAY's rules. A dedicated sequence reads the departing entry's focus fields in each form.
// The route check crate publishes all fixtures before the comparison runs.
import assert from 'node:assert/strict';
import vm from 'node:vm';
import { execFileSync } from 'node:child_process';
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { Node } from '../../saves-hostless.mjs';
import { world, apply, see, topOf, TODAY, RULE, SCALAR_SCHEMA } from './session.mjs';
import { once } from '../../support/differential.mjs';
import { privateDraft, sequences, SHOP, TABS } from './sequences.mjs';
import { delivery, deliveryFixtures } from './delivery.mjs';

const here = import.meta.dirname, repo = resolve(here, '../../../..');
const ROWS = [['home', '/'], ['other', '/other'], ['a', '/a', 'home'], ['b', '/b', 'home'], ['more', '/a/more', 'a']];
const SCALAR = ROWS.filter((r) => r[0] !== 'other');

const awaiting = {
  "swallowed receipt": [
    23,
    "adverse schedule agrees with the route model",
    null
  ],
  "dropped request": [
    24,
    "adverse schedule agrees with the route model",
    null
  ],
  "identical receipt restores once": [
    25,
    "Expected values to be strictly deep-equal:",
    null
  ],
  "receipt before an intermediate refusal": [
    27,
    "adverse schedule agrees with the route model",
    null
  ],
  "throwing fallback": [
    28,
    "adverse schedule agrees with the route model",
    null
  ],
  "a requested Back the browser refuses rewrites the current entry": [
    29,
    [
      "back",
      null,
      "reject"
    ],
    2
  ],
  "refusing the follow-up Back rewrites the intermediate entry": [
    30,
    [
      "reject"
    ],
    6
  ]
};
const comparable = sequences.filter(([, , events]) => !events.some(([kind]) => kind === 'edit'));
const scalarWitnesses = sequences.filter((row) => row[5]);
const actionKey = ([kind, a, b]) => kind === 'set' ? kind + ':' + a + ':' + b : kind + ':' + a;
const scalarActions = new Map([...scalarWitnesses.map(([, , events]) => events), privateDraft.events].flatMap((events) => events
  .filter(([kind]) => ['push', 'go', 'set'].includes(kind))
  .map((event) => {
    const [kind, a, b] = event;
    return [actionKey(event), kind === 'set' ? a + ' = ' + JSON.stringify(b) : `nav = ${kind}(nav, ${JSON.stringify(a)})`];
  })));
const scalarButtons = [...scalarActions.keys()];
const fixtures = new Map();
function fixture(rows, form, schema = SCALAR_SCHEMA, scroll = false) {
  const key = JSON.stringify([rows, form, schema, scroll]);
  if (!fixtures.has(key)) fixtures.set(key, { rows, form, schema, scroll, id: String(fixtures.size) });
  return fixtures.get(key);
}
for (const [, { routes, form = 'expanded', schema }, events] of comparable) {
  fixture(routes, form, schema);
  for (const [kind, rows, published] of events) if (kind === 'publish') fixture(rows, form, published);
}
fixture(ROWS, 'expanded');
fixture(SCALAR, 'scalar');
const SINGLE = [['home', '/']];
fixture(SINGLE, 'scalar');
fixture(TABS, 'expanded', undefined, true);
fixtures.set('scalar-witness', { rows: SHOP, form: 'scalar', schema: SCALAR_SCHEMA, id: 'scalar-witness' });

// ---- A fixture for a table. The expanded form selects tabs and Back; the scalar form has neither.
function contract(rows, form, schema, scroll, actions) {
  const lines = ['routes nav'];
  const under = (parent, depth) => {
    for (const [name, pattern, p = null] of rows) {
      if (p !== parent) continue;
      lines.push(`${'  '.repeat(depth)}${parent === null ? 'tab ' : ''}${name} "${pattern}"`);
      under(name, depth + 1);
    }
  };
  under(null, 1);
  const expanded = form !== 'scalar';
  const initialize = {number:'0',string:'""'};
  const excluded = (schema.exclusions ?? []).map(i => schema.roots[i][0]);
  return [...lines, '', 'component Fixture',
    ...schema.roots.map(([name,type]) => `  state ${name} = ${initialize[type]}`),
    ...excluded.flatMap(name => [`  action edit_${name}(value: string)`, `    ${name} = value`]),
    ...(actions.length ? ['  state secret = ""', '  action editSecret(value: string)', '    secret = value'] : []),
    ...(expanded ? ['  action pick(name: string)', '    nav = select(nav, name)'] : []),
    '  action bump', '    count = count + 1', '  action idle', '    count = count',
    ...actions.flatMap((body, i) => [`  action witness${i}`, '    ' + body]),
    '  view', actions.length ? '    main' : '    main navigationKey=`${top(nav).id}`',
    ...(expanded ? ['      button appearance="none" press=pick("home") testId="tab-home"', '        text "Home"'] : []),
    '      button appearance="none" press=bump testId="bump"', '        text `${count}`', '      button press=idle testId="idle"', '        text "Idle"', '      h1 "Route"',
    ...schema.roots.slice(1).map(([name]) => `      text \`${'${'}${name}}\``),
    ...excluded.map(name => `      input type="password" value=${name} input=edit_${name} aria-label="Private draft"`),
    ...(scroll ? ['      column height=40 overflow-y="auto"', '        text "Scroll" height=80'] : []),
    ...(actions.length ? ['      text secret testId="private-model"', '      text top(nav).url testId="route"',
      '      input type="password" value=secret input=editSecret aria-label="Password"'] : []),
    ...actions.flatMap((_, i) => [`      button press=witness${i} testId="witness${i}"`, '        text "Apply"']),
    '      link href="/" testId="link-home"', '        text "Home"',
    ...(expanded ? ['      for t in nav.tabs key=t.name', '        for e in t.stack key=e.id', '          column navigationKey=`${e.id}`', '            text e.name'] : ['      text top(nav).name']),
    ''].join('\n');
}
function prepare(work, selection) {
  const manifest = readFileSync(join(here, '../history-app.json'));
  for (const { rows, form, schema, scroll, id } of selection === 'orders' ? [] : fixtures.values()) {
    const app = join(work, id);
    mkdirSync(app);
    writeFileSync(join(app, 'app.json'), manifest);
    writeFileSync(join(app, 'app.contract'), contract(rows, form, schema, scroll, id === 'scalar-witness' ? [...scalarActions.values()] : []));
  }
  for (const [id, source] of Object.entries(deliveryFixtures)) {
    if ((selection === 'orders') !== id.startsWith('order-')) continue;
    const app = join(work, 'delivery-' + id);
    mkdirSync(app);
    writeFileSync(join(app, 'app.json'), manifest);
    writeFileSync(join(app, 'app.contract'), source);
  }
}

const sites = new Map();
function publication(work, rows, form, schema, scroll) {
  return site(join(work, fixture(rows, form, schema, scroll).id, 'site'));
}

export function site(out, prepareScript, variant = '') {
  const key = out + variant;
  if (!sites.has(key)) {
    const table = JSON.parse(readFileSync(join(out, 'routes.json'))), scripts = new Map(), compiled = new Map();
    const script = (path, mutate) => {
      const segments = path.split('/');
      const row = table.find((r) => !r.redirect && r.pattern.split('/').length === segments.length
        && r.pattern.split('/').every((p, i) => (p.startsWith(':') ? !!segments[i] : p === segments[i])));
      if (!row) throw Error('no published document at ' + path);
      if (!scripts.has(row.document)) {
        const source = readFileSync(join(out, row.document), 'utf8').split('<script>')[1].split('</script>')[0];
        scripts.set(row.document, prepareScript ? prepareScript(source) : source);
      }
      const source = scripts.get(row.document);
      if (mutate) return new vm.Script(mutate(source));
      if (!compiled.has(row.document)) compiled.set(row.document, new vm.Script(source));
      return compiled.get(row.document);
    };
    sites.set(key, { script });
  }
  return sites.get(key);
}

export class Pane extends Node {
  get isConnected() { return true; }
  closest() { for (let n = this; n; n = n.parentElement) if (n.inert || n.getAttribute('inert') !== null || n.getAttribute('hidden') !== null) return n; return null; }
  getClientRects() { return this.closest() ? [] : [{}]; }
}

// ---- The emitted session over an in-memory session history.
function emitted(site, seed, mutate, walk = false, authored = false) {
  const b = { entries: [], at: -1, keys: 0 }, origin = 'https://routes.invalid';
  const current = () => b.entries[b.at];
  let listeners, windowListeners, root, hook, focusPath, queued, active, dropStamp = false;
  let blockReceipt, failReplace, focusCount, timers, lastReceipt, walkContext;
  let submission, nextSerial = 0, forgotten, settled, turns, publications, entryWrites, historyWork;
  const click = id => {
    const node = root.querySelector('[data-testid='+id+']');
    assert.ok(node, 'authored button ' + id);
    return node.click();
  };
  const raise = () => { throw Error('refused replacement'); };
  const location = {
    origin,
    get hash() { return new URL(current().url, origin).hash; },
    get pathname() { return new URL(current().url, origin).pathname; },
    get search() { return new URL(current().url, origin).search; },
  };
  const view = (e, index) => ({ index, key: e.key, id: e.id, url: origin + e.url, getState() {
    historyWork?.reads.push(e.key);
    return e.record === undefined ? undefined : structuredClone(e.record);
  } });
  const fire = (name, event) => {
    let stopped = false;
    const delivered = {...event, stopImmediatePropagation() { stopped = true; }};
    for (const f of listeners[name]) {
      f(delivered);
      if (stopped) break;
    }
  };
  const local = (url) => { const u = new URL(url, origin + current().url); return u.pathname + u.search; };
  const navigation = {
    get currentEntry() { return view(current(), b.at); },
    get transition() { return active?.transition ?? null; },
    entries() {
      if (historyWork) historyWork.scans++;
      return b.entries.map(view);
    },
    updateCurrentEntry({ state }) {
      if (!dropStamp) current().record = structuredClone(state);
      if (walk) entryWrites.push([current().key, current().url, state.router?.stack.at(-1)[0], state.visitState?.[0]]);
      fire('currententrychange', { from: view(current(), b.at) });
    },
    addEventListener(name, f) { listeners[name].push(f); },
    traverseTo(key, options) {
      const result = submission;
      submission = undefined;
      if (result === 'throw') throw Error('refused submission');
      const committed = Promise.withResolvers(), finished = Promise.withResolvers();
      committed.promise.catch(() => {});
      finished.promise.catch(() => {});
      active = { key, options, committed, finished, serial: nextSerial++, transition: { finished: finished.promise } };
      queued.push(active);
      if (result !== 'absent') return {committed: committed.promise, finished: finished.promise};
    },
  };
  const departure = (navigationType, url) => ({ navigationType, canIntercept: false, hashChange: false, downloadRequest: null, sourceElement: null, destination: { url: origin + url }, preventDefault() {}, intercept() {} });
  const history = {
    get state() { return current().state ?? null; },
    pushState(state, _, raw) {
      const url = local(raw);
      fire('navigate', departure('push', url));
      b.entries.length = ++b.at;
      b.entries.push({ key: 'k' + b.keys++, id: b.keys, url, state });
      fire('currententrychange', { navigationType: 'push' });
    },
    replaceState(state, _, raw) {
      if (failReplace) raise();
      const url = local(raw);
      fire('navigate', departure('replace', url));
      Object.assign(current(), { url, state, id: 'r' + b.keys++, record: undefined });
      fire('currententrychange', { navigationType: 'replace' });
    },
    go(delta) { traverse(b.at + delta); },
  };
  function arrival(index) {
    if (!b.entries[index]) return;
    if (index === b.at) return;
    const from = view(current(), b.at);
    b.at = index;
    lastReceipt = { navigationType: 'traverse', from };
    fire('currententrychange', lastReceipt);
    blockReceipt = false;
  }
  function traverse(index, request, announce) {
    if (!b.entries[index] || index === b.at) return;
    const destination = b.entries[index];
    fire('navigate', { ...departure('traverse', destination.url), destination: view(destination, index),
      userInitiated: announce?.[5] ?? !request, canIntercept: announce?.[6] ?? false,
      isTrusted: announce?.[7], info: request?.options?.info });
    arrival(index);
  }
  async function replay(trace, toolbarOffset) {
    const starts = trace.filter(([kind]) => kind === 'submit');
    if (queued.length !== starts.length) return null;
    const requests = new Map(starts.map(([,label], i) => [label, queued[i]]));
    const keys = new Map(starts.map(([,label,key]) => [key, requests.get(label).key]));
    if (new Set(queued.map(request => request.key)).size !== keys.size ||
        starts.some(([,label,key]) => keys.get(key) !== requests.get(label).key)) return null;
    const indexFor = key => b.entries.findIndex(entry => entry.key === keys.get(key));
    const toolbar = trace.find(([kind,type,token]) => kind === 'navigate' && type === 'traverse' && token === null);
    if (toolbar) {
      const index = indexFor(starts[0][2]) + toolbarOffset;
      if (!b.entries[index]) return null;
      keys.set(toolbar[3], b.entries[index].key);
    }
    const results = [];
    const terminal = new Set(trace.filter(([type]) => type === 'committed' || type === 'committed rejected')
      .map(([,label]) => requests.get(label)));
    queued = queued.filter(request => !terminal.has(request));
    if (terminal.has(active)) active = null;
    for (const [kind, a, c, d, , userInitiated, canIntercept, isTrusted] of trace) {
      if (kind === 'navigate' && a === 'traverse') {
        const index = indexFor(d), entry = b.entries[index];
        assert.ok(entry, 'recorded navigate target exists');
        fire('navigate', { ...departure('traverse', entry.url), destination: view(entry, index),
          userInitiated, canIntercept, isTrusted, info: requests.get(c)?.options?.info });
      } else if (kind === 'currententrychange' && a === 'traverse') {
        const index = indexFor(c), entry = b.entries[index];
        assert.ok(entry, 'recorded current entry exists');
        assert.notEqual(index, b.at, 'recorded entry change moves the browser');
        const before = turns, address = entry.url;
        arrival(index);
        results.push({ person: toolbar?.[3] === c, turns: turns - before, address,
          top: root.querySelector('[data-testid=top]').textContent });
      } else if (['committed','finished','committed rejected','finished rejected'].includes(kind)) {
        const [phase, rejected] = kind.split(' ');
        const promise = requests.get(a)[phase];
        if (rejected) promise.reject(new DOMException('recorded traversal rejection', c));
        else {
          const index = indexFor(c);
          promise.resolve(view(b.entries[index], index));
        }
        // Promise reactions can run before the next browser dispatch.
        await Promise.resolve();
      }
    }
    return results;
  }
  function reject(request) {
    request.committed.reject(Error('refused traversal'));
    request.finished.reject(Error('refused traversal'));
  }
  function confirm(index = 0, duplicate = false, hold = false) {
    const request = queued[index];
    if (!request) return;
    if (!duplicate) queued.splice(index, 1);
    if (request === active) active = null;
    const at = b.entries.findIndex((e) => e.key === request.key);
    settled = request;
    if (at < 0) reject(request);
    else {
      traverse(at, request);
      if (!hold) { request.committed.resolve(); request.finished.resolve(); }
    }
  }
  async function tick() {
    await Promise.resolve();
    for (const timer of timers.splice(0)) timer();
    await Promise.resolve();
  }
  function boot() {
    if (historyWork) historyWork = { start: performance.now(), scans: 0, reads: [] };
    listeners = { navigate: [], currententrychange: [event => {
      if (blockReceipt && event.navigationType === 'traverse') event.stopImmediatePropagation();
    }] };
    windowListeners = {};
    queued = []; timers = []; active = lastReceipt = settled = null; blockReceipt = failReplace = false; focusCount = [];
    forgotten = []; turns = 0; publications = 0; entryWrites = [];
    if (walk) windowListeners.pageshow = [() => { if (submission) click(submission); submission = undefined; }];
    const document = { head: { insertAdjacentHTML() {} }, createElement(tag) {
      const pane = new Pane(tag, this), focus = pane.focus;
      pane.focus = (...args) => { focusCount.push(location.pathname); focus.apply(pane, args); };
      return pane;
    }, activeElement: null };
    root = document.body = new Pane('body', document);
    document.currentScript = { parentElement: root, remove() {} };
    const context = vm.createContext({
      document, location, history, navigation, console, crypto, URL, AbortController, DOMException, structuredClone, performance, setTimeout: f => timers.push(f), clearTimeout() {},
      requestAnimationFrame() {}, scrollTo() {}, getComputedStyle: () => ({ visibility: 'visible' }), scrollX: 0, scrollY: 0,
      MutationObserver: class { observe() {} disconnect() {} },
      addEventListener(name, f) { (windowListeners[name] ??= []).push(f); },
      fetch: () => new Promise(() => {}),
    });
    context.self = context;
    if (walk) walkContext = Object.assign(context, {
      countTurn: () => { turns++; }, countPublication: () => { publications++; },
      dropForward: () => { b.entries.length = b.at + 1; },
    });
    site.script(location.pathname, mutate).runInContext(context);
    hook = root.routeCheck;
    if (!walk && !authored && !hook?.move) throw Error('the page offers no route hook');
  }
  const leave = (kind, url) => { fire('navigate', departure(kind, url)); for (const f of windowListeners.pagehide ?? []) f({ persisted: false }); };
  function event([kind, a, c]) {
    if (kind === 'cold') {
      if (b.at >= 0) leave('push', a);
      b.entries.length = ++b.at;
      b.entries.push({ key: 'k' + b.keys++, id: b.keys, url: a, record: c && {host:c.host,visitState:[c.kept?.count]} });
      boot();
    } else if (['push', 'replace', 'go', 'open', 'select', 'back'].includes(kind)) {
      // The browser carries out requested traversals in order: `hold` leaves one queued for
      // `confirm`, and `reject` drops it.
      const held = queued.length;
      dropStamp = seed && kind === 'push';
      try {
        if (authored) click('witness' + scalarButtons.indexOf(actionKey([kind, a])));
        else hook.move(kind, a ?? '');
      } finally { dropStamp = false; }
      if (c === 'reject') {
        if (queued.length > held) {
          const request = queued.pop();
          if (request === active) active = null;
          reject(request);
        }
        return tick();
      }
      else if (!c && !held) while (queued.length) confirm();
    } else if (kind === 'confirm') confirm(a, c === 'duplicate');
    else if (kind === 'reject') {
      const index = a ?? 0, request = c === 'late' ? queued[index] : queued.splice(index, 1)[0];
      if (request === active) active = null;
      if (request) reject(request);
      return tick();
    } else if (kind === 'lost') {
      if (a === 'receipt') { blockReceipt = true; confirm(); }
      else { active = null; return tick(); }
    } else if (kind === 'replace-fails') failReplace = a;
    else if (kind === 'host-state') navigation.updateCurrentEntry({ state: a === 'foreign'
      ? {...current().record, scope:current().record.scope + '-other', visitState:[42]}
      : {host:true} });
    else if (kind === 'tick') return tick();
    else if (kind === 'repeat' && lastReceipt) fire('currententrychange',lastReceipt);
    else if (kind === 'link') {
      const [path] = a.split('#');
      let handler, prevented = false;
      fire('navigate', { ...departure('push', path), canIntercept: true, preventDefault() { prevented = true; }, intercept(options) { handler = options.handler; } });
      if (prevented) return;
      b.entries.length = ++b.at;
      b.entries.push({ key: 'k' + b.keys++, id: b.keys, url: path });
      handler?.();
    } else if (kind === 'traverse' && c === 'new') {
      if (!b.entries[b.at + a]) return;
      leave('traverse', b.entries[b.at + a].url);
      b.at += a;
      boot();
    } else if (kind === 'traverse') traverse(b.at + a);
    else if (kind === 'publish') site = a;
    else if (kind === 'entry-next') {
      const state = current().record;
      assert.ok(b.entries.slice(b.at + 1).some(entry => entry.record?.router?.next > a));
      navigation.updateCurrentEntry({ state: {...state,router:{...state.router,next:a}} });
    }
    else if (kind === 'reload') { leave('reload', current().url); boot(); }
    else if (kind === 'away') leave('push', '/elsewhere');
    else if (kind === 'return') {
      if (a === 'evicted') boot();
      else { active = null; for (const f of windowListeners.pageshow ?? []) f({persisted:true}); }
    }
    else if (kind === 'focus-bump') {
      const bump = root.querySelector('[data-testid=bump]');
      focusPath = [];
      for (let node = bump; node !== root; node = node.parentElement) focusPath.unshift(node.dataset.k);
      bump.focus();
    }
    else if (kind === 'set' && authored) click('witness' + scalarButtons.indexOf(actionKey([kind, a, c])));
    else if (kind === 'bump' || kind === 'idle') root.querySelector('[data-testid='+kind+']').click();
    else if (!['focus', 'scroll', 'frame', 'overlay'].includes(kind)) throw Error('no emitted form of ' + kind);
  }
  const router = (nav) => nav && { tab: nav.tab ?? nav.stack[0][3], tabs: (nav.tabs ?? [[nav.stack[0][3], nav.stack]]).map(([name, stack]) => [name, stack.map((v) => [v[0], v[2]])]), next: nav.next };
  const scope = () => current().record?.scope;
  return {
    event,
    async historyWork(eventToRun) {
      historyWork = { start: performance.now(), scans: 0, reads: [] };
      try {
        await event(eventToRun);
        return { scans: historyWork.scans, reads: historyWork.reads.length,
          distinct: new Set(historyWork.reads).size, ms: performance.now() - historyWork.start };
      } finally { historyWork = null; }
    },
    text: (id) => root.querySelector('[data-testid=' + id + ']').textContent,
    async browser([kind, arg, mode]) {
      if (kind === 'action') {
        const waiting = queued.length;
        submission = mode;
        try { click(arg); } finally { submission = undefined; }
        if (mode === 'now' && waiting === 0) confirm();
      } else if (kind === 'pageshow') {
        submission = arg;
        for (const f of windowListeners.pageshow ?? []) f({persisted: true});
      } else if (kind === 'receipt') {
        blockReceipt = mode === 'swallowed';
        confirm(arg, false, mode === 'hold-result');
        blockReceipt = false;
      } else if (kind === 'reject') {
        const request = queued.splice(arg, 1)[0];
        if (request) reject(request);
      } else if (kind === 'reject-delivered') {
        if (settled) reject(settled);
      } else if (kind === 'silent') {
        const [request] = queued.splice(arg, 1);
        if (request) forgotten.push(request.serial);
      } else if (kind === 'person') traverse(b.at + arg, undefined, mode);
      else if (kind === 'fragment') {
        const from = view(current(), b.at), url = location.pathname + location.search + '#fragment';
        fire('navigate', { ...departure('push', url), canIntercept: true, hashChange: true });
        b.entries.length = ++b.at;
        b.entries.push({ key: 'k' + b.keys++, id: b.keys, url });
        fire('currententrychange', { navigationType: 'push', from });
      } else if (kind === 'cache') {
        for (const f of windowListeners.pagehide ?? []) f({persisted:true});
        for (const f of windowListeners.pageshow ?? []) f({persisted:true});
      }
      else await event([kind, arg, mode]);
      await tick();
    },
    replay: async (trace, toolbarOffset) => {
      const result = await replay(trace, toolbarOffset);
      await tick();
      return result;
    },
    details: () => ({
      at: b.at, submitted: nextSerial, forgotten: forgotten.slice(), turns, publications, entryWrites: entryWrites.slice(),
      remembered: walkContext.requestsRemembered(), routeVisits: walkContext.routeVisits(),
      owed: queued.map(({serial, key}) => [serial, key]),
      entries: b.entries.map(({key, url, record}) =>
        ({key, url, top: record?.router?.stack.at(-1)?.slice(0, 3), value: record?.visitState?.[0]})),
      top: root.querySelector('[data-testid=top]').textContent,
      visit: Number(root.querySelector('[data-testid=visit]').textContent),
      value: Number(root.querySelector('[data-testid=count]')?.textContent),
    }),
    effects: () => ({ focus: focusCount, requests: queued.map(r => r.key), host: current().record?.host }),
    focusRecords: () => b.entries.map(({ record }) => record?.focus?.length
      ? { key: record.focus.length === focusPath.length && record.focus.every((key, i) => key === focusPath[i])
        ? 'bump' : record.focus, pane: record.focusFrame, visit: record.focusVisit } : null),
    see: () => ({
      url: current().url, at: b.at, entries: b.entries.map((e) => e.url), live: structuredClone(hook.frame().visits),
      records: b.entries.map((e) => (e.record?.router ? { mine: e.record.scope === scope(), router: router(e.record.router), kept: e.record.visitState?.[0] } : null)),
    }),
  };
}

// The same reading of a model world.
export function modelled(w) {
  const b = w.browser, scope = b.entries[b.at].rec?.scope;
  const router = (nav) => ({ tab: nav.tab, tabs: nav.tabs.map((t) => [t.name, t.stack.map((v) => [v.id, v.url])]), next: nav.next });
  return {
    url: b.entries[b.at].url, at: b.at, entries: b.entries.map((e) => e.url), live: w.s.nav.tabs.flatMap((t) => t.stack).map((v) => [v.id, v.url]),
    records: b.entries.map((e) => (e.rec?.router ? { mine: e.rec.scope === scope, router: router(e.rec.router), kept: (w.rules.kept === 'owner' ? e.rec.kept?.[topOf(e.rec.router).id] : e.rec.kept)?.count } : null)),
  };
}

// Returns nothing, or the first event after which the emitted session and the model differ. The
// fixture has one slot, so any ordinary turn of a sequence is run as a count.
async function differs(work, options, events, rules = TODAY, seed = false, mutate = null) {
  const { routes, form = 'expanded', initial, ownInitial, schema } = options;
  const site = publication(work, routes, form, schema);
  const page = emitted(site, seed, mutate);
  const modelInitial = Object.hasOwn(ownInitial ?? {}, 'count') ? initial : { count: 0, ...initial };
  const w = world({ routes, form, rules, initial: modelInitial, ownInitial, schema });
  const focus = events.some(([kind]) => kind === 'focus-bump');
  for (const [i, given] of events.entries()) {
    const event = ['set', 'draft'].includes(given[0]) ? ['bump'] : given;
    try {
      await page.event(event[0] === 'publish' ? ['publish', publication(work, event[1], form, event[2])] : event);
      apply(w, event);
    } catch (error) { return { at: i, event, error: error.message }; }
    const a = page.see(), m = modelled(w);
    if (focus) {
      a.focus = page.focusRecords();
      m.focus = w.browser.entries.map(({ rec }) => rec?.focus ?? null);
    }
    const [actual, expected] = [JSON.stringify(a), JSON.stringify(m)];
    if (actual !== expected) return { at: i, event, emitted: actual, model: expected };
  }
  return null;
}

async function scalarWitness(work, profile, options, events, { event, values }) {
  const page = emitted(site(join(work, 'scalar-witness', profile)), false, null, false, true);
  const today = world({ ...options, rules: TODAY }), rule = world({ ...options, rules: RULE });
  let edited = false;
  for (const input of events) {
    await page.event(input);
    apply(today, input);
    apply(rule, input);
    edited ||= input[0] === 'set';
    assert.equal(Number(page.text('bump')), see(today).slots.count, 'displayed count after ' + JSON.stringify(input));
    if (!edited) assert.deepEqual(modelled(rule), modelled(today), 'both rules agree before the edit');
  }
  assert.deepEqual(events.at(-1), event, 'the witness ends at its named event');
  const observed = [Number(page.text('bump')), see(rule).slots.count];
  assert.deepEqual(observed, values, 'displayed count at ' + JSON.stringify(event));
  assert.notEqual(...observed, 'both rules show the same value');
  console.info('SCALAR seed refused at ' + JSON.stringify(event) + ': ' + observed.join(' vs '));
}

async function compareHeldDraft(work, profile) {
  const { options, events } = privateDraft;
  const page = emitted(site(join(work, 'scalar-witness', profile)), false, null, false, true);
  const model = world(options);
  for (const event of events) {
    await page.event(event);
    apply(model, event);
    const displayed = [page.text('route'), Number(page.text('bump')), page.text('private-model')];
    const { stack, slots } = see(model);
    assert.deepEqual(displayed, [stack.at(-1), slots.count, slots.secret], 'held draft after ' + JSON.stringify(event));
  }
  assert.deepEqual([page.text('route'), Number(page.text('bump')), page.text('private-model')], ['/a', 11, '']);
}

// Each adversarial schedule has a direct reading in addition to model agreement.
async function adverse(work) {
  const setup = [['cold','/'],['push','/a'],['push','/b']];
  const back = ['go','/a','hold'];
  const addresses = ['/', '/a', '/b'];
  const top = page => page.see().records[page.see().at]?.router.tabs[0][1].at(-1)[1];
  const cases = [
    ['swallowed receipt', [back,['lost','receipt'],['bump']], page => [top(page),page.see().records[1].kept], ['/a',1]],
    ['dropped request', [back,['lost'],['bump']], page => [page.see().live.at(-1)[1],page.see().records[2].kept], ['/b',1]],
    ['identical receipt restores once', [back,['confirm'],['repeat']],
      page => page.effects().focus.filter(path=>path==='/a').length, 1],
    ['cache return abandons the wait', [back,['return','cache'],['bump']],
      page => [top(page),page.see().records[2].kept], ['/a',1]],
    ['reverse and duplicate receipt', [back,['go','/','hold'],['confirm',1],['confirm',0,'duplicate'],['confirm',0],['confirm',0]],
      page => page.see().entries, addresses],
    ['receipt before an intermediate refusal', [back,['go','/','hold'],['confirm',1],['reject',0,'late'],['confirm',0],['confirm',0]],
      page => [page.see().url,page.effects().focus.filter(path=>path==='/').length], ['/',1]],
    ['throwing fallback', [back,['replace-fails',true],['reject'],['replace-fails',false],['bump']],
      page => [top(page),page.see().live.at(-1)[1],page.see().records[2].kept], ['/b','/b',1]],
    ['destination edit survives push', [back,['bump'],['push','/a/more'],['reject'],['go','/a']],
      page => [page.see().url,page.see().records[page.see().at].kept], ['/a',1]],
    ['same-address replace', [back,['replace','/a'],['bump']],
      page => [page.see().url,top(page),page.see().records[page.see().at].kept], ['/a','/a',1]],
    ['late receipt from a superseded request', [back,['push','/a/more'],['go','/','hold'],['confirm']],
      page => [page.see().url,page.see().live.at(-1)[1]], ['/','/']],
    ['another lineage of this publication', [['host-state','foreign'],['traverse',-1],['traverse',1]],
      page => page.see().records[2].kept, 42],
    ['external update', [['host-state'],['idle']],
      page => [top(page),page.effects().host], ['/b',true]],
  ];
  const failures = [];
  const site = publication(work, SCALAR, 'scalar');
  for (const [name, events, read, expected] of cases) {
    try {
      const page = emitted(site);
      const model = world({ routes: SCALAR, form: 'scalar', initial: { count: 0 } });
      for (const event of [...setup,...events]) { await page.event(event); apply(model,event); }
      const observed = page.see();
      assert.ok([observed.live, ...observed.live].every(row => Object.getPrototypeOf(row) === Array.prototype),
        'the route observation uses the comparison realm');
      assert.deepEqual(observed, modelled(model), 'adverse schedule agrees with the route model');
      assert.deepEqual(read(page), expected);
      console.info('ADVERSE pass ' + name);
    } catch (error) {
      console.error('ADVERSE fail ' + name + ': ' + error.message);
      failures.push({name,error:error.message});
    }
  }
  const mutations = [
    ['same-address replace',
      '(changed||pending&&prev!==top)&&(published',
      'changed&&(published'],
    ['late receipt from a superseded request',
      'const url=top[2]!==routeAddress()&&top[2];',
      'const url=active&&top[2]!==routeAddress()&&top[2];'],
  ];
  for (const [name, anchor, replacement] of mutations) {
    const [,events,read,expected] = cases.find(([label])=>label===name);
    const page = emitted(site, false, source => once(source,anchor,replacement));
    try {
      for (const event of [...setup,...events]) await page.event(event);
      assert.notDeepEqual(read(page),expected,'mutation changed the schedule outcome');
      console.info('ADVERSE seed refused ' + name);
    } catch (error) {
      failures.push({name:'seed '+name,error:error.message});
    }
  }
  return failures;
}

const workCases = [
  { rows: SHOP, form: 'expanded', event: i => ['push', '/items/visit-' + i] },
  { rows: SHOP, form: 'scalar', event: i => ['push', '/items/visit-' + i] },
  { rows: SINGLE, form: 'scalar', event: () => ['link', '/'] },
  { rows: TABS, form: 'expanded', scroll: true, event: i => ['push', i%2 ? '/a' : '/item'] },
];

async function checkStartupWork(work, { rows, form, scroll, event }, size, mutate, stamped = [0, 1, 1]) {
  const page = emitted(publication(work, rows, form, undefined, scroll), false, mutate);
  const cold = await page.historyWork(['cold', '/']);
  assert.deepEqual([cold.scans, cold.reads, cold.distinct], [0, 1, 1], 'cold open checks only its current entry');
  for (let i = 1; i < size; i++) await page.event(event(i));
  assert.equal(page.see().entries.length, size, 'every generated history entry was accepted');
  const boot = await page.historyWork(['traverse', -(size / 2), 'new']);
  assert.deepEqual([boot.scans, boot.reads, boot.distinct], stamped, 'stamped start uses its expected entry reads');
  const turns = [];
  const actions = [[['idle'], 0], [['bump'], 1], [event(size + 2), 2]];
  for (const [action, limit] of actions) {
    const turn = await page.historyWork(action);
    assert.equal(turn.scans, 0, 'later turns enumerate no startup history');
    assert.ok(turn.reads <= limit, `${action[0]} reads ${turn.reads} entry states, limit ${limit}`);
    turns.push(turn);
  }
  return { form, routes: rows.length, scroll: !!scroll, size, cold, boot, turns };
}

async function startupCounts(work, failures) {
  for (const selection of workCases) for (const size of [8, 64]) {
    try {
      const today = await checkStartupWork(work, selection, size);
      console.info('ROUTE_STARTUP_WORK_AWAITED', JSON.stringify({today, rule:[1, size, size]}));
    } catch (error) {
      failures.push({ name: `startup work/${selection.form}/${selection.rows.length}/${size}`, error: error.message });
    }
  }
  const twice = source => once(source, 'try{const d=routeURL(',
    'try{if(record.scope)for(const entry of navigation.entries().flatMap(entry=>[entry,entry])){if(entry.index!==historyEntry().index)entry.getState();}const d=routeURL(');
  try {
    await assert.rejects(() => checkStartupWork(work, workCases[1], 8, twice, [1,8,8]), error =>
      error.code === 'ERR_ASSERTION' && error.message.startsWith('stamped start uses its expected entry reads') &&
      JSON.stringify(error.actual) === JSON.stringify([1, 15, 8]));
    console.info('ROUTE_SEED repeated startup reads refused at 15 reads for 8 entries');
  } catch (error) { failures.push({ name: 'seed: repeated startup reads', error: error.message }); }
  const reread = source => once(source, 'function writeRecord(fields){',
    'function writeRecord(fields){if(published)readRecord();');
  try {
    await assert.rejects(() => checkStartupWork(work, workCases[1], 8, reread), error =>
      error.code === 'ERR_ASSERTION' && error.message === 'bump reads 2 entry states, limit 1');
    console.info('ROUTE_SEED repeated live read refused at two reads for one edit');
  } catch (error) { failures.push({ name: 'seed: repeated live read', error: error.message }); }
}

async function compare(work) {
  const start = performance.now(), failures = await adverse(work);
  await startupCounts(work, failures);
  let words = 0;
  const injected = process.env.EXACT_ROUTE_EMITTED_SEED === '1';
  for (const [name, options, events] of comparable) {
    const d = await differs(work, options, events, TODAY, injected);
    if (d) failures.push({ name, ...d });
  }
  const foreign = comparable.find(([name]) => name === 'a stamped entry opens cold with route added');
  const [, { routes, form }, events] = foreign;
  const leaked = await differs(work, { routes, form }, events, TODAY, false,
    source => once(source, "typeof state.scope==='string'&&state.scope.startsWith(scopeKey)", 'true'));
  if (leaked?.at !== events.length - 1 || !leaked.emitted ||
      JSON.parse(leaked.emitted).records.at(-1).kept !== 1) {
    failures.push({ name: 'seed: foreign record adopted', ...leaked });
  } else console.info('ROUTE_SEED foreign record adopted retained the old stack and kept value');
  const unstamped = ['cold','/',{host:true,kept:{count:42}}];
  const rejected = await differs(work, { routes: SCALAR, form: 'scalar' }, [unstamped], TODAY, false,
    source => once(source, "typeof state.scope==='string'&&state.scope.startsWith(scopeKey)", '!state.scope'));
  if (rejected?.at !== 0 || !rejected.emitted || JSON.parse(rejected.emitted).records[0].kept !== 42) {
    failures.push({ name: 'seed: unstamped kept value restored', ...rejected });
  } else console.info('ROUTE_SEED unstamped kept value restored 42 instead of 0');
  for (const [name, event, today, rule] of [
    ['a new document on an older entry reuses no id', ['traverse', -4, 'new'], 1, 5],
    ['a start in a mixed history', ['traverse', -1, 'new'], 8, 17],
  ]) {
    const [, { routes, form = 'expanded' }, events] = comparable.find(([label]) => label.startsWith(name));
    const difference = await differs(work, { routes, form }, events, { ...TODAY, ids: RULE.ids });
    const actual = difference?.emitted && JSON.parse(difference.emitted);
    const expected = difference?.model && JSON.parse(difference.model);
    if (!actual || JSON.stringify(difference.event) !== JSON.stringify(event) ||
        actual.records[actual.at].router.next !== today || expected?.records[expected.at].router.next !== rule) {
      failures.push({ name: 'awaited counter: ' + name, ...difference, error: 'the startup counter witness changed' });
    } else console.info('ROUTE_AWAITED_COUNTER', JSON.stringify({name,today,rule}));
  }
  const witness = [['cold', '/'], ['push', '/a']];
  for (const form of ['expanded', 'scalar']) {
    const name = form + ' captures focus on the departing entry';
    const d = await differs(work, { routes: form === 'scalar' ? SCALAR : ROWS, form },
      [['cold', '/'], ['focus-bump'], ['push', '/a']]);
    if (d) failures.push({ name, ...d });
  }
  const seeded = await differs(work, { routes: ROWS }, witness, TODAY, true);
  if (seeded?.at !== 1 || JSON.parse(seeded.emitted).records[1] !== null)
    failures.push({ name: 'seed: dropped push record', error: 'comparison accepted the missing record' });
  // Seeds: where the LLP's rule differs from the emitted session, the comparison must say so.
  let seeds = 0;
  for (const [name, options, events, , expected, witness] of sequences) {
    if (witness) {
      seeds++;
      for (const profile of ['site', 'release']) {
        try { await scalarWitness(work, profile, options, events, witness); }
        catch (error) { failures.push({ name: `seed: ${name} [${profile}]`, error: error.message }); }
      }
      continue;
    }
    if (options.form === 'scalar' || !expected?.today || JSON.stringify(expected.today) === JSON.stringify(expected.rule)) continue;
    if (events.some((e) => ['edit', 'scroll', 'draft'].includes(e[0]) || e[2] === 'reject')) continue; // Not observed here.
    seeds++;
    if (!(await differs(work, options, events, RULE))?.emitted)
      failures.push({ name: 'seed: ' + name, error: 'the rule passed as the emitted session' });
  }
  for (const profile of ['site', 'release']) {
    try { await compareHeldDraft(work, profile); }
    catch (error) { failures.push({ name: 'held private draft [' + profile + ']', error: error.message }); }
  }
  const length = Number(process.env.EXACT_ROUTE_MODEL_LENGTH ?? 2);
  const alphabets = {
    expanded: [['push', '/a'], ['push', '/b'], ['replace', '/b'], ['go', '/'], ['go', '/a'], ['open', '/a/more'], ['back'], ['link', '/'],
      ['traverse', -1], ['traverse', 1], ['traverse', -2], ['reload'], ['select', 'other'], ['select', 'home'], ['bump'], ['back', undefined, 'hold'], ['confirm']],
    scalar: [['push', '/a'], ['push', '/b'], ['replace', '/b'], ['go', '/'], ['go', '/a'], ['open', '/a/more'], ['link', '/'],
      ['traverse', -1], ['traverse', 1], ['traverse', -2], ['reload'], ['bump'], ['go', '/', 'hold'], ['confirm']],
  };
  for (const [form, alphabet] of Object.entries(alphabets)) {
    const rows = form === 'scalar' ? SCALAR : ROWS, seen = new Set();
    const walk = async (prefix) => {
      if (prefix.length) {
        words++;
        const d = await differs(work, { routes: rows, form }, [['cold', '/'], ...prefix], TODAY, injected);
        // Report a difference once, by the shortest word that shows it.
        if (d && !seen.has(JSON.stringify(d.event) + d.at)) { seen.add(JSON.stringify(d.event) + d.at); failures.push({ name: `${form} ${JSON.stringify(prefix)}`, ...d }); }
      }
      if (prefix.length < length) for (const event of alphabet) await walk([...prefix, event]);
    };
    await walk([]);
  }
  const found = new Set();
  const unexpected = failures.filter(failure => {
    const entry = awaiting[failure.name];
    if (!entry) return true;
    const [id, witness, at] = entry;
    const matches = at===null ? failure.error?.split('\n',1)[0]===witness
      : failure.at===at && JSON.stringify(failure.event)===JSON.stringify(witness);
    if (!matches) return true;
    found.add(failure.name);
    console.info('ROUTE_AWAITED '+id+' '+failure.name);
    return false;
  });
  for (const name of Object.keys(awaiting)) if (!found.has(name))
    unexpected.push({name,error:'the route check passed or its awaited witness changed'});
  for (const f of unexpected.slice(0, 12)) console.error(`DIFFERS ${f.name}\n  after ${f.at}: ${JSON.stringify(f.event)}\n  emitted ${f.emitted ?? f.error}\n  model   ${f.model ?? ''}`);
  console.info(JSON.stringify({ sequences: comparable.length, skipped: sequences.length - comparable.length, publications: fixtures.size, focusSequences: 2, seeds: seeds + 5, words, differences: unexpected.length, awaited: found.size + 2, ms: Math.round(performance.now() - start) }));
  process.exit(unexpected.length ? 1 : 0);
}

if (import.meta.main) {
  const [, , step, work] = process.argv;
  if (step === '--prepare') prepare(work, 'existing');
  else if (step === '--prepare-orders') prepare(work, 'orders');
  else if (step === '--compare') {
    await delivery((id, profile, variant, script) => emitted(site(join(work, 'delivery-' + id, profile), script, variant), false, null, true));
    await compare(work);
  }
  else execFileSync('cargo', ['test', '-p', 'exact-web-routes-check', '--release',
    'publish_model::route_model_emitted', '--', '--ignored', '--exact', '--nocapture'], { cwd: repo, stdio: 'inherit' });
}
