// The owner under its explorer (`owner-model.mjs`; INTERFACE.md, "The owner in the page"):
// the shipped text holds its laws in every interleaving to the bound below, and each seeded
// owner, the shipped text with one expression changed, is refused by the law that is its own.
//
// The bound. Each row is explored whole: every order of what is pending (a reply, a lock's
// grant, a channel message, a timer, a query's answer, a lease freed behind its worker's end)
// against `events` events or calls of any page (shown, hidden, focus, blur, pagehide, pageshow,
// freeze, resume, closed with no event; a relaxed and a strict commit, destroy(), end()),
// `faults` faults of a worker at any request (refused, failed, silent from there) and `late`
// timers that run ahead of a reply their page is owed. Every state reached is then let come to
// rest once, and the laws of rest asked of it. Beyond the rows, schedules are sampled.
//
// What is not modelled. The lock's grant and its callback are one step where the page runs, so
// the window in which a granted request can no longer be given up is not explored. A page has
// at most two channel messages waiting. A worker answers in the order it was posted. States
// are told apart by the platform's state and by what the explorer follows of the owner there:
// its request, its lock, its worker and what that was posted and answered, its timers, its
// words, the relaxed commit behind no strict one and the opens in a row with no answer. It
// cannot read the owner's variables: one that left no such trace would not tell states apart.
// Bounds are 5,000 ms of grace, 300 of closing, 120 of opening and 1,000 of silence, so a
// grant sends a `Busy` open three times. The store's rows, the bytes of a commit, the debt and
// a second store name are the worker's, and the browser unit's.
import { expect, test } from 'bun:test';
import { explore, load, sample } from './owner-model.mjs';

const text = await Bun.file(new URL('../owner.mjs', import.meta.url)).text();
const two = [{focused: true}, {}], three = [{focused: true}, {}, {}];
export const rows = [
  ['one page, 4 events', {pages: [{focused: true}], events: 4, late: 0}],
  ['one page, 3 events, a fault and a late reply', {pages: [{focused: true}], events: 3, faults: 1}],
  ['two pages, 2 events', {pages: two, events: 2, late: 0}],
  ['two pages, 1 event and a late reply', {pages: two, events: 1}],
  ['two pages, 1 event and a fault', {pages: two, events: 1, faults: 1, late: 0}],
  ['a hidden page and a focused one, 2 events', {pages: [{visible: false}, {focused: true}], events: 2, late: 0}],
  ['a page and a focused one made after it, 1 event', {pages: [{}, {focused: true}], events: 1, late: 0}],
  ['three pages, 1 event', {pages: three, events: 1, late: 0}],
  ['a memory store, 2 events', {pages: two, events: 2, late: 0, memory: ['A0']}],
  ['a memory store, 1 event and a fault', {pages: two, events: 1, faults: 1, late: 0, memory: ['A0']}],
  ['one page with a memory store, 2 events and a fault', {pages: [{focused: true}], events: 2, faults: 1, late: 0, memory: ['A0']}],
  ['opens that take 2,500 ms, 1 event', {pages: two, events: 1, slow: 2500}],
  ['a start that throws, 1 event', {pages: two, events: 1, late: 0, throws: 'start'}],
  ['one page whose change throws, 2 events', {pages: [{focused: true}], events: 2, late: 0, throws: 'change'}],
];
// Wider rows, each to `states` states at the most, for the hourly leg (`browser.test.mjs`).
export const wide = [
  ['two pages, 3 events', {pages: two, events: 3, late: 0}],
  ['two pages, 2 events and a late reply', {pages: two, events: 2}],
  ['two pages, 2 events and a fault', {pages: two, events: 2, faults: 1, late: 0}],
  ['three pages, 2 events', {pages: three, events: 2, late: 0}],
  ['three pages with no focus, 2 events', {pages: [{}, {}, {}], events: 2, late: 0}],
  ['a memory store, 2 events and a fault', {pages: two, events: 2, faults: 1, late: 0, memory: ['A0']}],
  ['two pages, 4 events', {pages: two, events: 4, late: 0}],
  ['two pages, 2 events, a fault and a late reply', {pages: two, events: 2, faults: 1}],
  ['a start that throws, 2 events', {pages: two, events: 2, late: 0, throws: 'start'}],
  ['opens that take 2,500 ms, 2 events', {pages: two, events: 2, slow: 2500}],
  ['a page and a focused one made after it, 2 events', {pages: [{}, {focused: true}], events: 2, late: 0}],
  ['a change that throws, 1 event', {pages: two, events: 1, late: 0, throws: 'change'}],
];
export const told = found => [...found.values()].sort((a, b) => a.keys.length - b.keys.length).map(({text, keys}) => `${text}\n    after: ${keys.join(' ')}`).join('\n');

