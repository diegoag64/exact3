import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import {once, random} from '../../support/differential.mjs';
import awaited from './delivery-awaited.json';

const previous = name => readFileSync(new URL(`./ffdc3387/route-${name}.js`, import.meta.url), 'utf8');
const priorSession = previous('session'), priorCommit = previous('commit'), priorReceipt = previous('receipt');
const priorFocus = previous('focus');
const table = tabs => `routes nav
  ${tabs ? 'tab ' : ''}home "/"
    a "/a"
    b "/b"
    x "/x"
    y "/y"
${tabs ? '  tab other "/other"\n' : ''}`;
const action = (id, body) => ({id, body});
function fixture(tabs, actions) {
  const edits = Array.from({length: 10}, (_, i) => action('edit' + (i+1), 'count = ' + (i+1)));
  return table(tabs) + 'component Walk\n  state count = 0\n  state saved = nav\n' +
    [...actions, ...edits].map(({id, body}, i) => `  action apply${i}\n    ${body}\n`).join('') +
    '  view\n    main\n      text top(nav).url testId="top"\n      text `${top(nav).id}` testId="visit"\n      text `${count}` testId="count"\n' +
    [...actions, ...edits].map(({id}, i) => `      button press=apply${i} testId="${id}"\n        text "${id}"\n`).join('');
}
const pushes = ['a', 'b', 'x', 'y'].map(p => action('push-' + p, `nav = push(nav, "/${p}")`));
const saved = [action('save', 'saved = nav'), action('saved', 'nav = saved'),
  action('saved-push', 'nav = push(saved, "/a")'), action('saved-replace', 'nav = replace(saved, "/a")')];
const shared = [...pushes, ...saved, action('go-a', 'nav = go(nav, "/a")'), action('go-home', 'nav = go(nav, "/")'),
  action('open-home', 'nav = open(nav, "/")'), action('replace-x', 'nav = replace(nav, "/x")')];
export const deliveryFixtures = {
  scalar: fixture(false, shared),
  tabs: fixture(true, [...shared, action('back', 'nav = back(nav)'),
    action('home', 'nav = select(nav, "home")'), action('other', 'nav = select(nav, "other")')]),
  // A saved-router store is the only operation that can select release traversal here.
  saved: fixture(true, [...pushes, ...saved.filter(a => a.id !== 'saved')]),
};

function select(source, key, enabled) {
  const start = `/*${key}{*/`, end = `/*}${key}*/`;
  return source.replaceAll(new RegExp(RegExp.escape(start) + '([\\s\\S]*?)/\\*}else\\{\\*/([\\s\\S]*?)' +
    RegExp.escape(end), 'g'), (_, yes, no) => enabled ? yes : no);
}

function legacy(id, profile) {
  const tabs = id !== 'scalar';
  const development = profile === 'development';
  // The archived no-scroller session is assembled with the same selections as these fixtures.
  const capture = `
function routeCapture(){if(!published||traversing||publishing)return;
const focus=routePath(document.activeElement);if(focus.length)navigation.updateCurrentEntry({state:{...current(),focus,focusVisit:routeTop()[0],focusFrame:routeOwner(document.activeElement)}});}
function routeHeading(node=r,within=false){if(node.inert||node.hidden)return;within||=!!node.getAttribute('data-route-frame');if(within&&(/^h[1-6]$/i.test(node.tagName)||node.getAttribute('role')==='heading'))return routeVisible(node)?node:null;for(const child of node.children){const heading=routeHeading(child,within);if(heading)return heading;}}
function routeRestore(){let node=routeNode(current().focus,current().focusVisit,current().focusFrame);if(!routeVisible(node)){node=routeHeading()||routeHeading(r,true);if(node)node.setAttribute('tabindex','-1');}node?.focus({preventScroll:true});}
`;
  let source = priorSession + capture + priorFocus + priorCommit + priorReceipt;
  for (const [key, selected] of Object.entries({
    'tab-focus': tabs, 'path-params': false, ancestor: false, fallback: false,
    back: development || id === 'tabs', replace: true, tabs, 'private-visit': false, visit: !tabs,
  })) source = select(source, key, selected);
  for (const [anchor, body] of [
    ['/*route.retire*/', development ? 'routeRetire(nav);' : ''],
    ['/*arrival.pane*/', "r.querySelector('[data-k=n0]')"],
    ['/*arrival.overlay*/', ''],
    ['/*route.blur*/', ''],
  ]) source = once(source, anchor, body);
  if (!tabs) for (const [anchor, replacement] of [
    ['function routeCommit(){', 'function routeCommit(visit){'],
    ['target=!traversing&&!tabChanged&&changed&&now.length<old.length&&routeTarget(top)',
      'target=!traversing&&!tabChanged&&changed&&now.length<old.length&&(visit?.[0]===nav?visit[1]:routeTarget(top)[0])'],
    ['pending=target.key;navigation.traverseTo(target.key);', 'pending=target;navigation.traverseTo(target);'],
  ]) source = once(source, anchor, replacement);
  return source;
}

