import assert from 'node:assert/strict';
import {writeFileSync} from 'node:fs';
import {join} from 'node:path';
import {action, reload, toolbar} from './delivery-orders-schedules.mjs';

const path = url => url?.split('#')[0];
const end = reading => reading.trace.at(-1);
export const observedEntry = ({key, url, top}) => ({key, url, visit:top?.[0]});
export const entryIdentity = ({key, url, visit}) => JSON.stringify([key, visit, url]);
const entryLabel = ({key, url, visit}) => `${url} (${key}, visit ${visit ?? 'unrecorded'})`;

function describe({event, outcome, admitted}) {
  const [kind, arg, mode] = event;
  if (kind === 'action') {
    const verb = arg.startsWith('edit') ? 'edit' : arg === 'other' || arg === 'home' ? 'tab' : arg.split('-')[0];
    return verb + (admitted ? '' : ' refused');
  }
  if (kind === 'toolbar') return (arg < 0 ? 'Back' : 'Forward') +
    (Math.abs(arg) > 1 ? ' jump' : '') + (outcome === 'delivered' ? '' : ' unavailable');
  if (kind === 'arrival') return ['arrival ' + arg, mode === 'entry' ? '' : mode,
    outcome === 'delivered' ? '' : outcome].filter(Boolean).join(' ');
  if (kind === 'reject-phase') return mode[0] + ' rejects' + (outcome === 'delivered' ? '' : ' (no submission)');
  if (kind === 'link') return 'fragment link' + (admitted ? '' : ' refused');
  if (kind === 'refuse-traversal') return 'submission ' + arg;
  return kind;
}

function shape({first, trace, walk}) {
  const steps = trace.slice(0, first.cut).filter(step => step.outcome !== 'no toolbar destination').map(describe);
  while (steps[0] === 'push') steps.shift();
  const condensed = steps.filter((step, i) => step !== 'push' || steps[i - 1] !== 'push')
    .map(step => step === 'quiet' ? 'settlement read' : step);
  if (first.cut === first.at) condensed.push('before ' + walk.events[first.at][0]);
  return [walk.fixture, first.id, first.why.replace(/: \/.*/, ''), condensed.join(' → ')]
    .join(' · ');
}

function missing(first, state, branched) {
  const present = new Set(state.entries.map(entry => entryIdentity(observedEntry(entry))));
  const discarded = new Set(branched.map(entryIdentity));
  const lost = first.seenEntries.filter(entry => !present.has(entryIdentity(entry)) && !discarded.has(entryIdentity(entry)));
  const visits = [];
  for (const [visit, url] of first.visits) {
    if (!state.entries.some(entry => entry.url === url && entry.top?.[0] === visit) &&
        !(path(url) === state.top && visit === state.visit && state.entries[state.at].url === url) &&
        ![...lost, ...branched].some(entry => entry.visit === visit && entry.url === url))
      visits.push({visit, url});
  }
  const edits = first.kept.filter(([visit, {url, value}]) =>
    !(state.visit === visit && state.top === url && state.value === value) &&
    !state.entries.some(entry => entry.top?.[0] === visit && path(entry.url) === url && entry.value === value));
  return {entries:lost, visits, edits:edits.map(([, {url, value}]) => url + '=' + value).sort()};
}

export function readingSeed() {
  const a = {key:'k1', visit:1, url:'/b'}, b = {key:'k2', visit:2, url:'/b'};
  const forward = {key:'k3', visit:3, url:'/b'};
  const first = {seenEntries:[a, b, forward], visits:[[1,'/b'], [2,'/b'], [3,'/b']], kept:[]};
  const state = {entries:[{key:'k1', top:[4], url:'/b'}], visit:4, top:'/b', at:0};
  const loss = missing(first, state, [forward]);
  assert.deepEqual(loss, {entries:[a, b], visits:[], edits:[]}, 'two lost /b visits survive a distinct /b branch and a reused key');
}

