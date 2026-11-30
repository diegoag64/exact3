// Checks of the web route session's model (LLP 1172.007.000 §8): `bun web/tests/routes/model/check.mjs`.
//
// Every sequence holds its stated result and the settled invariants after each event, under each
// rule set. `bun web/tests/routes/model/emitted.mjs` runs the same events through the emitted
// session.
import assert from 'node:assert/strict';
import { isDeepStrictEqual } from 'node:util';
import { world, run, apply, see, broken, visitsOf, topOf, TODAY, RULE, SAME, GO, FORM } from './session.mjs';
import { sequences, keptSequences, leakedValue, PRIVATE_VALUES, TABS, WORDS, TRIPS, AWAY, ALPHABET, SHOP, savedDraftEvents, forwardJumpEvents, draftRepublication, changedSavedPathRule, identicalDraft, legacyDeparture, legacyValue } from './sequences.mjs';

import { splitChecks } from './split.mjs';

const blocking = process.argv.includes('--blocking');
const rawLength = process.env.EXACT_ROUTE_MODEL_LENGTH;
if (rawLength !== undefined && (!rawLength.trim() || !Number.isSafeInteger(Number(rawLength)) || Number(rawLength) < 1)) {
  throw new RangeError(`EXACT_ROUTE_MODEL_LENGTH must be a positive integer, got ${JSON.stringify(rawLength)}`);
}
const length = rawLength === undefined ? (blocking ? 3 : 4) : Number(rawLength);

splitChecks(TODAY);

// A plan pays for a support only when a fact of the plan selects it (LLP 1172.007.000 §7).
export const selects = (plan) => ({
  session: plan.routed && (plan.navigates || plan.parameters || plan.scalarVisit),
  tabs: plan.roots > 1 || plan.ownedSlots || plan.callsBackOrSelect,
  entryValues: Boolean(plan.eligibleOwnSlots),
  elementScroll: plan.scrollers > 0,
  retainedScroll: plan.scrollers > 0 && plan.roots > 1 && plan.tabStacksMounted,
  visitFrames: plan.visitFrames > 0,
  split: plan.declaresSplit,
});
const selections = [
  ['a stack-only page links no retained-tab scrolling', { routed: true, navigates: true, roots: 1, scrollers: 1 }, 'retainedScroll', false],
  ['a page without a visit frame tracks no panes', { routed: true, navigates: true, roots: 1, visitFrames: 0 }, 'visitFrames', false],
  ['a page that declares no split ships none', { routed: true, navigates: true, roots: 2, declaresSplit: false }, 'split', false],
  ['a page with an eligible visit-owned slot keeps its value on entries', { routed: true, navigates: true, roots: 1, eligibleOwnSlots: 1 }, 'entryValues', true],
  ['a tabbed page with mounted stacks and a scroller links retained scrolling', { routed: true, navigates: true, roots: 2, scrollers: 1, tabStacksMounted: true }, 'retainedScroll', true],
];

