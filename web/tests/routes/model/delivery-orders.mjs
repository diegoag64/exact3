import assert from 'node:assert/strict';
import {cpSync, mkdirSync, mkdtempSync, readFileSync, renameSync, rmSync, writeFileSync} from 'node:fs';
import {join, resolve} from 'node:path';
import {pathToFileURL} from 'node:url';
import {spawnSync} from 'node:child_process';
import {createHash} from 'node:crypto';
import {entryIdentity, observedEntry, readingSeed, writeReadings} from './delivery-orders-readings.mjs';
import {site} from './emitted.mjs';
import {orderedPage} from './delivery-orders-page.mjs';
import {abc, arrive, back, generatedOrders, history, quiet, redirectOrders, row, toolbar} from './delivery-orders-schedules.mjs';
import {namedOrders} from './delivery-orders-named.mjs';

const path = url => url?.split('#')[0];
const destination = state => [state.visit, state.top];
const entryForVisit = (entry, visit, url) => entry.top?.[0] === visit && entry.url === url;
const equal = (a, b) => JSON.stringify(a) === JSON.stringify(b);
const signature = state => ({
  address:state.entries[state.at].url, view:destination(state), value:state.value, own:state.own, focus:state.focus,
  entries:state.entries.map(({key, url, top, kept}) => [key, url, top?.[0], top?.[2], kept]),
  owed:state.owed,
});

function accepts(kind, arg, before, after) {
  if (kind === 'link') return after.top === path(arg);
  const [verb, value = ''] = arg.split('-');
  if (verb === 'push' || verb === 'replace' || verb === 'go') return after.top === (value === 'home' ? '/' : '/' + value);
  if (verb === 'back') {
    const stack = before.router.tabs.find(([tab]) => tab === before.router.tab)[1];
    return equal(destination(after), stack[Math.max(0, stack.length - (value === 'twice' ? 3 : 2))]);
  }
  if (verb.startsWith('edit')) return after.value === Number(verb.slice(4));
  if (verb === 'own' && value.startsWith('edit')) return after.own[after.visit] === Number(value.slice(4));
  if (arg === 'other' || arg === 'home') return after.router.tab === arg;
  throw Error('No acceptance observation for ' + arg);
}

function requireDelivery(coverage, event, floor, context) {
  const delivered = coverage[event] ?? 0;
  assert.ok(delivered >= floor, context + ' delivered ' + delivered + '/' + floor + ' ' + event);
}

