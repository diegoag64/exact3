// The emitted route session beside its model: `bun web/tests/routes/model/emitted.mjs`.
//
// A fixture app is published for a routes table, in development so the page offers its route
// hook, and its script runs over an in-memory session history. After every event the address, the
// entries, the live router, and each entry's recorded router and kept values are compared with the
// model under TODAY's rules. A dedicated sequence reads the departing entry's focus fields in each form.
// The route check crate publishes all fixtures before the comparison runs.
import vm from 'node:vm';
import { execFileSync } from 'node:child_process';
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { Node } from '../../saves-hostless.mjs';
import { world, apply, TODAY, RULE } from './session.mjs';
import { sequences } from './sequences.mjs';

const here = import.meta.dirname, repo = resolve(here, '../../../..');
const ROWS = [['home', '/'], ['other', '/other'], ['a', '/a', 'home'], ['b', '/b', 'home'], ['more', '/a/more', 'a']];
const SCALAR = ROWS.filter((r) => r[0] !== 'other');
const comparable = sequences.filter(([, , events]) => !events.some(([kind]) => kind === 'edit'));
const fixtures = new Map();
for (const [rows, form] of [...comparable.map(([, { routes, form = 'expanded' }]) => [routes, form]),
  [ROWS, 'expanded'], [SCALAR, 'scalar']]) {
  const key = JSON.stringify([rows, form]);
  if (!fixtures.has(key)) fixtures.set(key, { rows, form, id: String(fixtures.size) });
}

// ---- A fixture for a table. The expanded form selects tabs and Back; the scalar form has neither.
function contract(rows, form) {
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
  return [...lines, '', 'component Fixture', '  state count = 0',
    ...(expanded ? ['  action pick(name: string)', '    nav = select(nav, name)'] : []),
    '  action bump', '    count = count + 1', '  view', '    main navigationKey=`${top(nav).id}`',
    ...(expanded ? ['      button appearance="none" press=pick("home") testId="tab-home"', '        text "Home"'] : []),
    '      button appearance="none" press=bump testId="bump"', '        text `${count}`',
    '      link href="/" testId="link-home"', '        text "Home"',
    ...(expanded ? ['      for t in nav.tabs key=t.name', '        for e in t.stack key=e.id', '          column navigationKey=`${e.id}`', '            text e.name'] : ['      text top(nav).name']),
    ''].join('\n');
}
function prepare(work) {
  const manifest = readFileSync(join(here, '../history-app.json'));
  for (const { rows, form, id } of fixtures.values()) {
    const app = join(work, id);
    mkdirSync(app);
    writeFileSync(join(app, 'app.json'), manifest);
    writeFileSync(join(app, 'app.contract'), contract(rows, form));
  }
}

const sites = new Map();
function publication(work, rows, form) {
  const key = JSON.stringify([rows, form]);
  if (!sites.has(key)) {
    const out = join(work, fixtures.get(key).id, 'site');
    const table = JSON.parse(readFileSync(join(out, 'routes.json'))), scripts = new Map();
    const script = (path) => {
      const segments = path.split('/');
      const row = table.find((r) => !r.redirect && r.pattern.split('/').length === segments.length
        && r.pattern.split('/').every((p, i) => (p.startsWith(':') ? !!segments[i] : p === segments[i])));
      if (!row) throw Error('no published document at ' + path);
      if (!scripts.has(row.document)) scripts.set(row.document, new vm.Script(readFileSync(join(out, row.document), 'utf8').split('<script>')[1].split('</script>')[0]));
      return scripts.get(row.document);
    };
    sites.set(key, { script });
  }
  return sites.get(key);
}

class Pane extends Node {
  get isConnected() { return true; }
  closest() { for (let n = this; n; n = n.parentElement) if (n.inert || n.getAttribute('inert') !== null || n.getAttribute('hidden') !== null) return n; return null; }
  getClientRects() { return this.closest() ? [] : [{}]; }
}