const seeds = {'1':'wrong-stamp-tab', 'slot-count':'slot-count'};
const seed = seeds[process.env.EXACT_ROUTE_MODEL_SEED];
const current = seed ? { ...TODAY, seed } : TODAY;
let failures = 0, ran = 0;
const fail = (name, message) => { failures++; console.error(`FAIL ${name}\n     ${message}`); };
for (const [name, options, events, read, expected] of [...sequences, ...keptSequences]) {
  const both = expected && typeof expected === 'object' && !Array.isArray(expected) && ('today' in expected || 'rule' in expected);
  const decided = (label) => Object.hasOwn(expected, label) ? expected[label] : expected.rule;
  const rulesets = [['today', current], ['rule', RULE], ['same', SAME]];
  if (both && Object.hasOwn(expected, 'form')) rulesets.push(['form', FORM]);
  if (both && Object.hasOwn(expected, 'go')) rulesets.push(['go', GO]);
  for (const [label, rules] of rulesets) {
    ran++;
    try {
      const w = world({ ...options, rules });
      for (const event of events) {
        apply(w, event);
        const law = (event[0].startsWith('edit') || ['host-state', 'legacy-entry', 'entry-next'].includes(event[0])) ? null : broken(w);
        if (law && !(label === 'today' && law.startsWith(expected?.todayBreaks))) throw Error(`after ${JSON.stringify(event)}: ${law}`);
      }
      assert.deepEqual(read(w), both ? decided(label) : expected);
    } catch (error) { fail(`${name} [${label}]`, error.message.split('\n').slice(0, 6).join('\n     ')); }
  }
}
{
  const [name, options, events, read, expected] = draftRepublication;
  const actual = read(run(world({...options, rules:{...TODAY, seed:'stale-publication-keys'}}), events));
  assert.equal(actual[1], 'current entry', 'the stale model restores the previous draft');
  assert.throws(() => assert.deepEqual(actual, expected, name),
    error => error.code === 'ERR_ASSERTION' && error.message.split('\n',1)[0] === name);
  console.info('SEED stale-publication-keys refused: the old layout restored the previous draft');
}
{
  const [name, options, events, read, expected] = changedSavedPathRule;
  const sameVersion = events.map(event=>event[0]==='publish'?['publish',event[1],options.schema]:event);
  const actual = read(run(world(options), sameVersion));
  assert.deepEqual(actual, [['/','/a','/b'],false,{2:90}]);
  assert.throws(() => assert.deepEqual(actual, expected, name),
    error => error.code === 'ERR_ASSERTION' && error.message.split('\n',1)[0] === name);
  console.info('SEED previous saved-path version refused: reload adopted the old stack and offset');
}
{
  const [name, options, events, read, expected] = legacyDeparture;
  const actual = read(run(world({...options, rules:{...TODAY, seed:'retain-legacy-capture'}}), events));
  assert.deepEqual(actual, [legacyValue, undefined, 'bump']);
  assert.throws(() => assert.deepEqual(actual, expected, name),
    error => error.code === 'ERR_ASSERTION' && error.message.split('\n',1)[0] === name);
  console.info('SEED retain-legacy-capture refused: the departed entry kept its legacy value');
}
{
  const [name, options, events, read, expected] = identicalDraft;
  const missing = events.map(event => event[0] === 'publish' ? ['publish', event[1], {...event[2], ownInitial:{}}] : event);
  const actual = read(run(world(options), missing));
  assert.deepEqual(actual, [['/','/b'], undefined]);
  assert.throws(() => assert.deepEqual(actual, expected, name),
    error => error.code === 'ERR_ASSERTION' && error.message.split('\n',1)[0] === name);
  console.info('SEED missing draft declaration refused: reload lost the middle visit and the edited draft');
}
function savedRouter(rules) {
  const w = world({ routes: SHOP, ownInitial:{draft:''}, rules });
  let id;
  for (const event of savedDraftEvents) {
    apply(w, event);
    if (event[0] === 'saved-push') id = see(w).ids.at(-1);
  }
  return [id, see(w).ids.at(-1), see(w).own, w.s.nav.next];
}
for (const rules of [TODAY, RULE]) {
  ran++;
  try {
    assert.deepEqual(savedRouter(rules), [2,1,'',3], 'saved router identity and draft');
    const seeded = savedRouter({ ...rules, seed:'stale-router-counter' });
    assert.deepEqual(seeded, [1,1,'B only',2], 'the stale counter leaks B’s edit to A');
    assert.throws(() => assert.deepEqual(seeded, [2,1,'',3], 'saved router identity and draft'));
    console.info('SEED stale-router-counter refused: A displayed B only');
  } catch (error) { fail('saved router', error.message); }
}
for (const rules of [TODAY, RULE, SAME]) for (const depth of [2, 16]) {
  const name = 'Forward jump restores the reached entry’s row under the creation id';
  const events = structuredClone(forwardJumpEvents);
  events.splice(3, 0, ...Array.from({length:depth-2}, (_, i) => ['push', i%2 ? '/b' : '/a']));
  events.at(-2)[1] = -depth;
  events.at(-1)[1] = depth;
  const check = rules => {
    const w = world({ routes: SHOP, ownInitial: { draft: '' }, rules });
    run(w, events.slice(0, -1));
    const entry = w.browser.entries.at(-1);
    const recorded = topOf(entry.rec.router);
    const row = structuredClone(entry.rec.kept[recorded.id]);
    const id = rules.fallback === 'same' ? recorded.id : w.s.nav.next;
    const before = w.log.length;
    apply(w, events.at(-1));
    assert.deepEqual([topOf(w.s.nav).id, see(w).own, entry.rec.kept[id]], [id, row.draft, row], name);
    assert.deepEqual(w.log.slice(before).filter(([kind]) => kind === 'kept-read'),
      [['kept-read', entry.key, id, entry.key]], 'a recreated visit reads the reached entry once');
  };
  ran++;
  try {
    check(rules);
    if (rules.fallback === 'redo')
      assert.throws(() => check({...rules,seed:'omit-fresh-arrival-kept'}), {message:new RegExp('^' + name)});
  } catch (error) { fail(name, error.message); }
}
for (const [name, plan, key, expected] of selections) {

  ran++;
  if (!!selects(plan)[key] !== expected) fail(name, `${key} is ${!expected}`);
}