// A seed: its title, the text it changes and what replaces it, the row that refuses it and
// the words of the law that is its own.
const row = title => rows.find(each => each[0] === title)[1];
export const seeds = [
  ['an owner that keeps the store when asked', 'document.hasFocus() || yields() :', 'undefined :', row('two pages, 2 events'), 'the store follows the focus: a page that is visible and focused came to rest without the store'],
  ['an owner that never asks again after a loss', '.then(due => due && ask())', '', row('two pages, 1 event and a fault'), 'the store follows the focus: a page that is visible and focused came to rest without the store'],
  ['an owner that keeps its lock at a freeze', '[document, \'freeze\', leave], ', '', row('one page, 4 events'), 'the lock follows the worker: a page that is frozen holds the lock'],
  ['an owner that says a loss is flushed when it is not', '...(loose && {unflushed: true})', '', row('one page, 4 events'), 'a page is told the truth: a loss said nothing of a relaxed commit'],
  ['a yield with no barrier', 'barrier().then(took => took && post({op: \'close\'}))', 'post({op: \'close\'})', row('one page, 4 events'), 'a yield is its barrier: a close was posted over a relaxed commit'],
  ['an owner whose own strict commit covers nothing', 'return op === \'commit\' && fields.strict ? covers(reply) : reply;', 'return reply;', row('one page, 4 events'), 'a page is told the truth: a loss said unflushed where every relaxed commit was behind an acknowledged strict one'],
  ['an owner that leaves its waits armed at a loss', 'stop();\n    wake();', 'stop();', row('one page, 4 events'), 'the lock follows the worker: a page that is cached holds a timer'],
  ['an owner that keeps the mark of a memory store past its loss', 'memory = false;\n    loose = 0;', 'loose = 0;', row('one page with a memory store, 2 events and a fault'), 'the lock follows the worker: a page that is'],
  ['an owner that does not double its bound on an open', 'const doubled = ms => ms * 2 ** Math.min(failures, 6);', 'const doubled = ms => ms;', row('opens that take 2,500 ms, 1 event'), 'the store follows the focus: the pages did not come to rest'],
  ['an owner granted without the focus that says nothing', 'say();\n    if (!visible()) hide();', 'if (!visible()) hide();', row('two pages, 2 events'), 'the store follows the focus: a page'],
  ['an owner that leaves a grant that threw as it stood', 'granted().catch(error => fail(`the grant threw: ${error}`));', 'granted().catch(() => {});', row('a start that throws, 1 event'), 'the lock follows the worker: a page holds the lock with no live worker'],
  ['an owner that releases its lock at every grant', 'if ((memory = reply.value.storage === \'memory\')) release();', 'memory = reply.value.storage === \'memory\', release();', row('one page, 4 events'), 'one owner: a live worker holds the lease and its page does not hold the lock'],
  ['an owner that answers a reply owed at its worker\'s end', 'resolve({unknown: true});', 'resolve({ok: false, refusal: {kind: \'Closed\'}});', row('one page, 4 events'), 'a page is told the truth: a reply owed at a worker\'s end was not told as unknown'],
  ['an owner that leaves a reply owed at its worker\'s end', 'for (const resolve of [...pending.values()]) resolve({unknown: true});', '', row('one page, 4 events'), 'nothing hangs: a reply owed at a worker\'s end was not answered'],
  ['an owner that asks as it ends', 'if (!visible() || over) return;', 'if (!visible()) return;', row('two pages, 2 events'), 'an ended owner asks for nothing: an owner that was ending or ended'],
  ['an owner that posts one open more than its bound', '(await sleep(50), worker === mine && performance.now() < until)', 'performance.now() < until && (await sleep(50), worker === mine)', row('two pages, 2 events'), 'an open is sent again within its bound: a grant posted 4 opens'],
  ['an owner that sends its destroy to a worker whose close was refused', '?.ok && state === \'destroying\') (stop(), begin());', '&& state === \'destroying\') (stop(), begin());', row('one page, 3 events, a fault and a late reply'), 'destroy: a destroy was posted to a worker that holds the store open'],
];
export function seeded(index) {
  const [title, from, to] = seeds[index], found = text.split(from).length - 1;
  if (found !== 1) throw Error(`the seed "${title}" changes a text the owner holds ${found} times: ${from}`);
  return text.replace(from, () => to);
}