async function replay(create, walk, reading = false) {
  const page = create(), kept = new Map(), refusals = new Map(), departures = [], coverage = {};
  const foreign = new Set(), ordinary = [];
  const pushed = new Map(), links = new Set();
  const stepped = reading ? [] : null, seenEntries = new Map();
  let first, at, cut, goal, position = 0, accepted = 0, offered = 0, lastNotice;
  const fail = (id, why, state) => {
    if (first) return;
    first = {id, at, why};
    if (reading) Object.assign(first, {
      cut, state:signature(state),
      seenEntries:[...seenEntries.values()],
      visits:ordinary.map(({visit, url}) => [visit, url]),
      kept:[...kept],
    });
  };
  function remember(state) {
    if (!reading) return;
    const entry = state.entries[state.at];
    if (path(entry.url) === state.top) {
      const seen = {key:entry.key, url:entry.url, visit:state.visit};
      seenEntries.set(entryIdentity(seen), seen);
    }
  }
  const delivered = (kind, outcome) => {
    const key = kind + '/' + outcome;
    coverage[key] = (coverage[key] ?? 0) + 1;
  };
  function records(state, live) {
    for (const entry of state.entries) {
      if ((!entry.top && !foreign.has(entry.key)) || entry.top && path(entry.url) !== entry.top[2]) {
        fail('I8', 'entry records a different address', state);
        break;
      }
    }
    if (!live) return;
    const entry = state.entries[state.at];
    if (state.top !== path(entry.url)) fail('I6', 'view and address differ at settlement', state);
    else if (!entry.router || !equal(state.router, {tab:entry.router.tab, tabs:entry.router.tabs}) || state.visit !== entry.top?.[0])
      fail('I7', 'current record differs from the displayed router', state);
  }
  function protectedEntries(state) {
    for (const [key, expected] of refusals) {
      const entry = state.entries.find(item => item.key === key);
      if (!entry || entry.url !== expected.url || !equal(entry.top, expected.top))
        fail('I35', 'refusal destroys the departing or Forward entry ' + expected.url, state);
    }
  }
  function personDestination(state) {
    if (goal?.source !== 'person') return;
    const entry = state.entries[state.at];
    if (entry.key !== goal.key || entry.url !== goal.address || state.top !== goal.url)
      fail('I16', 'toolbar destination did not settle: ' + goal.address, state);
  }
  function quiet(state) {
    records(state, true);
    protectedEntries(state);
    personDestination(state);
    if (goal?.source === 'author' && (state.top !== goal.url || state.visit !== goal.visit))
      fail('I15', 'author destination was superseded: ' + goal.url, state);
    const matched = new Set();
    for (const {visit, url} of ordinary) {
      const index = state.entries.findIndex((entry, index) => !matched.has(index) && entryForVisit(entry, visit, url));
      if (index < 0) fail(url.includes('#') ? 'I18' : 'I12', 'accepted visit ' + url + ' is unreachable', state);
      else matched.add(index);
    }
    const prior = new Map();
    for (const [index, entry] of state.entries.entries()) {
      const visit = entry.top?.[0], url = pushed.get(visit);
      if (!url || !entryForVisit(entry, visit, url) || links.has(entry.key)) continue;
      if (prior.has(visit)) {
        const position = index > state.at ? 'ahead' : 'on or behind current';
        delivered('duplicate push entry', position);
        fail('I12', 'accepted push ' + url + ' has entries ' + prior.get(visit) + ' and ' + entry.key + ' (' + position + ')', state);
      } else prior.set(visit, entry.key);
    }
    const edit = kept.get(state.visit);
    if (edit && state.top === edit.url && state.own[state.visit] !== edit.value)
      fail('I22', 'the displayed visit lost its accepted edit', state);
  }
  function protect(entries) {
    for (const [key, entry] of entries) if (!refusals.has(key)) refusals.set(key, entry);
  }
  function discardProtected(key) {
    refusals.delete(key);
    for (const snapshot of departures) snapshot.delete(key);
  }
  function followNew(before, after, kind) {
    if (kind === 'reload') departures.length = 0;
    else for (const attempt of after.attempts.slice(before.attempts.length)) {
      const snapshot = new Map(attempt.from.map(entry => [entry.key, entry]));
      if (attempt.refusal) protect(snapshot);
      else departures.push(snapshot);
    }
  }
  function acceptHistory(kind, arg, before, after) {
    const {visit, top:address} = after;
    const url = kind === 'link' ? arg : address;
    const entry = after.entries[after.at];
    const newVisit = !before.router.tabs.some(([, stack]) => stack.some(([id]) => id === visit));
    const push = kind === 'link' || arg.startsWith('push-') || before.router.tab !== after.router.tab ||
      arg.startsWith('go-') && newVisit;
    if (push) {
      // The browser key identifies a toolbar destination. The accepted input decides the branch.
      const key = entryForVisit(entry, visit, url) && !before.entries.some(old => old.key === entry.key)
        ? entry.key : undefined;
      ordinary.length = ++position;
      ordinary.push({visit, url, key});
    } else if (arg.startsWith('replace-')) {
      ordinary[position] = {visit, url, key:ordinary[position].key};
    } else {
      const target = ordinary.findLastIndex((old, index) => index <= position && old.visit === visit && old.url === url);
      if (target >= 0) position = target;
    }
  }
  function followToolbar(entry) {
    let index = ordinary.findIndex(old => old.key === entry.key);
    if (index < 0) index = ordinary.findIndex(old => old.key === undefined && entryForVisit(entry, old.visit, old.url));
    // A stale carrier entry cannot put a visit cut by an accepted push back on the list.
    if (index >= 0) {
      ordinary[index].key = entry.key;
      position = index;
    }
  }
  await page.cold();
  const cold = page.details();
  assert.equal(cold.marker, 'function routeGates(){ function turn(body){');
  records(cold, true);
  assert.ok(!first, 'fresh publication must open at its stamped address');
  ordinary.push({visit:cold.visit, url:cold.top, key:cold.entries[cold.at].key});
  remember(cold);
  for ([at] of walk.events.entries()) {
    const event = walk.events[at], [kind, arg, mode] = event;
    cut = at + 1;
    const before = page.details();
    const addressed = before.entries[before.at];
    let outcome = 'delivered';
    if (kind === 'quiet') quiet(before);
    else if (kind === 'kept-value') {
      if (before.top !== '/x' || before.value !== arg) fail('I22', 'Back lost the kept edit on /x', before);
    }
    else if (kind === 'drain') {
      const seen = new Set();
      for (let remaining = before.entries.length + 1; remaining > 0; remaining--) {
        const old = page.details(), request = old.holding.find(id => !seen.has(id));
        if (request === undefined) break;
        seen.add(request);
        const result = await page.order(['arrival', request, 'entry']);
        delivered('drain-arrival', result);
        followNew(old, page.details(), 'arrival');
      }
    } else {
      if (kind === 'reload') {
        cut = at;
        if (!before.owed.length) quiet(before);
        cut = at + 1;
      }
      outcome = await page.order(event);
      if (kind === 'reject-phase' && outcome === 'delivered') protect(departures[arg] ?? []);
    }
    const after = page.details();
    let admitted;
    delivered(kind, outcome);
    if (walk.toolbar?.at === at) delivered(arg < 0 ? 'inserted Back' : 'inserted Forward', outcome);
    if (kind !== 'drain') followNew(before, after, kind);
    if (kind === 'advance' && walk.redirect) {
      const pushedEntry = walk.redirect === 'push';
      assert.equal(after.top, '/x', 'the scheduled authored redirect runs');
      assert.equal(after.at, before.at + Number(pushedEntry), 'the timer performs the stated history operation');
      assert.ok(entryForVisit(after.entries[after.at], after.visit, '/x'), 'the redirect stamps its visit');
      delivered('timer ' + walk.redirect, 'delivered');
      goal = {source:'author', visit:after.visit, url:after.top};
      acceptHistory('action', walk.redirect + '-x', before, after);
      if (pushedEntry) pushed.set(after.visit, after.top);
    }
    if (kind === 'action' || kind === 'link') {
      offered++;
      admitted = accepts(kind, arg, before, after);
      if (admitted) {
        accepted++;
        const changedDestination = !equal(destination(after), destination(before)) || before.router.tab !== after.router.tab;
        if (goal?.source === 'person') goal = {source:'author', visit:after.visit, url:after.top};
        if (changedDestination || kind === 'link') {
          goal = {source:'author', visit:after.visit, url:after.top};
          acceptHistory(kind, arg, before, after);
          if (kind === 'action' && arg.startsWith('push-')) pushed.set(after.visit, after.top);
        }
        if (kind === 'link' && !before.entries.some(entry => entry.key === after.entries[after.at].key))
          links.add(after.entries[after.at].key);
        if (arg.startsWith('own-edit'))
          kept.set(after.visit, {url:after.top, value:after.own[after.visit]});
        if (arg.startsWith('replace-') && changedDestination) {
          discardProtected(addressed.key);
          seenEntries.delete(entryIdentity(observedEntry(addressed)));
        }
        const branches = kind === 'link' || changedDestination && (arg.startsWith('push-') || arg === 'home' || arg === 'other');
        if (branches && after.at > before.at && after.entries[before.at]?.key === addressed.key) {
          // A person's accepted push from a browser entry explicitly branches away from its Forward list.
          for (const e of before.entries.slice(before.at + 1)) {
            if (after.entries.some(entry => entry.key === e.key)) continue;
            discardProtected(e.key);
            seenEntries.delete(entryIdentity(observedEntry(e)));
          }
        }
      }
    }
    if (kind === 'toolbar' && outcome === 'delivered') {
      cut = at;
      personDestination(before);
      cut = at + 1;
      const chosen = mode === 'entry-only' ? before.entries.find(entry => entry.key === before.toolbarTarget.key)
        : before.entries[before.at + arg];
      followToolbar(chosen);
      goal = {source:'person', key:chosen.key, address:chosen.url, url:path(chosen.url)};
    }
    if (kind === 'reload') {
      if (after.top !== path(addressed.url)) fail('I20', 'reload did not open the browser entry', after);
      for (const [id, edit] of kept)
        if (after.router.tabs.some(([, stack]) => stack.some(([visit]) => visit === id)) && after.own[id] !== edit.value)
          fail('I22', 'reload lost an edit on a live visit', after);
      if (goal?.source === 'author' && !before.owed.length && after.top !== goal.url)
        fail('I20', 'reload lost the last accepted destination', after);
      if (goal?.source === 'author') goal = undefined;
    }
    if (walk.fixture === 'order-scalar') {
      const edited = admitted && kind === 'action' && /^edit\d+$/.test(arg);
      const value = kind === 'reload' ? 0 : edited ? Number(arg.slice(4)) : before.value;
      if (after.value !== value) fail('I22', 'a root value changes only by an accepted edit or a reload', after);
    }
    if (kind === 'external-push')
      for (const entry of after.entries) if (entry.url === arg && !entry.top) foreign.add(entry.key);
    const effects = after.restored > before.restored || after.entryWrites.length > before.entryWrites.length ||
      !equal(destination(before), destination(after));
    if (kind === 'arrival' && outcome === 'delivered')
      lastNotice = effects || after.attempts.length > before.attempts.length;
    if ((kind === 'repeat' || kind === 'cache-notice') && lastNotice) {
      if (effects) fail('I21', 'a duplicate arrival changes the publication', after);
    }
    if (kind === 'reject-phase' || kind === 'arrival' || kind === 'drain' ||
        after.attempts.slice(before.attempts.length).some(attempt => attempt.refusal))
      protectedEntries(after);
    if (after.faults.length > before.faults.length && kind !== 'action')
      fail('I6', 'settlement aborted after a history write refused', after);
    remember(after);
    records(after, false);
    if ((kind === 'toolbar' && outcome === 'delivered' || kind === 'arrival' || kind === 'drain' || kind === 'reject-phase') &&
        !after.holding.some(id => !before.holding.includes(id))) personDestination(after);
    if (stepped) stepped.push({event, outcome, admitted, ...signature(after)});
  }
  return {first, accepted, offered, coverage, ...(stepped ? {trace:stepped, page} : {})};
}