async function follow(reading, open) {
  const {first, walk} = reading;
  const prefix = walk.events.slice(0, first.cut), results = [];
  for (const [move, event] of [
    ['Toolbar Back', toolbar(-1)],
    ['Toolbar Forward', toolbar(1)],
    ['Reload', reload],
    ['App push', action(first.state.view[1] === '/z' ? 'push-r' : 'push-z')],
  ]) {
    const page = await open(reading, prefix);
    const before = page.details(), address = before.entries[before.at].url;
    const context = 'reopened first failing prefix of ' + reading.id;
    assert.deepEqual([address, before.visit, before.top, before.value, before.owed],
      [first.state.address, ...first.state.view, first.state.value, first.state.owed], context);
    const outcome = await page.order(event);
    let state;
    try { state = page.details(); }
    catch (cause) { throw Error(move + ' after ' + reading.id + ' at ' + address, {cause}); }
    const entry = state.entries[state.at];
    const acceptedPush = outcome === 'delivered' && event[0] === 'action' && state.top === '/' + event[1].slice(5);
    const branched = acceptedPush && state.at > before.at && state.entries[before.at].key === before.entries[before.at].key
      ? before.entries.slice(before.at + 1).filter(old => !state.entries.some(entry => entry.key === old.key)).map(observedEntry) : [];
    const lost = missing(first, state, branched);
    const badRecords = state.entries.filter(entry => entry.top && path(entry.url) !== entry.top[2]).map(entry => entry.url);
    results.push({move, outcome, address:entry.url, view:state.top ?? 'no view', refusal:state.refusal,
      agrees:path(entry.url) === state.top, badRecords,
      lost:[...lost.entries.map(entryLabel), ...lost.visits.map(({url, visit}) => `${url} (visit ${visit})`)].sort(),
      edits:lost.edits, branched:branched.map(entryLabel)});
  }
  if (results.some(move => move.edits.length || move.lost.length)) return {results, status:'lasting'};
  const possible = results.filter(move => move.outcome === 'delivered');
  return {results, status:possible.every(move => move.agrees && !move.badRecords.length) ? 'healed by the next move' : 'visible until the next move'};
}

export async function writeReadings(directory, readings, open) {
  const groups = new Map();
  const named = [
    '| Profile | Walk | First violation | Settled address and view | Entries in order | Count | Focus |',
    '|---|---|---|---|---|---|---|',
  ];
  for (const reading of readings) {
    const {profile, id, first} = reading;
    if (id.startsWith('named/')) {
      const {address, view, entries, value, focus} = end(reading);
      named.push(`| ${profile} | ${id.slice(6)} | ${reading.actual ?? 'PASS'} | \`${address}\` · \`${view[1]}\` | ${entries.map(entry => '\`' + entry[1] + '\`').join(' ')} | ${value} | ${focus ?? 'none'} |`);
    }
    if (!first) continue;
    const prefix = shape(reading), recovery = await follow(reading, open);
    const effects = recovery.results.map(move => [move.outcome, move.agrees, move.refusal?.reason, move.badRecords.length > 0,
      move.lost.length, move.edits.length]);
    const key = JSON.stringify([prefix, effects]);
    if (!groups.has(key)) groups.set(key, {prefix, reading, recovery, count:{development:0, release:0}});
    groups.get(key).count[profile]++;
  }
  writeFileSync(join(directory, 'main-named.md'), named.join('\n') + '\n');

  const lines = [
    '# What the next move does after a failing walk',
    '',
    'Each group uses the shortest failing prefix, keeping the order of accepted input and browser signals. Initial pushes are setup. Repeated pushes and clock ages with the same placement share a group. An unavailable toolbar offer delivers no signal. A prefix splits when the moves give different agreement, loss or availability. Counts list development and release separately. Each move starts over at that walk’s first violation. A toolbar move whose destination is absent leaves the state in place. A fragment remains in the address and is outside the router view.',
    '',
    'Unavailable entries are previously displayed history entries or accepted visits without a reachable entry. A subsequent push can intentionally discard Forward history. An edit is available while either the live visit or a matching entry keeps its accepted value. These are observations at the end of each move in the carrier.',
    '',
  ];
  const sorted = [...groups.values()].sort((a, b) => b.count.development - a.count.development);
  for (const {prefix, reading, count, recovery} of sorted) {
    const {first, trace} = reading;
    const {results, status} = recovery;
    lines.push(`### ${prefix} — ${status}`, '',
      `${count.development} development and ${count.release} release. Representative \`${reading.id}\` (${reading.actual}).`, '',
      '| Event | Address | View |', '|---|---|---|', '| cold | `/` | `/` |');
    for (const {event, outcome, address, view} of trace.slice(0, first.cut))
      lines.push(`| ${JSON.stringify(event)}${outcome === 'delivered' ? '' : ' (' + outcome + ')'} | \`${address}\` | \`${view[1]}\` |`);
    lines.push('', '| Next move | Address | View | Agree | Mismatched records | Unavailable entries | Lost edits |',
      '|---|---|---|---|---|---|---|');
    for (const result of results) {
      const {move, outcome, address, view, refusal, agrees, badRecords, lost, edits, branched} = result;
      const observation = refusal ? refusal.reason + ' (' + refusal.detail + ')' : outcome;
      const label = observation === 'delivered' ? move : move + ' (' + observation + ')';
      const entries = [lost.join(', '), branched.length ? 'branches from ' + branched.join(', ') : ''].filter(Boolean).join('. ');
      lines.push(`| ${label} | \`${address}\` | \`${view}\` | ${agrees ? 'yes' : 'no'} | ${badRecords.join(', ') || 'none'} | ${entries || 'none'} | ${edits.join(', ') || 'none'} |`);
    }
    lines.push('');
  }
  writeFileSync(join(directory, 'main-failures.md'), lines.join('\n'));
  console.info('ROUTE_ORDER_READINGS ' + groups.size + ' groups');
}