// Every word of the events up to a length, from a cold home: the invariants hold after each event.
const SCALAR = WORDS.filter(([name]) => name !== 'other');
const OWNED = { initial: { root: '', secret: '', derived: '' }, ownInitial: { draft: '', count: 0 } };
const SENSITIVE = { ...OWNED, ownInitial: { ...OWNED.ownInitial, secret: '', derived: '' }, sensitiveField: true };
const KEPT_EVENTS = [['set', 'root', 'session'], ['set', 'secret', PRIVATE_VALUES.secret], ['set', 'derived', PRIVATE_VALUES.derived], ['return', 'cache']];

function beforeKept(w) {
  const live = new Map(visitsOf(w.s.nav).map(({ id }) => [id, structuredClone(w.s.locals[id])]));
  return { doc: w.s, live, top: topOf(w.s.nav).id, log: w.log.length };
}

function keptViolation(w, before, event, counts) {
  const effects = w.log.slice(before.log);
  const live = visitsOf(w.s.nav).map(({ id }) => id);
  const sameDocument = w.s === before.doc;
  const prior = new Set(sameDocument ? before.live.keys() : []);
  const reads = new Set();
  for (const [kind, entry, id, current] of effects) {
    if (kind === 'retire') for (const id of entry) prior.delete(id);
    if (kind !== 'kept-read') continue;
    if (w.sensitiveField) return 'kept privacy: a sensitive page reads a kept row';
    counts.reads++;
    if (prior.has(id) || reads.has(id) || !live.includes(id) || entry !== current)
      return 'kept read: only a created visit reads its current entry once';
    reads.add(id);
  }
  if (live.every((id) => prior.has(id))) {
    if (event[0] === 'traverse' && effects.some(([kind]) => kind === 'stamp')) counts.liveTraversals++;
    if (live.length < before.live.size && ['back', 'go', 'open', 'select'].includes(event[0])) counts.livePops++;
  }
  if (sameDocument) {
    const [kind, name] = event;
    const written = kind === 'draft' ? 'draft' : kind === 'set' ? name : kind === 'bump' ? 'count' : null;
    for (const id of live) {
      if (!prior.has(id)) continue;
      for (const key of w.ownNames) {
        if (id === before.top && key === written && !effects.some(([kind]) => kind === 'refused')) continue;
        if (!isDeepStrictEqual(w.s.locals[id]?.[key], before.live.get(id)?.[key]))
          return `kept stability: live visit ${id} changed ${key} without a write`;
      }
    }
  }
  for (const { rec } of w.browser.entries) {
    const leaked = leakedValue(rec);
    if (leaked) return 'kept privacy: a record contains the ' + leaked + ' value';
    if (w.sensitiveField && Object.hasOwn(rec ?? {}, 'kept'))
      return 'kept privacy: a sensitive page writes a kept row';
  }
  const entry = w.browser.entries[w.browser.at];
  if (!w.s.awaited && w.s.releasedAt !== entry.key) {
    counts.settled++;
    const expected = w.sensitiveField ? undefined : Object.fromEntries(live.map((id) => [id,
      Object.fromEntries(w.ownKeys.map((key) => [key, w.s.locals[id][key]]))]));
    if (!isDeepStrictEqual(entry.rec.kept, expected))
      return 'kept coverage: the current entry lacks a copy of every live visit';
  }
  return null;
}