const profiles = ['development', 'release'];
const floors = {
  named: 49,
  'early rejection': 8,
  'clock and silent hold': 28,
  'held action position': 54,
  'timer redirect position': 40,
  'cache ordering': 6,
  'submission refusal': 8,
  'settlement write refusal': 10,
  'toolbar at each boundary': 2044,
};
const group = walk => walk.kind ?? 'named';
const identity = walk => group(walk) + '/' + walk.name;
const firstKey = first => first ? first.id + '@' + first.at : null;
const coordinate = key => Number(key.split('@')[1]);
const invariant = key => key.split('@')[0];

const forwardSample = new Set([
  'early rejection/committed/AbortError/arrival/6/1',
  'clock and silent hold/folded/0/7/1',
  'held action position/replace/1/0/arrival/7/1',
  'cache ordering/none/pageshow/5/1',
  'submission refusal/correction/throw/5/1',
  'settlement write refusal/1/1/arrival/7/1',
]);

function sample(walks) {
  const seen = new Set();
  return walks.filter(walk => {
    if (!walk.kind) return true;
    if (walk.toolbar?.delta === 1) return forwardSample.has(walk.name);
    const key = walk.toolbar ? walk.kind + '/' + walk.toolbar.recipe : walk.kind;
    if (seen.has(key)) return false;
    if (walk.toolbar && walk.toolbar.at !== 3) return false;
    seen.add(key);
    return true;
  });
}

function classify(prior, current) {
  if (prior === current) return 'SAME';
  if (current === null) return 'BETTER';
  if (prior === null || invariant(prior) !== invariant(current) || coordinate(current) < coordinate(prior))
    return 'WORSE';
  return 'BETTER';
}

function blocks(prior, current, comparing) {
  return comparing ? prior === null && current !== null : classify(prior, current) === 'WORSE';
}

const ledgerPath = new URL('./delivery-orders-ledger.jsonl', import.meta.url);
const toolbarPrefix = 'toolbar at each boundary/';

function pack(results) {
  const rows = new Map();
  for (const id of [...results.development.keys()].sort()) {
    const dev = results.development.get(id), release = results.release.get(id);
    if (!dev && !release) continue;
    const end = id.startsWith(toolbarPrefix) ? id.lastIndexOf('/', id.lastIndexOf('/') - 1) : id.length;
    const recipe = id.slice(0, end), boundary = id.slice(end);
    if (!rows.has(recipe)) rows.set(recipe, []);
    rows.get(recipe).push(release === dev ? [boundary, dev] : [boundary, dev, release]);
  }
  return [...rows].map(row => JSON.stringify(row)).join('\n') + '\n';
}

function unpack(walks, text, removed) {
  const known = new Map(walks.map(walk => [identity(walk), walk]));
  const result = Object.fromEntries(profiles.map(profile => [profile, new Map()]));
  for (const line of text.trimEnd().split('\n').filter(Boolean)) {
    const [recipe, entries] = JSON.parse(line);
    for (const [boundary, dev, release = dev] of entries) {
      const id = recipe + boundary, walk = known.get(id);
      assert.ok(walk || removed, 'ledger names an unknown walk: ' + id);
      assert.ok(!result.development.has(id), 'duplicate ledger walk: ' + id);
      assert.ok(dev || release, 'ledger names a passing walk: ' + id);
      for (const [profile, verdict] of [['development', dev], ['release', release]]) {
        assert.ok(verdict === null || /^I\d+@\d+$/.test(verdict) && (!walk || coordinate(verdict) < walk.events.length),
          profile + ' has an invalid violation for ' + id);
        result[profile].set(id, verdict);
      }
      if (!walk) removed.push(id);
    }
  }
  assert.equal(pack(result), text, 'run --record to sort and compact the ledger');
  for (const id of removed ?? []) for (const profile of profiles) result[profile].delete(id);
  return result;
}

function newFailures(prior, results) {
  return profiles.reduce((count, profile) => count + [...results[profile]]
    .filter(([id, verdict]) => verdict && !prior[profile].get(id)).length, 0);
}

function recordLedger(file, prior, results, regressions, acceptWorse) {
  if (newFailures(prior, results) || regressions && !acceptWorse) return false;
  const temporary = new URL(file + '.' + crypto.randomUUID());
  try {
    writeFileSync(temporary, pack(results));
    renameSync(temporary, file);
  } finally { rmSync(temporary, {force:true}); }
  return true;
}