test('the owner holds its laws in every interleaving to the bound', async () => {
  const make = load(text), began = performance.now(), sum = {states: 0, interleavings: 0}, marks = new Map();
  for (const [title, scenario] of rows) {
    const result = await explore(make, scenario);
    if (result.found.size) throw Error(`${title}:\n${told(result.found)}`);
    if (!result.whole || result.cut) throw Error(`${title} was not explored whole: ${result.cut} states were cut at the depth`);
    sum.states += result.states;
    sum.interleavings += result.runs;
    for (const [mark, count] of result.marks) marks.set(mark, (marks.get(mark) ?? 0) + count);
  }
  console.log(`store owner explorer ${JSON.stringify({...sum, ms: Math.round(performance.now() - began), reached: Object.fromEntries(marks)})}`);
  // The explorer reached what its laws are about, in at least this many states each.
  for (const mark of ['a grant', 'a handover', 'a memory grant', 'a plain loss', 'a loss that says unflushed', 'a grant refused as Busy', 'a grant refused as HostFailure',
    'a grant refused as UnsupportedFormat', 'a call answered', 'a call refused as NotOwner', 'a reply that is unknown', 'an end', 'a destroy answered ok', 'a destroy answered as unknown', 'a destroy answered Busy']) {
    if (!(marks.get(mark) >= 20)) throw Error(`the explorer reached ${mark} in ${marks.get(mark) ?? 0} states, under its floor of 20`);
  }
  expect(sum.states).toBeGreaterThan(15000);
}, 120000);

test('schedules sampled beyond the bound hold the laws', async () => {
  const seed = Number(process.env.EXACT_STORE_OWNER_SEED ?? 20261122), make = load(text);
  const result = await sample(make, {pages: three, events: 8, faults: 2, late: 2}, {seed, walks: 3000});
  console.log(`store owner sample ${JSON.stringify({seed, walks: result.walks, steps: result.taken})}`);
  if (result.found.size) throw Error(`seed ${seed}:\n${told(result.found)}`);
  expect(result.taken).toBeGreaterThan(20 * result.walks);
}, 120000);

test('seeded owners are refused, each by the law that is its own', async () => {
  const refused = {}, faults = [];
  for (const [index, [title, , , scenario, words]] of seeds.entries()) {
    const {found, states} = await explore(load(seeded(index)), scenario, {until: law => law.startsWith(words)});
    const laws = [...found.values()].map(each => each.text);
    if (!laws.some(law => law.startsWith(words))) faults.push(`${title} was ${laws.length ? `refused only as:\n${told(found)}` : `not refused in ${states} states`}`);
    refused[title] = states;
  }
  if (faults.length) throw Error(faults.join('\n'));
  console.log(`store owner seeds ${JSON.stringify(refused)}`);
  // A text the explorer cannot bind, or a seed whose text is absent, is refused by name.
  expect(() => load(text.replace('export function owner(', 'function owner('))).toThrow('holds "export function owner(" 0 times');
  expect(() => load(`${text}\n${text}`)).toThrow('2 times');
}, 120000);