const keptCounts = () => ({ reads: 0, liveTraversals: 0, livePops: 0, settled: 0 });
let words = 0;
const wordRuns = {};
for (const [label, rules, options, alphabet, owned] of [
  ['today', current, { routes: WORDS }, ALPHABET, false],
  ['rule', RULE, { routes: WORDS, ...OWNED }, [...ALPHABET, ...KEPT_EVENTS], true],
  ['ruleScalar', RULE, { routes: SCALAR, form: 'scalar', ...OWNED },
    [...ALPHABET.filter(([kind]) => kind !== 'select'), ...KEPT_EVENTS], true],
  ['sensitive', RULE, { routes: WORDS, ...SENSITIVE }, [...ALPHABET, ...KEPT_EVENTS], true],
  ['same', SAME, { routes: WORDS }, ALPHABET, false],
]) {
  const counts = keptCounts();
  const reading = wordRuns[label] = { words: 0, offered: 0, delivered: 0, refused: 0 };
  const walk = (prefix) => {
    if (prefix.length) {
      words++;
      reading.words++;
      const w = world({ ...options, rules });
      apply(w, ['cold', '/']);
      for (const event of prefix) {
        reading.offered++;
        const before = owned && beforeKept(w);
        apply(w, event);
        const law = broken(w) || (owned && keptViolation(w, before, event, counts));
        if (law) { fail('generated ' + JSON.stringify(prefix), law); return; }
      }
      reading.delivered += w.turns.delivered;
      reading.refused += w.turns.refused;
    }
    if (prefix.length < length) for (const event of alphabet) walk([...prefix, event]);
  };
  walk([]);
  reading.accepted = reading.delivered - reading.refused;
  if (owned) {
    Object.assign(reading, counts);
    if (length >= 2 && (counts.liveTraversals === 0 || counts.livePops === 0 ||
      (counts.reads === 0) !== Boolean(options.sensitiveField) || reading.refused === 0))
      fail(label, 'the generated walks must deliver live traversals, live pops, reads only for eligible pages and refused turns');
    if (reading.accepted < 0.9 * reading.delivered) fail(label, 'at least 90% of delivered turns must be accepted');
  }
}

const keptSeeds = [
  ['change-live-kept', [['go', '/']], 'kept stability:'],
  ['read-live-kept', [['push', '/a'], ['traverse', -1]], 'kept read:'],
  ['omit-kept-visit', [['push', '/a']], 'kept coverage:'],
  ['record-sensitive-kept', [['set', 'draft', 'ordinary']], 'kept privacy: a sensitive page writes a kept row'],
  ['capture-private-kept', [['set', 'secret', PRIVATE_VALUES.secret], ['push', '/a']], 'kept privacy: a record contains the secret value'],
  ['capture-derived-kept', [['set', 'derived', PRIVATE_VALUES.derived], ['push', '/a']], 'kept privacy: a record contains the derived value'],
];
for (const [seed, events, reason] of keptSeeds) {
  for (const form of ['scalar', 'expanded']) {
    const slots = reason.startsWith('kept privacy:') ? SENSITIVE : OWNED;
    const w = run(world({ routes: SCALAR, form, ...slots, rules: { ...RULE, seed } }), [['cold', '/']]);
    let violation;
    for (const event of events) {
      const before = beforeKept(w);
      apply(w, event);
      violation = keptViolation(w, before, event, keptCounts());
      if (violation) break;
    }
    if (!violation?.startsWith(reason)) fail(seed + '/' + form, `expected ${reason} found ${violation ?? 'no violation'}`);
    else console.info(`SEED ${seed}/${form} refused: ${violation}`);
  }
}

{
  const [, options, events, read, expected] = keptSequences.find(([name]) => name.startsWith('expanded: reload restores an inactive tab'));
  const w = run(world({ ...options, rules: { ...RULE, seed: 'reset-inactive-tab' } }), events);
  const observed = read(w);
  assert.deepEqual(observed, ['home', ''], 'the seed resets the inactive tab’s edit');
  assert.notDeepEqual(observed, expected.rule, 'the reload sequence detects the missing edit');
  console.info('SEED reset-inactive-tab refused: the reselected tab lost its edit');
}

// A refusal and an abandoned request leave the kept part of every existing record alone.
for (const [name, prefix, event, effect] of [
  ['refused route', [['draft', 'edited']], ['replace', '/b'], 'refused'],
  ['abandoned request', [['push', '/a'], ['draft', 'edited'], ['push', '/b'], ['back', undefined, 'hold']], ['return', 'cache']],
]) {
  const w = run(world({ routes: SCALAR, ...OWNED, rules: RULE }), [['cold', '/'], ...prefix]);
  const records = structuredClone(w.browser.entries.map(({ rec }) => rec.kept));
  const before = beforeKept(w);
  if (name === 'abandoned request') assert.ok(w.s.awaited, 'a request is outstanding');
  apply(w, event);
  if (effect) assert.ok(w.log.slice(before.log).some(([kind]) => kind === effect), 'the route refused');
  else assert.equal(w.s.awaited, null, 'cache return abandons the request');
  assert.deepEqual(w.browser.entries.map(({ rec }) => rec.kept), records, name);
  assert.ok(!w.log.slice(before.log).some(([kind]) => kind === 'kept-read' || kind === 'kept-copy'), name);
}