function recorderSeed(witness, seeded) {
  const directory = mkdtempSync(join(root, 'target/order-ledger-'));
  const fixture = pathToFileURL(join(directory, 'ledger.jsonl'));
  const removed = [];
  try {
    const prior = '["named/disappeared walk",[["","I8@0"]]]\n';
    writeFileSync(fixture, prior);
    const results = unpack([witness], readFileSync(fixture, 'utf8'), removed);
    assert.deepEqual(removed, ['named/disappeared walk']);
    assert.equal(results.development.size, 0);
    const id = identity(witness);
    const actual = firstKey(seeded.first);
    const baseline = Object.fromEntries(profiles.map(profile => [profile, new Map()]));
    for (const was of [null, 'I35@5', 'I8@3']) {
      const regressions = Number(classify(was, actual) === 'WORSE');
      assert.equal(regressions, 1);
      for (const profile of profiles) {
        baseline[profile].set(id, was);
        results[profile].set(id, actual);
      }
      assert.equal(recordLedger(fixture, baseline, results, regressions, false), false);
      assert.equal(readFileSync(fixture, 'utf8'), prior);
      if (was === null) {
        assert.equal(recordLedger(fixture, baseline, results, regressions, true), false, 'accepting changed failures cannot record a newly failing walk');
        assert.equal(readFileSync(fixture, 'utf8'), prior);
      }
    }
    assert.equal(recordLedger(fixture, baseline, results, 1, true), true);
    assert.equal(unpack([witness], readFileSync(fixture, 'utf8')).release.get(id), actual);
  } finally { rmSync(directory, {recursive:true, force:true}); }
}

const deliveryKeys = {
  'early rejection': {'reject-phase/delivered':8, 'arrival/delivered':4},
  'timer redirect position': {'timer push/delivered':20, 'timer replace/delivered':20, 'reject-phase/delivered':20, 'arrival/delivered':20},
  'toolbar at each boundary': {'toolbar/delivered':511},
};

function coverageCheck(group, counts) {
  for (const [event, floor] of Object.entries(deliveryKeys[group] ?? {}))
    requireDelivery(counts, event, floor, group);
}

function sampleCoverage(counts) {
  requireDelivery(counts, 'inserted Back/delivered', forwardSample.size, 'toolbar sample');
  requireDelivery(counts, 'inserted Forward/delivered', forwardSample.size, 'toolbar sample');
}

async function sampleSeed(make, profile) {
  const counts = {}, seen = new Set();
  for (const walk of generatedOrders()) {
    if (walk.toolbar?.at !== 3 || seen.has(walk.toolbar.recipe + '/' + walk.toolbar.delta)) continue;
    seen.add(walk.toolbar.recipe + '/' + walk.toolbar.delta);
    const result = await replay(() => make(walk.fixture, profile), walk);
    for (const [key, value] of Object.entries(result.coverage)) counts[key] = (counts[key] ?? 0) + value;
  }
  requireDelivery(counts, 'toolbar/delivered', forwardSample.size, 'old aggregate sample');
  assert.throws(() => sampleCoverage(counts), {message:'toolbar sample delivered 0/6 inserted Forward/delivered'});
}

function recordSummary(summaries, walk, result) {
  const name = group(walk);
  if (!summaries.has(name)) summaries.set(name, {walks:0, accepted:0, offered:0, outcomes:{}, coverage:{}});
  const summary = summaries.get(name), verdict = result.first?.id ?? 'PASS';
  summary.walks++;
  summary.accepted += result.accepted;
  summary.offered += result.offered;
  summary.outcomes[verdict] = (summary.outcomes[verdict] ?? 0) + 1;
  for (const [event, count] of Object.entries(result.coverage))
    summary.coverage[event] = (summary.coverage[event] ?? 0) + count;
}

async function timerSeeds(make, profile, witness) {
  const nearDeadline = async (ms, mutation) => {
    const events = [...witness.events.slice(0, 5), ['advance', ms], ['action', 'push-x'],
      ['arrival', 0, 'entry'], ['quiet']];
    const result = await replay(() => make(witness.fixture, profile, mutation), {...witness, events});
    return firstKey(result.first);
  };
  assert.equal(await nearDeadline(999), 'I15@8', profile + ' immediately releases the rejected request');
  assert.equal(await nearDeadline(999, 'release-after-deadline'), 'I35@7', profile + ' retains the request before the deadline');
  assert.equal(await nearDeadline(1000, 'release-after-deadline'), 'I15@8', profile + ' releases at the deadline');
  assert.equal(await nearDeadline(1001, 'release-after-deadline'), 'I15@8', profile + ' releases after the deadline');
  assert.equal(await nearDeadline(1001, 'cancel-release'), 'I35@7', profile + ' canceled release never runs');
}

async function promiseSeeds(make, profile, witness) {
  const handled = await replay(() => make(witness.fixture, profile, 'handled-committed-rejection'), witness, true);
  assert.equal(firstKey(handled.first), null, profile + ' allows the handler to handle a chained rejection');
  assert.deepEqual(handled.page.details().faults, []);
  const evidence = readFileSync(new URL('./navigation-evidence.jsonl', import.meta.url), 'utf8')
    .trimEnd().split('\n').map(line => JSON.parse(line)).filter(row => row.case === 'already-current');
  assert.equal(evidence.length, 3);
  const walk = {...witness, events:[...witness.events.slice(0, 4), ['arrival', 0, 'entry']]};
  const same = await replay(() => make(witness.fixture, profile, 'already-current-traversal'), walk, true);
  const details = same.page.details();
  assert.equal(details.marker, 'committed,finished', profile + ' delivers both callbacks to the emitted handler');
  for (const {engine, events} of evidence) {
    const [submit, ...signals] = events;
    assert.equal(submit[0], 'submit');
    assert.deepEqual(details.settlements, signals.map(([phase]) => [0, phase, 'fulfilled', 'k3']), engine);
  }
  assert.equal(same.trace.at(-1).outcome, 'no new promise signal');
  assert.deepEqual(same.trace[2].entries, same.trace.at(-1).entries, profile + ' same-key traversal creates no entry change');
}

