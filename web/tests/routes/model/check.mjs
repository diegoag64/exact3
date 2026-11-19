// Checks of the web route session's model (LLP 1172.007.000 §8): `bun web/tests/routes/model/check.mjs`.
//
// Every sequence holds its stated result and the settled invariants after each event, under each
// rule set. `bun web/tests/routes/model/emitted.mjs` runs the same events through the emitted
// session.
import assert from 'node:assert/strict';
import { world, run, apply, see, broken, TODAY, RULE, SAME } from './session.mjs';
import { sequences, TABS } from './sequences.mjs';

// A plan pays for a support only when a fact of the plan selects it (LLP 1172.007.000 §7).
export const selects = (plan) => ({
  session: plan.routed && (plan.navigates || plan.parameters || plan.scalarVisit),
  tabs: plan.roots > 1 || plan.ownedSlots || plan.callsBackOrSelect,
  entryValues: plan.scalarVisit && !plan.ownedSlots && plan.roots === 1 && !plan.callsBackOrSelect,
  elementScroll: plan.scrollers > 0,
  retainedScroll: plan.scrollers > 0 && plan.roots > 1 && plan.tabStacksMounted,
  visitFrames: plan.visitFrames > 0,
  split: plan.declaresSplit,
});
const selections = [
  ['a stack-only page links no retained-tab scrolling', { routed: true, navigates: true, roots: 1, scrollers: 1 }, 'retainedScroll', false],
  ['a page without a visit frame tracks no panes', { routed: true, navigates: true, roots: 1, visitFrames: 0 }, 'visitFrames', false],
  ['a page that declares no split ships none', { routed: true, navigates: true, roots: 2, declaresSplit: false }, 'split', false],
  ['a page with visit-owned slots keeps no values on its entries', { routed: true, navigates: true, roots: 1, ownedSlots: true, scalarVisit: true }, 'entryValues', false],
  ['a tabbed page with mounted stacks and a scroller links retained scrolling', { routed: true, navigates: true, roots: 2, scrollers: 1, tabStacksMounted: true }, 'retainedScroll', true],
];

const current = process.env.EXACT_ROUTE_MODEL_SEED === '1' ? { ...TODAY, seed: 'wrong-stamp-tab' } : TODAY;
let failures = 0, ran = 0;
const fail = (name, message) => { failures++; console.error(`FAIL ${name}\n     ${message}`); };
for (const [name, options, events, read, expected] of sequences) {
  const both = expected && typeof expected === 'object' && !Array.isArray(expected) && 'today' in expected;
  for (const [label, rules] of [['today', current], ['rule', RULE], ['same', SAME]]) {
    ran++;
    try {
      const w = world({ ...options, rules });
      for (const event of events) {
        apply(w, event);
        const law = event[0] === 'edit' ? null : broken(w);
        if (law && !(label === 'today' && law.startsWith(expected.todayBreaks))) throw Error(`after ${JSON.stringify(event)}: ${law}`);
      }
      assert.deepEqual(read(w), both ? expected[label] ?? expected.rule : expected);
    } catch (error) { fail(`${name} [${label}]`, error.message.split('\n').slice(0, 6).join('\n     ')); }
  }
}
for (const [name, plan, key, expected] of selections) {
  ran++;
  if (!!selects(plan)[key] !== expected) fail(name, `${key} is ${!expected}`);
}

// Every word of the events up to a length, from a cold home: the invariants hold after each event.
const ALPHABET = [['push', '/a'], ['push', '/b'], ['replace', '/b'], ['go', '/'], ['go', '/a'], ['open', '/a/more'], ['back'], ['link', '/a'],
  ['traverse', -1], ['traverse', 1], ['traverse', -2], ['reload'], ['select', 'other'], ['select', 'home'], ['draft', 'd'], ['back', undefined, 'hold'], ['confirm']];
const WORDS = [['home', '/'], ['other', '/other'], ['a', '/a', 'home'], ['b', '/b', 'home'], ['more', '/a/more', 'a']];
let words = 0;
const blocking = process.argv.includes('--blocking');
const length = Number(process.env.EXACT_ROUTE_MODEL_LENGTH ?? (blocking ? 3 : 4));
for (const rules of [current, RULE, SAME]) {
  const walk = (prefix) => {
    if (prefix.length) {
      words++;
      const w = world({ routes: WORDS, rules }), windowed = prefix.some((e) => e[2] === 'hold');
      apply(w, ['cold', '/']);
      for (const event of prefix) {
        apply(w, event);
        const law = broken(w);
        if (law && !(rules === current && windowed && /^I[67]/.test(law))) { fail('generated ' + JSON.stringify(prefix), law); return; }
      }
    }
    if (prefix.length < length) for (const event of ALPHABET) walk([...prefix, event]);
  };
  walk([]);
}

// Back then Forward, and Forward then Back, should leave the stack of addresses as it was. From
// equal states, each answer to D2 repairs round trips that `go` breaks. One that it fails and `go`
// passes must be the known case in which it never fired: an entry that holds an opened chain
// returns as one visit.
const TRIPS = [...ALPHABET.filter((e) => e[0] !== 'draft' && e[0] !== 'confirm' && !e[2]), ['push', '/other'], ['replace', '/a'], ['link', '/'], ['traverse', 2]];
// A round trip: away and straight back, by one entry, by two, or by two steps of one.
const AWAY = [[-1, 1], [1, -1], [-2, 2], [-1, -1, 1, 1], [1, 1, -1, -1]];
const trips = { taken: 0, today: 0, rule: 0, same: 0, worse: { rule: 0, same: 0 } };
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
        const t = trip(prefix, TODAY, steps), r = trip(prefix, RULE, steps), s = trip(prefix, SAME, steps);
        if (!t || !r || !s || t.before !== r.before || t.before !== s.before) continue;
        trips.taken++;
        if (!t.same) trips.today++;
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
  if (trips.rule >= trips.today) fail('round trips', JSON.stringify(trips));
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
console.info(JSON.stringify({ sequences: sequences.length, selections: selections.length, runs: ran, words, trips, failures }));
process.exit(failures ? 1 : 0);