// Read the kept work of one input, including every stamp and record read it causes.
function keptWork(w, event, expected) {
  const start = w.log.length, time = performance.now();
  apply(w, event);
  const ms = performance.now() - time;
  const effects = w.log.slice(start);
  const copies = effects.filter(([kind]) => kind === 'kept-copy');
  const work = {
    stamps: effects.filter(([kind]) => kind === 'stamp').length,
    rows: copies.reduce((sum, [, rows]) => sum + rows, 0),
    slots: copies.reduce((sum, [, , slots]) => sum + slots, 0),
    reads: effects.filter(([kind]) => kind === 'kept-read').length,
  };
  assert.deepEqual(work, expected, 'kept work: ' + event[0]);
  return { ...work, ms: Number(ms.toFixed(3)) };
}

const keptBound = (visits, reads = 0, stamps = 1) => ({ stamps, rows: visits, slots: 2 * visits, reads });
const noKeptWork = keptBound(0, 0, 0);
const keptCosts = [];
for (const [form, routes] of [['scalar', SCALAR], ['expanded', SCALAR], ['expanded', WORDS]]) {
  const tabs = routes === WORDS ? 2 : 1;
  const sizes = tabs === 1 ? [[2, 4], [2, 32], [16, 32]] : [[3, 4], [3, 32], [25, 32]];
  let smallBytes;
  for (const [live, history] of sizes) {
    const options = { routes, form, ...OWNED };
    const buildStack = (rules) => {
      const w = world({ ...options, rules });
      const cold = keptWork(w, ['cold', '/'], keptBound(tabs));
      for (let i = tabs; i < live; i++) apply(w, ['push', '/a?step=' + i]);
      const url = see(w).url;
      for (let i = live - tabs + 1; i < history; i++) apply(w, ['link', url]);
      assert.equal(w.browser.entries.length, history);
      assert.equal(visitsOf(w.s.nav).length, live);
      return { w, cold };
    };
    const { w, cold } = buildStack(RULE);
    const idle = keptWork(w, ['idle'], noKeptWork);
    const rootEdit = keptWork(w, ['set', 'root', 'session'], noKeptWork);
    const privateEdit = keptWork(w, ['set', 'secret', PRIVATE_VALUES.secret], noKeptWork);
    const edit = keptWork(w, ['set', 'count', 7], keptBound(live));
    const sameEdit = keptWork(w, ['set', 'count', 7], noKeptWork);
    const bytes = Buffer.byteLength(JSON.stringify(w.browser.entries[w.browser.at].rec.kept));
    if (history === 4) smallBytes = bytes;
    if (live === sizes[0][0]) assert.equal(bytes, smallBytes, 'retained history does not grow the current kept field');
    const traversal = keptWork(w, ['traverse', -1], keptBound(live));
    const reload = keptWork(w, ['reload'], keptBound(live, live));
    const back = keptWork(w, ['back', undefined, 'hold'], noKeptWork);
    const receipt = keptWork(w, ['confirm'], keptBound(live - 1));
    const forward = keptWork(w, ['traverse', 1], keptBound(live, 1));
    const select = tabs === 2 ? keptWork(w, ['select', 'other'], keptBound(live)) : undefined;
    apply(w, ['host-state']);
    const repaired = keptWork(w, ['idle'], keptBound(live));
    assert.equal(w.browser.entries[w.browser.at].rec.host, true, 'the new record preserves the host field');
    keptCosts.push({ form, tabs, live, history, bytes, cold, idle, rootEdit, privateEdit, edit, sameEdit,
      traversal, reload, back, receipt, forward, select, repaired });

    const { w: seeded } = buildStack({ ...RULE, seed: 'copy-identical-kept' });
    for (const event of [['idle'], ['set', 'root', 'session']]) {
      assert.throws(() => keptWork(seeded, event, noKeptWork), (error) => {
        assert.equal(error.message.split('\n', 1)[0], 'kept work: ' + event[0]);
        assert.deepEqual(error.actual, keptBound(live));
        return true;
      });
    }
    console.info(`SEED copy-identical-kept refused: ${form}, ${tabs} tab(s), ${live} rows copied on each unchanged turn`);
  }
}
for (const form of ['scalar', 'expanded']) for (const live of [2, 16]) {
  const w = world({ routes: SCALAR, form, ...SENSITIVE, rules: RULE });
  apply(w, ['cold', '/']);
  for (let i = 1; i < live; i++) apply(w, ['push', '/a?step=' + i]);
  keptWork(w, ['idle'], noKeptWork);
  keptWork(w, ['set', 'root', 'session'], noKeptWork);
  const edit = keptWork(w, ['set', 'draft', 'typed'], noKeptWork);
  const reload = keptWork(w, ['reload'], keptBound(0));
  assert.equal(see(w).own, '');
  assert.equal(Object.hasOwn(w.browser.entries[w.browser.at].rec, 'kept'), false);
  console.info('SENSITIVE_KEPT_WORK', JSON.stringify({form, live, edit, reload}));
}
{
  const w = world({ routes: SCALAR, ...OWNED, rules: { ...RULE, seed: 'copy-kept-twice' } });
  assert.throws(() => keptWork(w, ['cold', '/'], keptBound(1)), (error) => {
    assert.equal(error.message.split('\n', 1)[0], 'kept work: cold');
    assert.deepEqual(error.actual, { stamps: 1, rows: 2, slots: 4, reads: 0 });
    console.info('SEED copy-kept-twice refused: one stamp copied two rows and four slots');
    return true;
  });
}