async function firefoxSeed(make, profile) {
  const walk = namedOrders.find(walk => walk.name === 'Firefox rejection then two arrivals');
  const tape = readFileSync(new URL('./navigation-evidence.jsonl', import.meta.url), 'utf8')
    .trimEnd().split('\n').map(line => JSON.parse(line))
    .find(row => row.engine === 'firefox' && row.case === 'toolbar-back-queued');
  const expected = tape.events.flatMap(event => {
    if (event[0] === 'navigate') return [['navigate', event[2] === 'A' ? 'authored' : 'person', event[4]]];
    if (event[0] === 'currententrychange') return [['entry', event[3]]];
    return [];
  });
  const control = await replay(() => make(walk.fixture, profile), walk, true);
  assert.deepEqual(control.page.details().traversalSignals, expected, profile + ' replays the Firefox announcement and entry order');
  assert.equal(firstKey(control.first), null);
  const create = () => make(walk.fixture, profile, 'require-traversal-announcement');
  const coupled = {...walk, events:walk.events.filter(([kind]) => !kind.startsWith('announce'))
    .map(event => event[0] === 'toolbar' ? ['toolbar', -1] : event)};
  assert.equal(firstKey((await replay(create, coupled)).first), null, profile + ' coupled signals mask the bad assumption');
  const split = await replay(create, walk);
  assert.equal(firstKey(split.first), 'I16@8', profile + ' the toolbar entry still arrives without a new announcement');
}

async function seeds(make, profile) {
  readingSeed();
  const discarded = namedOrders.find(row => row.name === 'Back returns to a kept edit on a discarded entry');
  const keptPrefix = {...discarded, events:discarded.events.slice(0,-1)};
  const keptResult = await replay(() => make(discarded.fixture, profile), keptPrefix, true);
  assert.equal(firstKey(keptResult.first), null, profile + ' Back keeps the edit after the entry is discarded');
  const keptEnd = keptResult.trace.at(-1);
  assert.deepEqual([keptEnd.address,keptEnd.view[1],keptEnd.value], ['/x','/x',7]);
  for (const [name, seed, at, value] of [
    ['root edit survives a late receipt and Back', 'root-changes-on-back', 5, 7],
    ['own edit survives Forward', 'own-missing-on-forward', 4, 7],
    ['own edit beneath the top survives reload', 'own-missing-beneath-top', 4, 7],
  ]) {
    const walk = namedOrders.find(row => row.name === name);
    const control = await replay(() => make(walk.fixture, profile), walk, true);
    const terminal = control.trace.at(-1);
    assert.equal(firstKey(control.first), null, profile + ' settles ' + name);
    assert.equal(walk.fixture === 'order-scalar' ? terminal.value : terminal.own[terminal.view[0]], value, JSON.stringify(control.trace));
    const broken = await replay(() => make(walk.fixture, profile, seed), walk, true);
    assert.equal(firstKey(broken.first), 'I22@' + at, profile + ' refuses ' + seed);
    console.info('ROUTE_ORDER_KEPT_SEED ' + JSON.stringify({profile, seed, at, terminal}));
  }
  const folded = namedOrders.find(walk => walk.name === 'old receipt keeps the newer folded Back');
  const foldedResult = await replay(() => make(folded.fixture, profile), folded, true);
  assert.deepEqual(foldedResult.trace.filter(({event}) => event[0] === 'arrival' || event[0] === 'drain')
    .map(({address, view, entries}) => [address, view[1], entries.map(([, url, , record]) => [url, record])]), [
    ['/', '/', [['/','/'], ['/a','/a'], ['/','/'], ['/c','/c'], ['/x','/x']]],
    ['/a', '/', [['/','/'], ['/a','/a'], ['/','/'], ['/c','/c'], ['/x','/x']]],
    ['/', '/', [['/','/'], ['/a','/a'], ['/','/'], ['/c','/c'], ['/x','/x']]],
  ], profile + ' the old receipt keeps the newer traversal and its folded follow-up');
  const landing = namedOrders.find(walk => walk.name === 'receipt before the next frame carries the heading landing');
  const frameFocus = async seed => {
    const result = await replay(() => make(landing.fixture, profile, seed), landing, true);
    assert.equal(result.trace.find(({event}) => event[0] === 'arrival').outcome, 'delivered');
    return result.trace.find(({event}) => event[0] === 'frames').focus;
  };
  assert.equal(await frameFocus(), 'heading', profile + ' the existing frame lands on the corrective entry');
  assert.equal(await frameFocus('forget-arrival-entry'), undefined, profile + ' losing the handoff leaves focus unset');
  const focus = namedOrders.find(walk => walk.name === 'focus changed before held replacement arrives');
  const focused = await replay(() => make(focus.fixture, profile), focus, true);
  assert.equal(focused.trace.find(({event}) => event[0] === 'arrival').focus, 'edit2',
    profile + ' a corrective write leaves the chosen control focused');
  const guard = namedOrders.find(walk => walk.name === 'corrective push bypasses authored navigate');
  const guarded = await replay(() => make(guard.fixture, profile), guard, true);
  assert.equal(guarded.page.details().navigations, '0', profile + ' a corrective push runs no authored navigate');
  await guarded.page.order(['link', '/y']);
  assert.equal(guarded.page.details().navigations, '1', profile + ' an independent link runs authored navigate');
  for (const [name, delivery, kind, missed] of [
    ['intermediate settlement push throws', 'arrival/history write threw', 'push-fault', 2],
    ['correction committed', 'reject-phase/delivered', 'reject-phase', 9],
  ]) {
    const fault = namedOrders.find(walk => walk.name === name);
    const open = () => make(fault.fixture, profile);
    requireDelivery((await replay(open, fault)).coverage, delivery, 1, profile + ' ' + name);
    const untargeted = {...fault, events:fault.events.map(event =>
      event[0] === kind ? [kind, missed, ...event.slice(2)] : event)};
    const missedFault = await replay(open, untargeted);
    assert.throws(() => requireDelivery(missedFault.coverage, delivery, 1, name),
      {message:name + ' delivered 0/1 ' + delivery});
  }
  const redirect = namedOrders.find(walk => walk.name === 'redirect push/1/0/arrival');
  const redirected = await replay(() => make(redirect.fixture, profile), redirect, true);
  const redirectFrame = redirected.trace.find(({event}) => event[0] === 'advance');
  const [redirectVisit, redirectUrl] = redirectFrame.view;
  assert.equal(redirectUrl, '/x');
  assert.equal(redirected.first?.id, 'I12', profile + ' losing the redirect is a reachability failure');
  assert.equal(redirected.first.why, 'accepted visit /x is unreachable');
  assert.ok(redirected.first.visits.some(([id, url]) => id === redirectVisit && url === '/x'));
  assert.ok(redirectFrame.entries.some(([, url, id]) => id === redirectVisit && url === '/x'));
  assert.ok(!redirected.trace.at(-1).entries.some(([, url, id]) => id === redirectVisit && url === '/x'));
  await assert.rejects(replay(() => make(redirect.fixture, profile, 'skip-redirect-timer'), redirect),
    {message:/^the scheduled authored redirect runs/});

  const ordinary = namedOrders.find(walk => walk.name === 'ordinary navigation uses the browser entry');
  const ordinaryControl = await replay(() => make(ordinary.fixture, profile), ordinary, true);
  const toolbarMoves = ordinaryControl.trace.filter(({event}) => event[0] === 'toolbar');
  assert.deepEqual(toolbarMoves.map(({address, view}) => [address, view[1]]), [['/b','/b'], ['/r','/r']]);
  const ignored = await replay(() => make(ordinary.fixture, profile, 'ignore-toolbar-back'), ordinary);
  assert.equal(firstKey(ignored.first), 'I16@5', profile + ' detects ignored Back before Forward');
  const forward = namedOrders.find(walk => walk.name === 'two held pushes and refusal');
  assert.equal(firstKey((await replay(() => make(forward.fixture, profile), forward)).first), null);
  const destructive = await replay(() => make(forward.fixture, profile, 'push-at-toolbar-back'), forward);
  assert.equal(destructive.first?.id, 'I12', profile + ' detects Forward lost after a push at toolbar arrival');
  assert.equal(destructive.first.why, 'accepted visit /y is unreachable');
  const withForward = namedOrders.find(walk => walk.name === 'rejected Back with a preexisting Forward entry');
  const destroyed = await replay(() => make(withForward.fixture, profile, 'push-before-back-refusal'), withForward);
  assert.equal(firstKey(destroyed.first), 'I35@5', profile + ' reads Forward at Back submission');
  assert.equal(destroyed.first.why, 'refusal destroys the departing or Forward entry /c');
  const heldPush = namedOrders.find(walk => walk.name === 'held tab then two pushes, refused');
  assert.equal(firstKey((await replay(() => make(heldPush.fixture, profile), heldPush)).first), null);
  const duplicate = await replay(() => make(heldPush.fixture, profile, 'duplicate-accepted-push'), heldPush);
  assert.equal(firstKey(duplicate.first), 'I12@8', profile + ' detects a duplicate accepted /y push');
  assert.match(duplicate.first.why, /^accepted push \/y has entries /);
  const repeatedAddress = namedOrders.find(walk => walk.name === 'held push to an earlier URL as a new visit');
  const late = await replay(() => make(repeatedAddress.fixture, profile), repeatedAddress);
  assert.equal(late.coverage['duplicate push entry/ahead'], 1, profile + ' records the extra Forward entry after the late arrival');
  const witness = namedOrders.find(walk => walk.name === 'committed rejects before late arrival');
  await timerSeeds(make, profile, witness);
  await promiseSeeds(make, profile, witness);
  await firefoxSeed(make, profile);
  await sampleSeed(make, profile);
  const missing = namedOrders.find(walk => walk.name === 'single late Back');
  const open = () => make(witness.fixture, profile);
  const untampered = await replay(open, witness);
  assert.equal(firstKey(untampered.first), null, profile + ' observes the committed rejection followed by an arrival');
  const omitted = await replay(open, {...witness, events:witness.events.filter(([kind]) => kind !== 'arrival')}, true);
  assert.equal(firstKey(omitted.first), 'I6@6', profile + ' detects nonsettlement with the real arrival omitted');
  assert.deepEqual([omitted.first.state.address, omitted.first.state.view[1]], ['/c','/b']);
  const unstamped = await replay(() => make(missing.fixture, profile, 'missing-entry-record'), missing);
  assert.equal(firstKey(unstamped.first), 'I8@0', profile + ' detects a missing record through the publication');
  assert.equal(classify(null, firstKey(unstamped.first)), 'WORSE');
  const overwritten = await replay(() => make(witness.fixture, profile, 'overwrite-refused-entry'), witness);
  assert.equal(firstKey(overwritten.first), 'I35@4', profile + ' detects a refused Back overwriting its entry');
  assert.equal(classify(firstKey(untampered.first), firstKey(overwritten.first)), 'WORSE');
  recorderSeed(witness, overwritten);
  console.info('ROUTE_ORDER_SEEDS ' + profile + ' ignored toolbar Back I16@5, lost Forward visit I12, erased Forward snapshot I35@5, duplicate push I12@8, deadline I35@7/I15@8, same-key and handled promises, split Firefox receipt I16@8, omitted arrival I6@6, unstamped push I8@0, refused Back I35@4');
}