// ---- The emitted session over an in-memory session history.
function emitted(site, seed) {
  const b = { entries: [], at: -1, keys: 0 }, origin = 'https://routes.invalid';
  const current = () => b.entries[b.at];
  let listeners, windowListeners, root, hook, focusPath, queued = [], dropStamp = false;
  const location = {
    origin, hash: '',
    get pathname() { return current().url.split('?')[0]; },
    get search() { const q = current().url.split('?')[1]; return q ? '?' + q : ''; },
  };
  const view = (e, index) => ({ index, key: e.key, id: e.id, url: origin + e.url, getState: () => (e.record === undefined ? undefined : structuredClone(e.record)) });
  const fire = (name, event) => { for (const f of listeners[name]) f(event); };
  const local = (url) => { const u = new URL(url, origin + current().url); return u.pathname + u.search; };
  const navigation = {
    get currentEntry() { return view(current(), b.at); },
    entries: () => b.entries.map(view),
    updateCurrentEntry({ state }) { if (!dropStamp) current().record = structuredClone(state); },
    addEventListener(name, f) { listeners[name].push(f); },
    traverseTo(key) { queued.push(b.entries.findIndex((e) => e.key === key)); return { committed: Promise.resolve(), finished: Promise.resolve() }; },
  };
  const departure = (navigationType, url) => ({ navigationType, canIntercept: false, hashChange: false, downloadRequest: null, sourceElement: null, destination: { url: origin + url }, preventDefault() {}, intercept() {} });
  const history = {
    get state() { return current().state ?? null; },
    pushState(state, _, raw) {
      const url = local(raw);
      fire('navigate', departure('push', url));
      b.entries.length = ++b.at;
      b.entries.push({ key: 'k' + b.keys++, id: b.keys, url, state });
    },
    replaceState(state, _, raw) {
      const url = local(raw);
      fire('navigate', departure('replace', url));
      Object.assign(current(), { url, state, id: 'r' + b.keys++ });
    },
    go(delta) { queued.push(b.at + delta); },
  };
  function traverse(index) {
    if (!b.entries[index]) return;
    const from = view(current(), b.at);
    fire('navigate', departure('traverse', b.entries[index].url));
    b.at = index;
    fire('currententrychange', { navigationType: 'traverse', from });
  }
  function boot() {
    listeners = { navigate: [], currententrychange: [] }; windowListeners = {}; queued = [];
    const document = { head: { insertAdjacentHTML() {} }, createElement(tag) { return new Pane(tag, this); }, activeElement: null };
    root = document.body = new Pane('body', document);
    document.currentScript = { parentElement: root, remove() {} };
    const context = vm.createContext({
      document, location, history, navigation, console, crypto, URL, AbortController, DOMException, structuredClone, performance, setTimeout, clearTimeout,
      requestAnimationFrame() {}, scrollTo() {}, getComputedStyle: () => ({ visibility: 'visible' }), scrollX: 0, scrollY: 0,
      MutationObserver: class { observe() {} disconnect() {} },
      addEventListener(name, f) { (windowListeners[name] ??= []).push(f); },
      fetch: () => new Promise(() => {}),
    });
    context.self = context;
    site.script(location.pathname).runInContext(context);
    hook = root.routeCheck;
    if (!hook?.move) throw Error('the page offers no route hook');
  }
  const leave = (kind, url) => { fire('navigate', departure(kind, url)); for (const f of windowListeners.pagehide ?? []) f({ persisted: false }); };
  function event([kind, a, c]) {
    if (kind === 'cold') {
      if (b.at >= 0) leave('push', a);
      b.entries.length = ++b.at;
      b.entries.push({ key: 'k' + b.keys++, id: b.keys, url: a });
      boot();
    } else if (['push', 'replace', 'go', 'open', 'select', 'back'].includes(kind)) {
      // The browser carries out requested traversals in order: `hold` leaves one queued for
      // `confirm`, and `reject` drops it.
      const held = queued.length;
      dropStamp = seed && kind === 'push';
      try { hook.move(kind, a ?? ''); } finally { dropStamp = false; }
      if (c === 'reject') queued.pop();
      else if (!c && !held) queued.splice(0).forEach(traverse);
    } else if (kind === 'confirm') {
      if (queued.length) traverse(queued.shift());
    } else if (kind === 'link') {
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
    else if (kind === 'reload') { leave('reload', current().url); boot(); }
    else if (kind === 'away') leave('push', '/elsewhere');
    else if (kind === 'return') { if (a === 'evicted') boot(); }
    else if (kind === 'focus-bump') {
      const bump = root.querySelector('[data-testid=bump]');
      focusPath = [];
      for (let node = bump; node !== root; node = node.parentElement) focusPath.unshift(node.dataset.k);
      bump.focus();
    }
    else if (kind === 'bump') root.querySelector('[data-testid=bump]').click();
    else if (!['focus', 'scroll', 'frame', 'overlay'].includes(kind)) throw Error('no emitted form of ' + kind);
  }
  const router = (nav) => nav && { tab: nav.tab ?? nav.stack[0][3], tabs: (nav.tabs ?? [[nav.stack[0][3], nav.stack]]).map(([name, stack]) => [name, stack.map((v) => [v[0], v[2]])]), next: nav.next };
  const scope = () => current().record?.scope;
  return {
    event,
    focusRecords: () => b.entries.map(({ record }) => record?.focus?.length
      ? { key: record.focus.length === focusPath.length && record.focus.every((key, i) => key === focusPath[i])
        ? 'bump' : record.focus, pane: record.focusFrame, visit: record.focusVisit } : null),
    see: () => ({
      url: current().url, at: b.at, entries: b.entries.map((e) => e.url), live: hook.frame().visits,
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
    records: b.entries.map((e) => (e.rec?.router ? { mine: e.rec.scope === scope, router: router(e.rec.router), kept: e.rec.kept?.count } : null)),
  };
}

// Returns nothing, or the first event after which the emitted session and the model differ. The
// fixture has one slot, so any ordinary turn of a sequence is run as a count.
function differs(work, rows, form, events, rules = TODAY, seed = false) {
  const site = publication(work, rows, form);
  const page = emitted(site, seed), w = world({ routes: rows, form, rules, initial: { count: 0 } });
  const focus = events.some(([kind]) => kind === 'focus-bump');
  for (const [i, given] of events.entries()) {
    const event = ['set', 'draft'].includes(given[0]) ? ['bump'] : given;
    try { page.event(event); apply(w, event[0] === 'focus-bump' ? ['focus', null, 'bump'] : event); } catch (error) { return { at: i, event, error: error.message }; }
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

function compare(work) {
  const start = performance.now(), failures = [];
  let words = 0;
  const injected = process.env.EXACT_ROUTE_EMITTED_SEED === '1';
  for (const [name, options, events] of comparable) {
    const d = differs(work, options.routes, options.form ?? 'expanded', events, TODAY, injected);
    if (d) failures.push({ name, ...d });
  }
  const witness = [['cold', '/'], ['push', '/a']];
  for (const form of ['expanded', 'scalar']) {
    const name = form + ' captures focus on the departing entry';
    const d = differs(work, form === 'scalar' ? SCALAR : ROWS, form,
      [['cold', '/'], ['focus-bump'], ['push', '/a']]);
    if (d) failures.push({ name, ...d });
  }
  const seeded = differs(work, ROWS, 'expanded', witness, TODAY, true);
  if (seeded?.at !== 1 || JSON.parse(seeded.emitted).records[1] !== null)
    failures.push({ name: 'seed: dropped push record', error: 'comparison accepted the missing record' });
  // Seeds: where the LLP's rule differs from the emitted session, the comparison must say so.
  let seeds = 0;
  for (const [name, options, events, , expected] of sequences) {
    if (!expected?.today || JSON.stringify(expected.today) === JSON.stringify(expected.rule)) continue;
    if (events.some((e) => ['edit', 'scroll', 'draft'].includes(e[0]) || e[2] === 'reject')) continue; // Not observed here.
    seeds++;
    if (!differs(work, options.routes, options.form ?? 'expanded', events, RULE)?.emitted) failures.push({ name: 'seed: ' + name, error: 'the rule passed as the emitted session' });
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
    const walk = (prefix) => {
      if (prefix.length) {
        words++;
        const d = differs(work, rows, form, [['cold', '/'], ...prefix], TODAY, injected);
        // Report a difference once, by the shortest word that shows it.
        if (d && !seen.has(JSON.stringify(d.event) + d.at)) { seen.add(JSON.stringify(d.event) + d.at); failures.push({ name: `${form} ${JSON.stringify(prefix)}`, ...d }); }
      }
      if (prefix.length < length) for (const event of alphabet) walk([...prefix, event]);
    };
    walk([]);
  }
  for (const f of failures.slice(0, 12)) console.error(`DIFFERS ${f.name}\n  after ${f.at}: ${JSON.stringify(f.event)}\n  emitted ${f.emitted ?? f.error}\n  model   ${f.model ?? ''}`);
  console.info(JSON.stringify({ sequences: comparable.length, skipped: sequences.length - comparable.length, publications: fixtures.size, focusSequences: 2, seeds: seeds + 1, words, differences: failures.length, ms: Math.round(performance.now() - start) }));
  process.exit(failures.length ? 1 : 0);
}

if (import.meta.main) {
  const [, , step, work] = process.argv;
  if (step === '--prepare') prepare(work);
  else if (step === '--compare') compare(work);
  else execFileSync('cargo', ['test', '-p', 'exact-web-routes-check', '--release',
    'publish_model::route_model_emitted', '--', '--ignored', '--exact', '--nocapture'], { cwd: repo, stdio: 'inherit' });
}