// Back then Forward, and Forward then Back, should leave the stack of addresses as it was. From
// equal states, each answer to D2 repairs round trips that `go` breaks. One that it fails and `go`
// passes must be the known case in which it never fired: an entry that holds an opened chain
// returns as one visit.
const trips = { taken: 0, go: 0, rule: 0, same: 0, worse: { rule: 0, same: 0 } };
if (!blocking) {
  const shape = (w) => JSON.stringify([see(w).tab, see(w).stack]);
  const trip = (prefix, rules, steps) => {
    const w = world({ routes: WORDS, rules });
    try { run(w, [['cold', '/'], ...prefix]); } catch { return null; }
    const before = shape(w);
    let at = w.browser.at;
    for (const n of steps) if (!w.browser.entries[(at += n)]) return null;
    run(w, steps.map((n) => ['traverse', n]));
    return { before, same: shape(w) === before };
  };
  const walk = (prefix) => {
    if (prefix.length) {
      for (const steps of AWAY) {
        const t = trip(prefix, GO, steps), r = trip(prefix, RULE, steps), s = trip(prefix, SAME, steps);
        if (!t || !r || !s || t.before !== r.before || t.before !== s.before) continue;
        trips.taken++;
        if (!t.same) trips.go++;
        for (const [label, c] of [['rule', r], ['same', s]]) {
          if (!c.same) trips[label]++;
          if (!t.same || c.same) continue;
          trips.worse[label]++;
          if (label === 'rule' && steps.length === 2 && steps[0] ** 2 === 1) fail('round trip ' + JSON.stringify([prefix, steps]), 'the rule broke a step away and back that go keeps');
        }
      }
    }
    if (prefix.length < Math.min(length, 3)) for (const event of TRIPS) walk([...prefix, event]);
  };
  walk([]);
  if (trips.rule >= trips.go) fail('round trips', JSON.stringify(trips));
}

// Seeded faults. The redo rule over ids a new document reuses hides a draft; a session that pushes
// on a tab return without stamping breaks agreement.
{
  const reused = sequences.find(([name]) => name.startsWith('a new document on an older entry reuses no id'));
  const w = run(world({ ...reused[1], rules: { ...RULE, ids: 'document' } }), reused[2]);
  assert.notDeepEqual(reused[3](w), reused[4], 'redo over reused ids is told apart');
}
{
  const w = run(world({ routes: TABS, rules: { ...TODAY, seed: 'wrong-stamp-tab' } }), [['cold', '/'], ['select', 'other']]);
  assert.ok(broken(w)?.startsWith('I7'), 'the seeded stamp fault is refused');
}
{
  const [name, options, events, read, expected] = sequences.find(([name]) => name.startsWith('the first arrival at a shared key'));
  const w = run(world({ ...options, rules: { ...TODAY, seed: 'receipt-by-ticket' } }), events);
  assert.equal(see(w).url, '/a', 'using the earlier promise ticket rewrites the /b entry');
  assert.notDeepEqual(read(w), expected, name);
}
console.info(JSON.stringify({ sequences: sequences.length + keptSequences.length, selections: selections.length, runs: ran, words, wordRuns, trips, failures }));
console.info(JSON.stringify({ keptCosts }));
process.exit(failures ? 1 : 0);