async function historySeeds(make, profile) {
  const walk = namedOrders.find(walk => walk.name === 'late arrival after accepted push');
  const open = () => make(walk.fixture, profile);
  const [a, b, c, retreat, push, advance, arrival] = walk.events;
  const ordinary = {...walk, events:[a, b, c, retreat, arrival, push, advance, quiet]};
  const control = await replay(open, ordinary, true);
  const late = await replay(open, walk, true);
  const settled = ({trace}) => {
    const {address, view, entries} = trace.at(-1);
    return [address, view[1], entries.map(([, url]) => url)];
  };
  assert.equal(firstKey(control.first), null, profile + ' ordinary push after Back settles');
  assert.equal(late.trace[6].outcome, 'delivered', profile + ' delivers the held traversal');
  assert.equal(late.accepted, late.offered, profile + ' accepts each authored input');
  assert.deepEqual(settled(control), ['/x', '/x', ['/', '/a', '/b', '/x']]);
  assert.deepEqual(settled(late), settled(control), profile + ' late push fixture settles in ordinary history');
  assert.equal(firstKey(late.first), null, profile + ' late push preserves every owed visit');

  const stale = await replay(() => make(walk.fixture, profile, 'stamp-only-receipt'), walk, true);
  assert.deepEqual(settled(stale), ['/b', '/x', ['/', '/a', '/b', '/c', '/x']]);
  assert.equal(firstKey(stale.first), 'I8@6', profile + ' catches the record stamped onto the wrong entry');

  const retreatOnly = row('authored Back with Forward intact', [...abc, back, arrive(), quiet]);
  const retained = await replay(open, retreatOnly, true);
  assert.equal(firstKey(retained.first), null);
  assert.deepEqual(settled(retained), ['/b', '/b', ['/', '/a', '/b', '/c']]);
  const dropped = await replay(() => make(walk.fixture, profile, 'drop-forward-after-back'), retreatOnly, true);
  assert.deepEqual(settled(dropped), ['/b', '/b', ['/', '/a', '/b']]);
  assert.equal(firstKey(dropped.first), 'I12@5', profile + ' protects Forward after an authored Back');
  assert.equal(dropped.first.why, 'accepted visit /c is unreachable');

  const branch = row('push after toolbar Back', [...abc, toolbar(-1), ...history('x'), quiet]);
  const branched = await replay(open, branch, true);
  assert.equal(firstKey(branched.first), null);
  assert.deepEqual(settled(branched), ['/x', '/x', ['/', '/a', '/b', '/x']]);
  const wrong = await replay(() => make(walk.fixture, profile, 'push-from-wrong-entry'), branch, true);
  assert.equal(wrong.trace[3].address, '/b', profile + ' delivers toolbar Back to /b');
  assert.deepEqual(settled(wrong), ['/x', '/x', ['/', '/a', '/x']]);
  assert.equal(firstKey(wrong.first), 'I12@5', profile + ' keeps the toolbar destination behind the new push');
  assert.equal(wrong.first.why, 'accepted visit /b is unreachable');
  console.info(`ROUTE_ORDER_HISTORY_SEEDS ${profile} settled late push PASS, stale record I8@6, lost Forward /c I12@5, lost toolbar destination /b I12@5`);
}