function instrument(source, id, profile, archived, seed) {
  if (archived) {
    const start = id === 'scalar' ? 'const routeRoot=routeRows.find' : 'function routeShape(value)';
    source = once(source, new RegExp(RegExp.escape(start) + '[\\s\\S]+?(?=let s0=)'), legacy(id, profile));
    if (id === 'scalar') {
      // The old visit runtime took the stamp's values directly and queried the native target.
      const runtime = readFileSync(new URL('./ffdc3387/visit.js', import.meta.url), 'utf8');
      source = once(source, 'const routeInitial=structuredClone(read());restore(structuredClone(current().visitState||routeInitial));', runtime);
    }
  }
  if (seed === 'toolbar') source = once(source, 'if(writing){writing=false;return;}',
    "if(writing){writing=false;return;}if(navigationType==='traverse')return;");
  if (seed === 'kept') source = once(source, 'visitState:structuredClone(values)', 'visitState:values.map(()=>0)');
  if (seed === 'memory') source = once(source, /requests\.delete\(key\);\s*if\(!request&&pending\)/, 'if(!request&&pending)');
  source = once(source, 'function routeGates(){',
    "globalThis.requestsRemembered=()=>typeof requests==='undefined'?Number(typeof pending!=='undefined'&&!!pending):requests.size;function routeGates(){");
  source = once(source, /function routeCommit\((?:visit)?\)\{publishing\+\+;try\{if\(publishing>1\)return;/,
    '$&globalThis.countPublication();');
  return once(source, 'function turn(body){', 'function turn(body){globalThis.countTurn();');
}

const A = (id, returns) => ['action', id, returns];
const receipt = (index = 0, mode) => ['receipt', index, mode];
const reject = (index = 0) => ['reject', index];
const person = n => ['person', n];
const prefix = [A('push-a'), A('push-b')];
const row = (name, fixture, events) => ({name, fixture, events});
const named = [
  row('cache-earlier-listener-edit', 'scalar', [...prefix, ['pageshow','go-a'], A('edit7'), receipt()]),
  row('saved-push', 'saved', [A('push-a'), A('save'), A('push-b'), A('saved-push'), receipt()]),
  row('saved-replace', 'saved', [A('push-a'), A('save'), A('push-b'), A('saved-replace'), receipt()]),
  row('whole-router', 'tabs', [A('push-a'), A('save'), A('push-b'), A('saved'), receipt(), person(1)]),
  row('swallowed-then-toolbar', 'tabs', [...prefix, A('back'), receipt(0,'swallowed'), A('push-x'), A('push-y'), A('back'), receipt(), person(-1)]),
  row('neither-then-toolbar', 'tabs', [...prefix, A('back'), ['silent',0], A('push-x'), A('push-y'), A('back'), receipt(), person(-2)]),
  row('folded-then-refused', 'tabs', [...prefix, A('back'), A('back'), reject(), receipt()]),
  row('absent-then-push', 'tabs', [...prefix, A('back','absent'), A('push-x'), receipt()]),
  row('absent-then-fold', 'tabs', [...prefix, A('back','absent'), A('back'), receipt(), receipt()]),
  row('throw', 'tabs', [...prefix, A('back','throw')]),
  row('push-release-late-receipt', 'tabs', [...prefix, A('back'), A('push-x'), receipt()]),
  row('replace-release-late-receipt', 'tabs', [...prefix, A('back'), A('replace-x'), receipt()]),
  row('late-rejection', 'tabs', [...prefix, A('back'), receipt(0,'hold-result'),
    A('push-x'), A('push-y'), A('back'), ['reject-delivered'], receipt()]),
  row('toolbar-before-authored-rejection', 'tabs', [...prefix, A('back'), A('back'), person(-1), reject()]),
  row('same-key', 'tabs', [...prefix, A('back'), A('push-x'), A('back'), A('back'), receipt(), receipt(1), receipt()]),
  row('superseded-edit-reload', 'scalar', [...prefix, A('go-a'), A('push-x'), A('edit7'), receipt(), ['reload']]),
  row('kept-edit-departing-entry', 'scalar', [...prefix, A('go-a'), A('edit7'), receipt()]),
  row('toolbar-control', 'tabs', [...prefix, person(-1), person(1)]),
  row('authored-receipt-control', 'tabs', [...prefix, A('back'), receipt()]),
  row('immediate-receipt', 'tabs', [...prefix, A('back','now')]),
  row('edit-control', 'scalar', [...prefix, A('edit7')]),
];

function generated(seed) {
  const draw = random(seed), pick = list => list[draw() % list.length];
  const fixture = pick(['scalar','tabs','saved']);
  const actions = fixture === 'saved' ? [...pushes, ...saved.filter(a=>a.id!=='saved')]
    : [...shared, ...(fixture === 'tabs' ? ['back','back','home','other'].map(id=>({id})) : [])];
  const length = 1 + draw() % 10;
  const events = Array.from({length}, (_, i) => {
    const id = pick(actions).id;
    const index = draw() % 3;
    return pick([A(id), A(id), A(id), A(id, 'now'), A(id, 'throw'), A(id, 'absent'),
      receipt(), receipt(index,'swallowed'), receipt(0,'hold-result'), reject(index), ['silent',index],
      ['reject-delivered'], person(-1), person(1), A('edit'+(i+1)), ['pageshow'], ['pageshow',id]]);
  });
  // Repeatable starting history leaves up to eight generated steps for delayed deliveries.
  return row('seed-' + seed, fixture, [...prefix.slice(0, Math.max(0, length - 8)), ...events.slice(0, 8)]);
}

const forward = state => state.entries.slice(state.at+1).map(e=>e.url);
const unique = xs => [...new Set(xs)];
async function walk(make, events) {
  const page = make();
  await page.browser(['cold','/']);
  const frames = [page.details()], failures = {};
  const fail = (id, i) => { failures[id] ??= i; };
  const edits = new Map();
  let offered = 0, accepted = 0;
  for (const [i, event] of events.entries()) {
    const before = frames.at(-1);
    await page.browser(event);
    const after = page.details();
    frames.push(after);
    if (event[0] === 'action' || event[0] === 'pageshow' && event[1]) {
      offered++;
      if (after.publications > before.publications) accepted++;
    }
    if (event[0] === 'receipt' && event[2] !== 'swallowed'
        && before.owed[event[1]] && after.turns !== before.turns) fail('agreement', i);
    if (event[0] === 'person' && before.entries[before.at+event[1]]) {
      const destination = before.entries[before.at+event[1]];
      if (after.turns !== before.turns+1 || after.top !== destination.url) fail('person', i);
    }
    if (event[0] === 'action' && event[1].startsWith('edit') && after.entries.some(e=>e.value !== undefined))
      edits.set(after.value, {url: before.top, visit: before.visit});
    for (const [, url, visit, value] of after.entryWrites.slice(before.entryWrites.length)) {
      const edit = edits.get(value);
      if (edit && (edit.url !== url || edit.visit !== visit)) fail('kept', i);
    }
    if (after.owed.length === 0) {
      const entry = after.entries[after.at];
      if (after.top !== entry.url || after.top !== entry.top?.[2] || after.visit !== entry.top?.[0])
        fail('agreement', i);
      if (after.remembered) fail('memory', i);
      if (edits.has(after.value) && after.top === entry.url && entry.top?.[0] === after.visit && entry.value !== after.value)
        fail('kept', i);
    }
  }
  return {failures, frames, offered, accepted};
}

function compareForward(actual, control, events) {
  // Compare a settled authored move from the same browser history. A pending native move may
  // have restored Forward by the next event without any history entry being added or removed.
  for (const [i, event] of events.entries()) {
    if (event[0] !== 'action') continue;
    const a = actual.frames[i], b = control.frames[i];
    if (a.at !== b.at || JSON.stringify(a.entries.map(e=>e.url)) !== JSON.stringify(b.entries.map(e=>e.url))) continue;
    let j = i + 1;
    while (j < events.length && ['receipt','reject','silent','reject-delivered'].includes(events[j][0])) j++;
    const after = actual.frames[j], before = control.frames[j];
    if (after.owed.length || before.owed.length || after.top !== before.top) continue;
    if (forward(before).some((url, n, list) =>
      forward(after).filter(u=>u===url).length < list.slice(0,n+1).filter(u=>u===url).length))
      actual.failures.forward ??= j - 1;
  }
}

export async function delivery(make) {
  const started = performance.now();
  const length = Number(process.env.EXACT_ROUTE_MODEL_LENGTH ?? 2);
  const count = Number(process.env.EXACT_ROUTE_DELIVERY_COUNT ?? (length >= 3 ? 2000 : 24));
  assert.ok(Number.isInteger(count) && count >= 24);
  const results = {};
  const rows = [];
  const groups = new Map();
  const fixtures = new Map();
  const baseline = ['previous', 'current'];
  const observed = [];
  const profiles = ['development','release'];
  function factory(id, profile, version, seed = '') {
    const key = JSON.stringify([id, profile, version, seed]);
    if (!fixtures.has(key)) fixtures.set(key, () => make(id, profile, version + seed,
      source => instrument(source, id, profile, version === 'previous', seed)));
    return fixtures.get(key);
  }
  const cases = [...named, ...Array.from({length: count}, (_, seed) => generated(seed))];
  for (const profile of profiles) {
    for (const version of baseline) results[version+'/'+profile] = {walks:0, failing:0, offered:0, accepted:0, invariants:{}};
    for (const {name, fixture, events} of cases) {
      assert.ok(events.length <= 10);
      const control = await walk(factory(fixture, profile, 'previous'), events);
      const current = await walk(factory(fixture, profile, 'current'), events);
      compareForward(current, control, events);
      if (name === 'saved-push' || name === 'saved-replace') {
        assert.deepEqual(forward(current.frames.at(-1)), ['/b'], name + ' keeps the original Forward entry');
      }
      if (!name.startsWith('seed-')) rows.push({profile, name,
        previous:Object.keys(control.failures).sort(), current:Object.keys(current.failures).sort(),
        end:[control,current].map(run => {
          const state = run.frames.at(-1);
          return [state.top,state.entries[state.at].url,state.value,state.remembered,forward(state)];
        })});
      for (const law of Object.keys(current.failures)) observed.push([profile, name, law]);
      for (const [version, run] of [['previous',control], ['current',current]]) {
        const key = version+'/'+profile, result = results[key];
        const laws = Object.entries(run.failures);
        result.walks++;
        result.offered += run.offered;
        result.accepted += run.accepted;
        if (laws.length) result.failing++;
        for (const [law, at] of laws) {
          const witness = events.slice(0, at+1);
          result.invariants[law] ??= {count:0, witness};
          result.invariants[law].count++;
          if (witness.length < result.invariants[law].witness.length) result.invariants[law].witness = witness;
          const fingerprint = JSON.stringify([key, fixture, law]);
          const group = groups.get(fingerprint) ?? {count:0, witness};
          group.count++;
          if (witness.length < group.witness.length) group.witness = witness;
          groups.set(fingerprint, group);
        }
      }
    }
    for (const [name, seed, laws] of [
      ['toolbar-control', 'toolbar', {person:2, agreement:2}],
      ['edit-control', 'kept', {kept:2}],
      ['authored-receipt-control', 'memory', {memory:3}],
    ]) {
      const {fixture,events} = named.find(row=>row.name===name);
      const control = await walk(factory(fixture,profile,'current'),events);
      assert.deepEqual(control.failures, {}, name + ' accepts without the seed');
      const seeded = await walk(factory(fixture,profile,'current',seed),events);
      assert.deepEqual(seeded.failures, laws, name + ' refuses the seed on its own invariant');
    }
  }
  for (const [name, result] of Object.entries(results)) {
    assert.equal(result.walks, count + named.length, name + ' visits every delivery walk');
    assert.ok(result.accepted >= count && result.accepted >= 0.9 * result.offered,
      `${name} accepts ${result.accepted} of ${result.offered} authored requests and edits`);
  }
  const unexpected = observed.filter(([profile, name, law]) => !awaited[profile+'/'+name]?.includes(law));
  console.info('ROUTE_DELIVERY ' + JSON.stringify({results, rows,
    groups:[...groups], unexpected, seeds:6, ms:Math.round(performance.now()-started)}));
  const unexpectedWalks = unexpected.map(([profile, name, law]) => {
    const {fixture, events} = cases.find(row => row.name === name);
    return {profile, name, law, fixture, events};
  });
  assert.deepEqual(unexpectedWalks, [], 'every new delivery failure');
}
