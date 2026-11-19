import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import {random} from '../../support/differential.mjs';

export const evidence = new Map(readFileSync(new URL('./navigation-evidence.jsonl', import.meta.url), 'utf8')
  .trim().split('\n').map(line => JSON.parse(line)).filter(row => row.case)
  .map(row => [row.engine + '/' + row.case, row.events]));

const A = (id, returns) => ['action', id, returns];
const receipt = (index = 0, mode) => ['receipt', index, mode];
const reject = (index = 0) => ['reject', index];
const replay = (caseId, offset) => ['browser-replay', caseId, offset];
const person = (n, caseId) => ['person', n, caseId];
const prefix = [A('push-a'), A('push-b')];
const single = replay('chromium/single');
const row = (name, fixture, events, required = false) => ({name, fixture, events, required});
const back = A('back'), pushX = A('push-x'), replaceX = A('replace-x');
const overlapping = [...prefix, pushX, back, replaceX, back];
const repeated = [...prefix, A('save'), pushX, back, replaceX, back, A('saved-push'), back];

export const browserNamed = [
  row('saved-push', 'saved', [A('push-a'), A('save'), A('push-b'), A('saved-push'), single]),
  row('saved-replace', 'saved', [A('push-a'), A('save'), A('push-b'), A('saved-replace'), single]),
  row('whole-router', 'tabs', [A('push-a'), A('save'), A('push-b'), A('saved'), single, person(1, 'chromium/toolbar-forward')]),
  row('push-release-late-receipt', 'tabs', [...prefix, back, pushX, replay('chromium/push')], true),
  row('push-without-observed-settlement', 'tabs', [...prefix, back, pushX, replay('firefox/push')], true),
  row('replace-release-late-receipt', 'tabs', [...prefix, back, replaceX, replay('firefox/replace')], true),
  row('fragment-before-receipt', 'tabs', [...prefix, back, ['fragment', 'chromium/fragment'], replay('chromium/fragment')], true),
  row('superseded-edit-reload', 'scalar', [...prefix, A('go-a'), pushX, A('edit7'), replay('chromium/push'), ['reload', 'chromium/reload']]),
  row('kept-edit-departing-entry', 'scalar', [...prefix, A('go-a'), A('edit7'), single]),
  row('toolbar-control', 'tabs', [...prefix, person(-1, 'chromium/toolbar-back'), person(1, 'chromium/toolbar-forward')]),
  row('history-control', 'tabs', [...prefix, pushX, person(-1, 'firefox/history-back'), person(-2, 'firefox/history-go')]),
  row('authored-receipt-control', 'tabs', [...prefix, back, single], true),
  row('edit-control', 'scalar', [...prefix, A('edit7')]),
  row('cache-control', 'scalar', [...prefix, A('edit7'), ['cache', 'chromium/cache-return']]),
  row('toolbar-after-authored', 'tabs', [...prefix, back, replay('chromium/toolbar-back-queued', -1)], true),
  row('toolbar-before-authored-rejection', 'tabs', [...prefix, back, replay('firefox/toolbar-back-queued', -1)], true),
  row('toolbar-before-authored-receipt', 'tabs', [...prefix, A('go-home'), replay('webkit/toolbar-back-queued', 1)], true),
  row('same-key', 'tabs', [...prefix, back, pushX, back, replay('chromium/two-same')], true),
  ...['chromium', 'firefox', 'webkit'].flatMap(engine => [
    row(engine + '-distinct', 'tabs', [...overlapping, replay(engine + '/distinct')], true),
    row(engine + '-three-distinct', 'tabs', [...overlapping, replaceX, back, replay(engine + '/three-distinct')], true),
    row(engine + '-repeated', 'tabs', [...repeated, replay(engine + '/repeated')], true),
  ]),
];

const scriptNamed = [
  row('cache-earlier-listener-edit', 'scalar', [...prefix, ['pageshow','go-a'], A('edit7'), receipt()]),
  row('swallowed-then-toolbar', 'tabs', [...prefix, back, receipt(0,'swallowed'), pushX, A('push-y'), back, receipt(), person(-1)]),
  row('neither-then-toolbar', 'tabs', [...prefix, back, ['silent',0], pushX, A('push-y'), back, receipt(), person(-2)]),
  row('folded-then-refused', 'tabs', [...prefix, back, back, reject(), receipt()]),
  row('absent-then-push', 'tabs', [...prefix, A('back','absent'), pushX, receipt()]),
  row('absent-then-fold', 'tabs', [...prefix, A('back','absent'), back, receipt(), receipt()]),
  row('throw', 'tabs', [...prefix, A('back','throw')]),
  row('late-rejection', 'tabs', [...prefix, back, receipt(0,'hold-result'),
    pushX, A('push-y'), back, ['reject-delivered'], receipt()]),
  row('immediate-receipt', 'tabs', [...prefix, A('back','now')]),
  row('repeated-canceled-by-listener', 'tabs', [...repeated, replay('chromium/repeated-canceled')]),
];

const caseId = ([kind, a, b]) => kind === 'person' ? b
  : ['browser-replay','fragment','reload','cache'].includes(kind) ? a : undefined;

export function sources(walk) {
  const ids = [...new Set(walk.events.map(caseId).filter(Boolean))];
  for (const id of ids) assert.ok(evidence.has(id), walk.name + ' cites a measured browser trace ' + id);
  return ids;
}

export function browserGenerated(seed) {
  const draw = random(seed * 31 + 1172007);
  const template = browserNamed[draw() % browserNamed.length];
  const events = template.events.slice();
  if (events.length < 10) events.splice(draw() % events.length, 0, A('edit' + (1 + draw() % 10)));
  if (events.length < 10) events.push(A('edit' + (1 + draw() % 10)));
  return row('seed-' + seed, template.fixture, events, template.required);
}

function scriptGenerated(seed, authored) {
  const draw = random(seed), pick = list => list[draw() % list.length];
  const fixture = pick(['scalar','tabs','saved']);
  const actions = authored[fixture];
  const length = 1 + draw() % 10;
  const events = Array.from({length}, (_, i) => {
    const id = pick(actions);
    const index = draw() % 3;
    return pick([A(id), A(id), A(id), A(id, 'now'), A(id, 'throw'), A(id, 'absent'),
      receipt(), receipt(index,'swallowed'), receipt(0,'hold-result'), reject(index), ['silent',index],
      ['reject-delivered'], person(-1), person(1), A('edit'+(i+1)), ['pageshow'], ['pageshow',id]]);
  });
  return row('seed-' + seed, fixture, [...prefix.slice(0, Math.max(0, length - 8)), ...events.slice(0, 8)]);
}

export function scriptCases(count, authored) {
  const cases = [...scriptNamed];
  for (let seed = 0; cases.length < count + scriptNamed.length; seed++) {
    const item = scriptGenerated(seed, authored);
    if (item.events.some(([kind, arg, mode]) =>
      kind === 'action' && mode || kind === 'receipt' && mode ||
      kind === 'pageshow' && arg || ['silent','reject','reject-delivered'].includes(kind))) cases.push(item);
  }
  return cases;
}