async function guardedRecordSeed(work) {
  const directory = mkdtempSync(join(root, 'target/order-ledger-'));
  const file = pathToFileURL(join(directory, 'ledger.jsonl'));
  const prior = readFileSync(ledgerPath, 'utf8');
  writeFileSync(file, prior);
  try {
    assert.equal(await run(work, '--record', 'full', 'overwrite-refused-entry', false, work, file),
      false, 'the recorder refuses a checked-in pass that fails in both publications');
    assert.equal(readFileSync(file, 'utf8'), prior, 'the refused recording preserves the ledger');
    console.info('ROUTE_ORDER_RECORDER_SEED I35@4 refused in both publications');
  } finally { rmSync(directory, {recursive:true, force:true}); }
}

async function run(work, mode, selection = 'full', forcedSeed = '', acceptWorse = false, control, seedLedger) {
  const started = performance.now();
  const walks = [...namedOrders, ...generatedOrders(), ...redirectOrders()];
  const ids = walks.map(identity);
  assert.equal(new Set(ids).size, ids.length, 'walk identities are unique');
  const classes = Object.groupBy(walks, group);
  for (const [name, floor] of Object.entries(floors))
    assert.ok((classes[name]?.length ?? 0) >= floor, name + ' generates at least ' + floor + ' walks');
  const selected = seedLedger ? walks.filter(walk => walk.name === 'committed rejects before late arrival')
    : selection === 'sample' ? sample(walks) : walks;
  if (selection === 'sample')
    assert.equal(selected.filter(walk => walk.toolbar?.delta === 1).length, forwardSample.size, 'all sampled Forward walks exist');
  const results = Object.fromEntries(profiles.map(profile => [profile, new Map()]));
  const readings = [], acceptedChanges = [];
  const removed = mode === '--record' ? [] : undefined;
  const comparing = mode.startsWith('--compare');
  const file = seedLedger ?? ledgerPath;
  const expected = unpack(walks, readFileSync(file, 'utf8'), removed);
  const controlResults = control && Object.fromEntries(profiles.map(profile => [profile, new Map()]));
  if (mode === '--check' && !forcedSeed) {
    assert.throws(() => unpack(walks, '["named/no such walk",[["","I8@0"]]]'), {message:/unknown walk/});
    assert.equal(classify('I8@2', 'I8@1'), 'WORSE');
    assert.equal(classify('I8@2', 'I35@3'), 'WORSE');
    assert.equal(classify('I8@2', 'I8@3'), 'BETTER');
    assert.equal(classify('I8@2', null), 'BETTER');
    assert.equal(blocks('I8@2', 'I35@3', true), false);
    assert.equal(blocks('I8@2', 'I35@3', false), true);
    assert.equal(blocks(null, 'I8@2', true), true);
    await guardedRecordSeed(work);
  }
  const inPublication = (directory, fixture, profile, seed) =>
    orderedPage(site(join(directory, 'delivery-' + fixture, profile)), seed);
  const make = (fixture, profile, seed) => inPublication(work, fixture, profile, seed);
  const errors = [];
  let regressions = 0;
  for (const profile of profiles) {
    const summaries = new Map(), comparison = {WORSE:0, SAME:0, BETTER:0, bothPass:0};
    const passFail = {WORSE:0, SAME:0, BETTER:0};
    const pairs = {}, acceptedWorse = {};
    const start = performance.now();
    for (const walk of selected) {
      const id = identity(walk);
      const seed = walk.name === 'committed rejects before late arrival' ? forcedSeed : undefined;
      const create = () => make(walk.fixture, profile, seed);
      const reading = mode === '--readings';
      const result = await replay(create, walk, reading);
      recordSummary(summaries, walk, result);
      const baseline = control && await replay(() => inPublication(control, walk.fixture, profile, seedLedger ? seed : undefined), walk);
      if (baseline) controlResults[profile].set(id, firstKey(baseline.first));
      const actual = firstKey(result.first), prior = (controlResults ?? expected)[profile].get(id) ?? null;
      results[profile].set(id, actual);
      if (reading) readings.push({profile, id, actual, walk, create, ...result, page:undefined});
      {
        const verdict = classify(prior, actual);
        const pair = [prior, actual].map(key => key ? invariant(key) : 'PASS').join(' -> ');
        pairs[pair] = (pairs[pair] ?? 0) + 1;
        if (comparing && prior !== actual && pairs[pair] <= 3) {
          const {trace} = await replay(create, walk, true);
          console.info('ROUTE_ORDER_CHANGED_TRACE ' + JSON.stringify({profile, id, prior, actual, trace}));
        }
        if (prior === null && actual === null) comparison.bothPass++;
        else {
          comparison[verdict]++;
          passFail[prior === null ? 'WORSE' : actual === null ? 'BETTER' : 'SAME']++;
        }
        if (blocks(prior, actual, comparing)) {
          const observed = await replay(create, walk, true);
          const trace = observed.trace.map(({event, outcome, address, view, entries}) => [event, outcome, address, view[1], entries]);
          const message = `WORSE ${profile} ${id} ${prior ?? 'PASS'} -> ${actual}`;
          const before = control && await replay(() => inPublication(control, walk.fixture, profile), walk, true);
          console.error(message + ' ' + result.first.why + ' ' + JSON.stringify({trace, control:before?.trace}));
          regressions++;
          if (acceptWorse) acceptedWorse[pair] = (acceptedWorse[pair] ?? 0) + 1;
        } else if (actual !== prior) {
          console.info(`CHANGED ${profile} ${id} ${prior ?? 'PASS'} -> ${actual ?? 'PASS'}`);
        }
      }
    }
    for (const [name, counts] of summaries) {
      const floor = counts.offered - (name === 'named' ? 2 : 0);
      if (counts.accepted < floor) errors.push(profile + ' ' + name + ' accepts only ' + counts.accepted + '/' + counts.offered);
      try {
        if (selection === 'full') coverageCheck(name, counts.coverage);
        else if (name === 'toolbar at each boundary') sampleCoverage(counts.coverage);
      } catch (error) { errors.push(profile + ' ' + error.message); }
    }
    if (mode === '--check' && !forcedSeed) {
      await seeds(make, profile);
      await historySeeds(make, profile);
    }
    const totals = [...summaries.values()].reduce((sum, item) =>
      ({accepted:sum.accepted + item.accepted, offered:sum.offered + item.offered}), {accepted:0, offered:0});
    console.info('ROUTE_ORDER_CLASSES ' + JSON.stringify({profile, summaries:Object.fromEntries(summaries), ...totals,
      ...comparison, passFail, pairs, ms:Math.round(performance.now()-start)}));
    if (acceptWorse) acceptedChanges.push({profile, pairs:acceptedWorse});
  }
  assert.deepEqual([...results.development.keys()], [...results.release.keys()], 'profile walk identities agree');
  console.info('ROUTE_ORDER_IDENTITIES ' + JSON.stringify({
    walks:selected.length, digest:createHash('sha256').update(JSON.stringify(selected.map(identity))).digest('hex'),
    ms:Math.round(performance.now()-started),
  }));
  const newlyFailing = removed ? newFailures(expected, results) : 0;
  if (newlyFailing || regressions && !acceptWorse || errors.length) {
    for (const error of errors) console.error(error);
    console.error(`${regressions} route walk regressions and ${errors.length} coverage failures`);
    if (newlyFailing) console.error(`Ledger unchanged. ${newlyFailing} passing walks now fail.`);
    else if (regressions && removed) console.error('Ledger unchanged. Review each WORSE walk before running --record --accept-worse.');
    return false;
  }
  if (mode === '--readings') {
    const output = join(root, 'target/route-readings');
    mkdirSync(output, {recursive:true});
    await writeReadings(output, readings, async (reading, events) => {
      const {page} = await replay(reading.create, {...reading.walk, events}, true);
      return page;
    });
  }
  if (removed) {
    assert.ok(recordLedger(file, expected, results, regressions, acceptWorse));
    for (const changes of acceptedChanges) console.info('ROUTE_ORDER_ACCEPTED_WORSE ' + JSON.stringify(changes));
    for (const id of removed) console.info('DROPPED ' + id + ' (walk no longer exists)');
  }
  return true;
}

const root = resolve(import.meta.dirname, '../../../..');

function publishSource(source) {
  const readings = join(root, 'target/route-readings');
  mkdirSync(readings, {recursive:true});
  const snapshot = mkdtempSync(join(readings, 'source-'));
  const tree = join(snapshot, 'tree'), publications = join(snapshot, 'publications');
  const command = (argv, cwd = root, env = process.env) => {
    const result = spawnSync(argv[0], argv.slice(1), {cwd, env, stdio:'inherit'});
    if (result.error) throw result.error;
    assert.equal(result.status, 0, argv[0] + ' failed to publish the source snapshot');
  };
  try {
    if (source) {
      mkdirSync(tree);
      const archive = join(snapshot, 'tree.tar');
      command(['git', 'archive', '--output=' + archive, 'HEAD']);
      command(['tar', '-xf', archive, '-C', tree]);
      rmSync(archive);
      rmSync(join(tree, 'web/src'), {recursive:true});
      cpSync(source, join(tree, 'web/src'), {recursive:true});
      cpSync(import.meta.dirname, join(tree, 'web/tests/routes/model'), {recursive:true});
    }
    command(['cargo', 'test', '-p', 'exact-web-routes-check', '--release', '-j', '4',
      'publish_model::route_model_publish_orders', '--', '--ignored', '--exact', '--nocapture'], source ? tree : root,
    {...process.env, EXACT_ROUTE_ORDER_PUBLICATIONS:publications, CARGO_INCREMENTAL:'0', CARGO_BUILD_JOBS:'4',
      CARGO_TARGET_DIR:source ? join(snapshot, 'build') : join(root, 'target')});
    return {snapshot, publications};
  } catch (error) {
    rmSync(snapshot, {recursive:true, force:true});
    throw error;
  }
}

if (import.meta.main) {
  const [mode, ...args] = process.argv.slice(2);
  const flags = args.filter(arg => arg.startsWith('--'));
  const [work, control, ...extra] = args.filter(arg => !arg.startsWith('--'));
  const acceptWorse = flags.includes('--accept-worse');
  assert.ok(['--check','--record','--readings','--compare','--compare-publications'].includes(mode) &&
    !extra.length && (!control || mode === '--compare-publications' || mode === '--record') && (work || mode === '--record') && flags.length <= 1 &&
    flags.every(flag => flag === '--sample' && mode === '--check' || flag === '--accept-worse' && mode === '--record'),
    'use --record [publications [control]] [--accept-worse], --compare web/src, --compare-publications publications [control], or --check or --readings with publications');
  const forcedSeed = process.env.EXACT_ROUTE_DELIVERY_SEED ?? '';
  assert.ok(!forcedSeed || mode === '--check' && forcedSeed === 'overwrite-refused-entry', 'unknown delivery order seed');
  const input = mode === '--compare' ? publishSource(resolve(work)) : !work ? publishSource() : null;
  try {
    if (!await run(input?.publications ?? resolve(work), mode, flags.includes('--sample') ? 'sample' : 'full',
      forcedSeed, acceptWorse, control && resolve(control))) process.exitCode = 1;
  } finally { if (input) rmSync(input.snapshot, {recursive:true, force:true}); }
}
