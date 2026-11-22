// The cases of the owner in the page (INTERFACE.md; LLP 1172.026.004.001 §1), driven from
// the test's process over two pages of one browser profile. `owner-page.mjs` is the page.
// A case throws what it refuses. `kinds` are the options each page's owner is started
// with: a seed is the sound owner under a platform, a worker or a bound that breaks one rule.
const sleep = ms => new Promise(resolve => setTimeout(resolve, ms));
const call = (page, method, ...args) => page.evaluate(([method, args]) => window.rig[method](...args), [method, args]);

// Seeds that are the sound owner with one expression changed: its title, the case that
// refuses it, the text and what replaces it, and the words of its own refusal. The check's
// server serves seed `n` as `/mutant/<n>.mjs`; `mutant` refuses a text not found exactly once.
export const mutants = [
  ['an owner whose close does not wait for its barrier', 'refusedBarrier', 'barrier().then(took => took && post({op: \'close\'}))', '(barrier(), post({op: \'close\'}))', 'its worker was posted open,commit,commit,commit,close'],
  ['an owner that tells a plain loss', 'burst', '...(loose && {unflushed: true})', '', 'its page was told a plain loss'],
  ['an owner that posts no barrier at the hide', 'hiddenBarrier', 'hidden = (barrier(), setTimeout(', 'hidden = (setTimeout(', 'a hidden owner posted no barrier'],
  ['an owner whose barrier covers what is posted behind it', 'hiddenBarrier', 'ok && loose < at && (loose = 0)', 'ok && (loose = 0)', 'hidden with its barrier behind and then frozen'],
  ['a grace that yields a page that can be seen', 'shownBeforeEvent', 'setTimeout(() => visible() || yields(), grace)', 'setTimeout(yields, grace)', 'yielded a store its page was looking at'],
  ['an owner that asks as it ends', 'endsInYield', 'if (!visible() || over) return;', 'if (!visible()) return;', 'an owner that was ending posted ask'],
  ['an owner that yields at its grant to a page that gave up', 'staleAsk', 'say();\n    if (!visible()) hide();', 'document.hasFocus() || yields();', 'yielded it to a page that had given up'],
  ['an owner granted without the focus that says nothing', 'staleAsk', 'say();\n    if (!visible()) hide();', 'if (!visible()) hide();', 'B kept the store from a focused page that had asked while B waited'],
  ['an owner that gives up a Busy grant', 'givenUp', 'reply.refusal.kind === \'Busy\' && ask()', 'false && ask()', 'A gave up a grant as Busy and did not ask again'],
  ['an owner that posts one open more than its bound', 'givenUp', '(await sleep(50), worker === mine && performance.now() < until)', 'performance.now() < until && (await sleep(50), worker === mine)', 'posted 5 opens, where its bound allows 4'],
  ['an owner that does not send a Busy open again', 'stops', 'while (reply.refusal?.kind === \'Busy\' && ', 'while (false && ', 'a worker whose end lagged'],
  ['an owner that asks again at once behind a worker that failed in its open', 'failedOpen', 'sleep(doubled(opening), true)', 'sleep(0, true)', 'A started another worker behind one that failed in its open'],
  ['an owner that does not ask again behind a worker that failed in its open', 'failedOpen', '.then(due => due && ask())', '', 'A did not ask again behind a worker that failed in its open'],
  ['an owner that does not double its wait behind a second failure', 'failedOpen', 'const doubled = ms => ms * 2 ** Math.min(failures, 6);', 'const doubled = ms => ms;', 'where the wait behind a second failure is doubled'],
  ['an owner whose destroy ends with its worker\'s failure', 'destroyFailed', '(state === \'destroying\' ? stop() : fail(', '(false ? stop() : fail(', 'was answered unknown over 1 workers'],
  ['an owner whose own strict commit covers nothing', 'covered', 'return op === \'commit\' && fields.strict ? covers(reply) : reply;', 'return reply;', 'behind its own acknowledged strict commit A was told'],
  ['an owner whose destroy says nothing of a relaxed batch', 'covered', 'state = \'destroying\';', 'state = \'destroying\', loose = 0;', 'a destroy over a relaxed batch told'],
  ['an owner that destroys a memory store by name', 'memory', 'if (memory) return finish(), {ok: true, value: null};', '', 'a memory store\'s destroy was answered ok behind'],
];
export function mutant(text, index) {
  const [title, , from, to] = mutants[index], found = text.split(from).length - 1;
  if (found !== 1) throw Error(`the seed "${title}" changes a text the owner holds ${found} times: ${from}`);
  return text.replace(from, () => to);
}

export function ownerSuite({context, origin, dev, tag, module = '/owner.mjs', wait = 5000, reasons = async () => () => null, fetched = () => 0}) {
  const path = `${dev ? '/dev' : ''}/worker.mjs`;
  let serial = 0;
  async function page(focused, auto) {
    const made = await context.newPage();
    await made.goto(`${origin}owner?${focused ? 'focused&' : ''}${auto ?? ''}`);
    await made.waitForFunction(() => window.rig);
    return made;
  }
  const start = (on, name, kind, more) => call(on, 'start', name, {module, path, ...more, ...kind});
  const granted = async (on, reason, ms = wait) => {
    if (await call(on, 'until', true, ms)) return;
    const {events, posted} = await call(on, 'log');
    throw Error(`${reason} (its owner said ${JSON.stringify(events.slice(-2))} and posted ${posted.slice(-4)})`);
  };
  const reads = async (on, keys, reason) => {
    const read = await call(on, 'has', keys), missing = keys.filter((_, at) => read.found[at] !== true);
    if (missing.length) throw Error(`${reason}: ${missing.length} of ${keys.length} rows, the first ${missing[0]} answered ${read.found[keys.indexOf(missing[0])]}`);
    return read.ms / keys.length;
  };
  const reached = async (on, op, reason) => {
    for (let tries = 0; (await call(on, 'log')).gate !== `${op} reached`; tries++) {
      if (tries === 300) throw Error(reason);
      await sleep(10);
    }
  };
  const lock = name => `exact-store:${name}`;
  // Waits, within the bound, until the page's log passes `test`, and returns that log.
  const settles = async (on, test, reason, ms = wait) => {
    for (const end = performance.now() + ms; ; await sleep(10)) {
      const log = await call(on, 'log');
      if (await test(log)) return log;
      if (performance.now() > end) throw Error(`${reason} (its owner said ${JSON.stringify(log.events.slice(-3))} and posted ${log.posted.slice(-4)})`);
    }
  };
  // Watches for `ms` and refuses the first log that passes `test`: what must not happen.
  const never = async (on, test, reason, ms = 400) => {
    for (const end = performance.now() + ms; performance.now() < end; await sleep(10)) {
      const log = await call(on, 'log');
      if (test(log)) throw Error(`${reason} (its owner said ${JSON.stringify(log.events.slice(-3))} and posted ${log.posted.slice(-4)})`);
    }
  };
  const said = log => log.events.map(event => event.refusal ?? event.owned).join();
  // A reply that may never come: the answer, or `none` at the bound.
  const answer = (asked, ms = wait) => Promise.race([asked.catch(error => `threw ${error.message}`), sleep(ms).then(() => 'none')]);
  const free = async (on, name, reason) => {
    for (const end = performance.now() + wait; ; await sleep(10)) {
      const locks = await call(on, 'locks', lock(name));
      if (!locks.held && !locks.pending) return;
      if (performance.now() > end) throw Error(`${reason}: the lock has ${JSON.stringify(locks)}`);
    }
  };
  // Each case has a fresh name and two fresh pages: A, which has the focus, and B, which is
  // visible and does not.
  async function pair(run, kinds = {}) {
    const name = `${dev ? 'dev-' : ''}${tag}-${++serial}`, a = await page(true), b = await page(false);
    try { return await run(name, a, b, kinds); }
    finally { await Promise.all([a, b].map(each => each.close().catch(() => {}))); }
  }

  // With no owner, the lease excludes: a second page's worker at the same epoch is `Busy`
  // and touched no file. Whether a second handle on file 0 was granted is recorded.
  async function exclusion(name, a, b) {
    const first = await call(a, 'bare', name, path, 1, true);
    if (first.answer !== 'ok') throw Error(`the first page's open was answered ${first.answer} ${first.reason ?? ''}`);
    const second = await call(b, 'bare', name, `${dev ? '/dev' : ''}/tests/seed-worker.mjs?seed=order`);
    if (second.answer === 'ok') return {secondHandle: true};
    const touched = second.order.filter(step => step.startsWith('file ') || (step.startsWith('handle ') && !step.startsWith('handle 0')));
    if (second.answer !== 'Busy' || !second.order.includes('handle 0 refused') || touched.length) {
      throw Error(`a second page's worker was answered ${second.answer} after ${second.order}`);
    }
    return {secondHandle: false, calls: second.order.length, storage: first.storage};
  }

  // The store follows the focus. A commits strict batches, relaxed ones behind them and a
  // relaxed batch whose reply the worker holds; B gains the focus and reads all of them.
  async function handover(name, a, b, kinds) {
    await start(a, name, kinds.a, {slow: true});
    await granted(a, 'A was not granted a store nobody held');
    const first = (await call(a, 'log')).events[0];
    const keys = [0, 6399, 30000, 36399];
    for (const [at, strict] of [[0, true], [10000, true], [20000, false]]) {
      for (let i = 0; i < (at ? 8 : 1); i++) {
        const answer = await call(a, 'put', at + i, at ? 1 : 6400, strict);
        if (answer !== 'ok') throw Error(`A's commit ${at + i} was answered ${answer}`);
        if (at) keys.push(at + i);
      }
    }
    await start(b, name, kinds.b);
    await sleep(100);
    if ((await call(b, 'log')).events.some(event => event.owned)) throw Error('B was granted the store while A had the focus');
    await call(a, 'post', 30000, 1, 6400, false);
    const held = (await call(a, 'sent'))[0].answer;
    await call(a, 'signal', 'blur');
    const asked = await call(b, 'signal', 'focus');
    await granted(b, 'B gained the focus and was not granted the store: A kept it when asked');
    const answered = (await call(a, 'sent'))[0].answer;
    if (held !== 'pending' || answered !== 'ok') throw Error(`the batch whose reply was to be held was ${held} when B asked and then ${answered}`);
    const read = await reads(b, keys, 'after the handover B does not read rows A was acknowledged');
    const [from, to] = [await call(a, 'log'), await call(b, 'log')];
    if (from.events.at(-1).owned) throw Error('A was not told it lost the store');
    if (from.events.at(-1).unflushed !== undefined) throw Error('A\'s barrier took and its page was told it did not');
    await call(b, 'end');
    const alone = await call(b, 'bare', name, path);
    return {made: first.made, storage: first.storage, release: from.ended[0] - asked, grant: to.at.open - from.ended[0],
      open: to.events[0].at - to.at.open, read, opens: to.posted.filter(op => op === 'open').length, alone: alone.ms};
  }

  // B is visible, with its request pending, before A is hidden: A yields unasked after its
  // grace, and hidden it keeps no request. A's last batch is relaxed: its worker reports the
  // bytes a handle closed with that no flush covered, which the barrier leaves at none.
  async function visibleFirst(name, a, b, kinds) {
    await start(a, name, kinds.a, {grace: 200, path: `${dev ? '/dev' : ''}/tests/flush-worker.mjs`});
    await granted(a, 'A was not granted a store nobody held');
    await call(a, 'put', 1);
    await call(a, 'put', 2, 1, false);
    await start(b, name, kinds.b);
    await sleep(100);
    const hidden = await call(a, 'signal', 'hide');
    await granted(b, 'a hidden owner kept the store past its grace');
    await reads(b, [1, 2], 'B does not read what a hidden owner was acknowledged');
    const {loose} = await call(a, 'log');
    if (loose) throw Error(`A's close left ${loose} bytes that no flush covered: a relaxed batch behind the last strict one is lost as by a crash`);
    const waiting = await call(b, 'locks', lock(name));
    if (waiting.held !== 1 || waiting.pending) throw Error(`with A hidden the lock has ${JSON.stringify(waiting)}`);
    return {after: (await call(b, 'log')).events[0].at - hidden};
  }

  // A is hidden, and shown again with the focus while its close is in flight: the yield
  // ends, B is granted, A asks again and B, which has no focus, gives the store back.
  async function shownAgain(name, a, b, kinds) {
    await start(a, name, kinds.a, {grace: 50, closing: 5000});
    await granted(a, 'A was not granted a store nobody held');
    await call(a, 'put', 1);
    await start(b, name, kinds.b);
    await sleep(50);
    await call(a, 'gate', 'close');
    await call(a, 'signal', 'hide');
    await reached(a, 'close', 'a hidden owner did not begin to yield');
    await call(a, 'signal', 'focus');
    await call(a, 'pass');
    if (!await call(b, 'until', false)) throw Error('B was not granted the store A yielded, or kept it when A asked with the focus');
    await granted(a, 'A, shown again with the focus, did not get the store back');
    await reads(a, [1], 'A does not read its own row after the store came back');
    const [mine, theirs, locks] = [await call(a, 'log'), await call(b, 'log'), await call(a, 'locks', lock(name))];
    const said = log => log.events.map(event => event.owned).join();
    if (said(mine) !== 'true,false,true' || said(theirs) !== 'true,false' || locks.held !== 1) {
      throw Error(`A said ${said(mine)}, B said ${said(theirs)} and the lock has ${JSON.stringify(locks)}`);
    }
    return said(mine);
  }

  // A page that let go asks again when it can be seen: on `resume` after a freeze, and on
  // `visibilitychange` after it yielded hidden, where it kept no request and no lock.
  async function seenAgain(name, a, b, kinds) {
    await start(a, name, kinds.a, {grace: 50});
    await granted(a, 'A was not granted a store nobody held');
    await call(a, 'put', 1);
    await call(a, 'signal', 'freeze');
    await call(a, 'signal', 'resume');
    await granted(a, 'A did not ask again on resume', 1500);
    await call(a, 'signal', 'hide');
    if (!await call(a, 'until', false)) throw Error('a hidden owner kept the store past its grace');
    await free(b, name, 'a hidden page that yielded kept its lock or a request');
    await call(a, 'signal', 'show');
    await granted(a, 'A did not ask again when it could be seen');
    await reads(a, [1], 'A does not read its row under its third grant');
    const said = (await call(a, 'log')).events.map(event => event.owned).join();
    if (said !== 'true,false,true,false,true') throw Error(`frozen, resumed, hidden and shown, A said ${said}`);
    return said;
  }

  // A's close waits behind a burst of queued batches: A ends its worker at the bound, the
  // replies still owed are unknown, and B reads every strict batch A was acknowledged. A
  // relaxed batch posted behind the burst is behind no strict commit that was acknowledged.
  async function burst(name, a, b, kinds) {
    await start(a, name, kinds.a, {closing: 60});
    await granted(a, 'A was not granted a store nobody held');
    const keys = [];
    for (let i = 0; i < 8; i++) keys.push(i), await call(a, 'put', i, 1, i < 7);
    await start(b, name, kinds.b);
    await call(a, 'post', 1000, 800, 100);
    await a.evaluate(() => void window.rig.put(90000, 1, false));
    await call(a, 'signal', 'blur');
    await call(b, 'signal', 'focus');
    await granted(b, 'B was not granted the store behind A\'s burst', 60000);
    const sent = await call(a, 'sent'), count = answer => sent.filter(entry => entry.answer === answer).length;
    if (!count('unknown') || count('ok') + count('unknown') !== sent.length) {
      throw Error(`A waited for its close behind the burst: of ${sent.length} batches ${count('ok')} were acknowledged and ${count('unknown')} unknown`);
    }
    for (const entry of sent) if (entry.answer === 'ok') keys.push(entry.first, entry.first + 99);
    await reads(b, keys, 'B does not read strict batches A was acknowledged before it ended its worker');
    const lost = (await call(a, 'log')).events.at(-1);
    if (lost.unflushed !== true) throw Error(`A's barrier was behind the burst when its worker was ended and its page was told a plain loss: ${JSON.stringify(lost)}`);
    return {acknowledged: count('ok'), unknown: count('unknown')};
  }

  // A yield whose barrier is refused: no close is posted behind it, the worker is ended, and
  // the page's one word of that loss says the barrier did not take. A page that posted no
  // relaxed batch is told a plain loss.
  async function refusedBarrier(name, a, b, kinds) {
    const told = {};
    for (const [refusal, relaxed] of [['Busy', true], ['Full', true], ['Busy', false]]) {
      const store = `${name}-${refusal}-${relaxed}`;
      await start(a, store, kinds.a, {barrier: refusal});
      await granted(a, 'A was not granted a store nobody held');
      await call(a, 'put', 1);
      if (relaxed) await call(a, 'put', 2, 1, false);
      await call(a, 'signal', 'focus');
      await start(b, store, kinds.b);
      await call(a, 'signal', 'blur');
      await call(b, 'signal', 'focus');
      await granted(b, 'B was not granted the store of an owner whose barrier was refused');
      const log = await call(a, 'log'), lost = log.events.filter(event => !event.owned);
      if (lost.length !== 1 || lost[0].unflushed !== (relaxed || undefined) || log.posted.includes('close') || log.ended.length !== 1) {
        throw Error(`A's barrier was refused as ${refusal} behind ${relaxed ? 'a relaxed batch' : 'strict batches alone'}: its page was told ${JSON.stringify(lost)}, its worker was posted ${log.posted} and ended ${log.ended.length} times`);
      }
      await reads(b, [1], 'B does not read the strict batch A was acknowledged');
      await call(b, 'signal', 'blur');
      await call(b, 'end');
      await call(a, 'end');
      told[`${refusal} ${relaxed ? 'relaxed' : 'strict'}`] = lost[0].unflushed ?? false;
    }
    return told;
  }

  // A hidden owner posts its barrier at once: a freeze that follows its reply loses no
  // relaxed batch and says so, and one that follows a refused barrier, or a relaxed batch
  // posted behind the barrier and before its reply, says the barrier did not take.
  async function hiddenBarrier(name, a, b, kinds) {
    const told = {};
    for (const [round, barrier, late] of [['taken'], ['refused', 'Busy'], ['behind', undefined, true]]) {
      await call(a, 'signal', 'focus');
      await start(a, `${name}-${round}`, kinds.a, {grace: 60000, barrier});
      await granted(a, 'A was not granted a store nobody held');
      await call(a, 'put', 1, 1, false);
      // The hide and the batch behind it are one task of the page: no reply comes between them.
      if (late) await a.evaluate(() => (window.rig.signal('hide'), window.rig.put(2, 1, false)));
      else await call(a, 'signal', 'hide');
      const commits = log => log.filter(op => op === 'commit').length, all = late ? 3 : 2;
      await settles(a, log => commits(log.posted) === all && (barrier || commits(log.answered) === all), 'a hidden owner posted no barrier', 1500);
      await call(a, 'signal', 'freeze');
      const log = await call(a, 'log');
      if (said(log) !== 'true,false' || log.events[1].unflushed !== (barrier || late ? true : undefined)) {
        throw Error(`hidden with its barrier ${round} and then frozen, A said ${JSON.stringify(log.events.slice(1))}`);
      }
      told[round] = log.events[1].unflushed ?? false;
      await call(a, 'end');
    }
    return told;
  }

  // The grace's timer can run as the page is shown, before its `visibilitychange`: the owner
  // keeps a store its page is looking at.
  async function shownBeforeEvent(name, a, b, kinds) {
    await start(a, name, kinds.a, {grace: 100});
    await granted(a, 'A was not granted a store nobody held');
    await call(a, 'put', 1);
    await call(a, 'signal', 'hide');
    await call(a, 'signal', 'seen');
    await never(a, log => log.events.length > 1, 'the grace\'s timer yielded a store its page was looking at');
    await call(a, 'signal', 'show');
    await call(a, 'signal', 'hide');
    if (!await call(a, 'until', false)) throw Error('hidden again, the owner kept the store past its grace');
    return said(await call(a, 'log'));
  }

  // A grant given up as `Busy` is asked for again: a page that can be seen is not left
  // waiting for a signal. First the count: with every open answered `Busy` at once, a grant
  // posts one open for each 50 ms begun of `opening`, and no more. Then the lease of another
  // page's worker, under no lock: the owner asks again until that worker ends.
  async function givenUp(name, a, b, kinds) {
    const opening = 180, faults = [];
    await start(a, `${name}-count`, kinds.a, {opening, busy: true});
    const counted = await settles(a, log => log.ended.length > 0, 'A did not give up a grant whose open was Busy');
    const opens = counted.workers[0].length;
    if (opens < 2 || opens > Math.ceil(opening / 50)) faults.push(`a grant whose open was Busy for ${opening} ms posted ${opens} opens, where its bound allows ${Math.ceil(opening / 50)}`);
    await call(a, 'end');
    await call(b, 'bare', name, path, 1, true);
    await start(a, name, kinds.a, {opening: 200});
    const first = await settles(a, log => log.ended.length > 0, 'A did not give up a grant whose open was Busy');
    if (first.events[0].refusal !== 'Busy') faults.push(`a grant given up behind another worker's lease said ${JSON.stringify(first.events[0])}`);
    await call(b, 'drop');
    await settles(a, log => log.events.at(-1)?.owned, 'A gave up a grant as Busy and did not ask again').catch(error => faults.push(error.message));
    if (faults.length) throw Error(faults.join('; '));
    return {opens, grants: (await call(a, 'log')).workers.length};
  }

  // An open that is never answered: the worker is ended behind the owner's back while its
  // open waits. At the bound the owner ends it, tells the page, releases the lock and asks again.
  async function silentOpen(name, a, b, kinds) {
    await start(a, name, kinds.a, {silent: 300, opening: 200, gate: 'open'});
    await reached(a, 'open', 'A did not post an open');
    await call(a, 'kill');
    await call(a, 'pass');
    const log = await settles(a, log => log.events.at(-1)?.owned, 'A\'s open was never answered and its owner did not notice');
    // An engine whose open outlasts a doubled bound is ended there too: each attempt is one
    // worker and one `HostFailure`, and the last is granted.
    const failures = log.events.length - 1;
    if (!/^(HostFailure,)+true$/.test(said(log)) || log.workers.length !== failures + 1 || log.ended.length !== failures) {
      throw Error(`behind an open that was never answered A said ${said(log)} over ${log.workers.length} workers`);
    }
    return said(log);
  }

  // A worker that fails under a grant, by the engine's own `error` event: the reply owed is
  // unknown, the page is told once, and the owner asks again and opens a new worker.
  async function failedWorker(name, a, b, kinds) {
    await start(a, name, kinds.a, {path: `${dev ? '/dev' : ''}/tests/failing-worker.mjs`, opening: 200});
    await granted(a, 'A was not granted a store nobody held');
    await call(a, 'put', 1);
    const owed = await answer(call(a, 'call', 'space'), 1500);
    if (owed !== 'unknown') throw Error(`a request to a worker that failed was answered ${owed}`);
    const log = await settles(a, log => log.events.at(-1)?.owned && log.events.length > 1, 'A did not ask again behind a worker that failed');
    await reads(a, [1], 'A does not read its row under the grant behind a failed worker');
    if (said(log) !== 'true,false,true' || log.workers.length !== 2) throw Error(`behind a worker that failed A said ${said(log)} over ${log.workers.length} workers`);
    return said(log);
  }

  // A worker that fails in a grant's open, as one whose script does not load: the grant is
  // given up as the host's failure and asked for again with no signal, after `opening` and
  // then after twice that, and a page that ends its owner between two of them holds nothing.
  async function failedOpen(name, a, b, kinds) {
    const opening = 400;
    await start(a, name, kinds.a, {path: '/tests/no-such-worker.mjs', opening});
    const first = await settles(a, log => log.events.length > 0, 'A was told nothing of a worker that failed in its open');
    await never(a, log => log.workers.length > 1, 'A started another worker behind one that failed in its open, sooner than its bound', 250);
    const log = await settles(a, log => log.events.length > 2, 'A did not ask again behind a worker that failed in its open', 4000);
    const [one, two, three] = log.events.map(event => event.at);
    if (said(log) !== 'HostFailure,HostFailure,HostFailure' || three - two < 1.6 * opening) {
      throw Error(`behind a worker that failed in its open A said ${said(log)}, ${Math.round(two - one)} and ${Math.round(three - two)} ms apart, where the wait behind a second failure is doubled`);
    }
    await call(a, 'end');
    const locks = await call(a, 'locks', lock(name));
    if (locks.held || locks.pending) throw Error(`ended behind a worker that failed in its open, A left the lock with ${JSON.stringify(locks)}`);
    return {said: said(first), apart: [Math.round(two - one), Math.round(three - two)]};
  }

  // A worker that fails at a destroy's close: the destroy goes on in one more worker.
  async function destroyFailed(name, a, b, kinds) {
    await start(a, name, kinds.a, {path: `${dev ? '/dev' : ''}/tests/failing-worker.mjs?at=close`});
    await granted(a, 'A was not granted a store nobody held');
    await call(a, 'put', 1);
    const answered = await answer(call(a, 'destroy')), log = await call(a, 'log');
    if (answered !== 'ok' || log.workers.length !== 2) throw Error(`a destroy whose worker failed at the close was answered ${answered} over ${log.workers.length} workers`);
    await start(b, name, kinds.b);
    await granted(b, 'B was not granted the store after the destroy');
    const [{found}, {fresh}] = [await call(b, 'has', [1]), (await call(b, 'log')).events.at(-1)];
    if (found[0] !== false || fresh !== true) throw Error(`the store B opened after the destroy answered ${found[0]} for A's row and said fresh: ${fresh}`);
    return answered;
  }

  // A destroy behind a close that did not reply: the owner ends that worker and starts one
  // more, whose destroy meets the lease of the first, which lags its end, and is sent again.
  async function destroyLagged(name, a, b, kinds) {
    await start(a, name, {closing: 60, lag: 300, ...kinds.a});
    await granted(a, 'A was not granted a store nobody held');
    await call(a, 'put', 1);
    await call(a, 'post', 1000, 800, 100);
    const answered = await answer(call(a, 'destroy'));
    const log = await call(a, 'log');
    if (answered !== 'ok' || log.workers.length !== 2 || log.ended.length !== 2) {
      throw Error(`a destroy behind a close that did not reply was answered ${answered}, over ${log.workers.length} workers of which ${log.ended.length} were ended`);
    }
    await start(b, name, kinds.b);
    await granted(b, 'B was not granted the store after the destroy');
    const [{found}, {fresh}] = [await call(b, 'has', [1]), (await call(b, 'log')).events.at(-1)];
    if (found[0] !== false || fresh !== true) throw Error(`the store B opened after the destroy answered ${found[0]} for A's row and said fresh: ${fresh}`);
    return {answered, destroys: log.workers[1].length};
  }

  // A destroy that is never answered: at the bound it is unknown, the owner is ended and
  // the lock released. Nothing reached the worker, so the store is whole.
  async function destroySilent(name, a, b, kinds) {
    // The bound is the open's too, so it is longer than the slowest engine's open.
    await start(a, name, {silent: 3000, ...kinds.a});
    await granted(a, 'A was not granted a store nobody held');
    await call(a, 'put', 1);
    await start(b, name, kinds.b);
    await call(a, 'gate', 'destroy');
    const destroyed = call(a, 'destroy');
    await reached(a, 'destroy', 'A did not post its destroy behind a close');
    const answered = await answer(destroyed, 4500);
    if (answered !== 'unknown') throw Error(`a destroy that was never answered left its page with ${answered} for an answer`);
    await granted(b, 'A kept the lock behind a destroy that was never answered');
    await reads(b, [1], 'B does not read the row of a store whose destroy reached no worker');
    return answered;
  }

  // `end()` while a yield is in flight: when that yield completes, the owner, which is
  // ending, asks for nothing, on the channel or of the lock.
  async function endsInYield(name, a, b, kinds) {
    await start(a, name, kinds.a, {closing: 5000});
    await granted(a, 'A was not granted a store nobody held');
    await start(b, name, kinds.b);
    await call(a, 'gate', 'close');
    await call(a, 'signal', 'blur');
    await call(b, 'signal', 'focus');
    await reached(a, 'close', 'A, asked without the focus, did not begin to yield');
    await call(b, 'signal', 'blur');
    await call(a, 'signal', 'focus');
    await call(b, 'listen', lock(name));
    const ended = call(a, 'end');
    await call(a, 'pass');
    await ended;
    await granted(b, 'B was not granted the store A yielded as it ended');
    await never(b, log => log.events.length > 1, 'B yielded its store to an owner that was ending');
    // B, granted without the focus, says so once; an owner that is ending asks for nothing.
    const heard = await call(b, 'heard');
    if (heard.join() !== 'owned') throw Error(`an owner that was ending posted ${heard.filter(said => said !== 'owned')} on the channel, where B alone said ${heard.filter(said => said === 'owned')}`);
    const locks = await call(a, 'locks', lock(name));
    if (locks.held !== 1 || locks.pending) throw Error(`with A ended and B the owner the lock has ${JSON.stringify(locks)}`);
    return heard.length;
  }

  // An ask heard by a page that was itself asking stands while its asker still waits for
  // the lock, and no longer. A owns with the focus, B waits without it, and C, focused,
  // asks. Where C gives up before B is granted, B keeps the store; where C still waits, B
  // yields to it at once.
  async function staleAsk(name, a, b, kinds) {
    const c = await page(true), told = {};
    try {
      for (const stale of [true, false]) {
        const store = `${name}-${stale}`;
        await start(a, store, kinds.a);
        await granted(a, 'A was not granted a store nobody held');
        await start(b, store, kinds.b);
        await settles(b, () => call(b, 'locks', lock(store)).then(locks => locks.pending === 1), 'B did not wait for the lock');
        await start(c, store, kinds.b);
        await settles(c, () => call(c, 'locks', lock(store)).then(locks => locks.pending === 2), 'C did not wait for the lock');
        if (stale) await call(c, 'end');
        if (stale) await settles(b, () => call(b, 'locks', lock(store)).then(locks => locks.pending === 1), 'C, ended, kept its request');
        await call(a, 'end');
        if (stale) {
          await granted(b, 'B was not granted the store A ended with');
          await never(b, log => log.events.length > 1, 'B, granted the store, yielded it to a page that had given up');
        } else await granted(c, 'B kept the store from a focused page that had asked while B waited');
        told[stale ? 'stale' : 'waiting'] = said(await call(b, 'log'));
        await call(c, 'end');
        await call(b, 'end');
      }
      return told;
    } finally { await c.close().catch(() => {}); }
  }

  // An owner that stops. A's worker is ended with no close, at a freeze, and A's page is
  // closed with no event, `times` each: B is granted and opens within the bounded retry.
  // Once the end of A's worker lags its lock by 300 ms, as a browser's close of an ended
  // page's handles can, and B's first open there is `Busy`.
  async function stops(name, a, b, kinds, times = 20) {
    const most = {opens: 0, ms: 0};
    for (let round = 0; round < 2 * times + 1; round++) {
      const closed = round > times, lagged = round === 0;
      const from = closed ? await page(true) : a;
      try {
        await start(from, name, kinds.a, {lag: lagged ? 300 : 0});
        await granted(from, `A was not granted the store in round ${round}`);
        await call(from, 'put', round);
        await start(b, name, kinds.b);
        await sleep(20);
        const began = performance.now();
        if (closed) await from.close({runBeforeUnload: false});
        else await call(from, 'signal', 'freeze');
        await granted(b, `B was granted the lock of an owner that stopped and did not open (round ${round}, ${closed ? 'a closed page' : lagged ? 'a worker whose end lagged' : 'a frozen page'})`);
        most.ms = Math.max(most.ms, performance.now() - began);
        const opens = (await call(b, 'log')).posted.filter(op => op === 'open').length;
        if (lagged && opens < 2) throw Error('the lagged end of A\'s worker did not make B\'s first open Busy');
        if (!lagged) most.opens = Math.max(most.opens, opens);
        await reads(b, Array.from({length: round + 1}, (_, key) => key), `B does not read A's strict rows in round ${round}`);
        await call(b, 'end');
        if (!closed) await call(from, 'end');
      } finally { if (closed) await from.close().catch(() => {}); }
    }
    return most;
  }

  // A reload, and a navigation away and back with the store open at the start: B opens
  // while A is away, and A asks again when it is shown. Then the cache, by events the page
  // dispatches: A lets go at `pagehide` and asks again at `pageshow`.
  async function navigation(name, unused, b, kinds) {
    const a = await page(true, `auto=${name}&options=${encodeURIComponent(JSON.stringify({module, path, ...kinds.a}))}`);
    try {
      const engine = await reasons(a);
      await granted(a, 'a page that opens its store as it loads was not granted it');
      await call(a, 'put', 1);
      await a.reload();
      await a.waitForFunction(() => window.rig);
      await granted(a, 'after a reload the page was not granted its store');
      await reads(a, [1], 'after a reload the page does not read its row');
      await start(b, name, kinds.b);
      await a.goto(origin);
      await granted(b, 'B could not open the store while A was navigated away');
      await call(b, 'put', 2);
      await a.goBack();
      await a.waitForFunction(() => window.rig);
      const [shown, said] = await call(a, 'shown');
      await granted(a, 'A did not get its store back when it was shown again');
      await reads(a, [1, 2], 'back on its page A does not read both rows');
      await call(a, 'signal', 'cache');
      await granted(b, 'B could not open the store while A was cached');
      await call(a, 'signal', 'restore');
      await granted(a, 'A did not ask again on pageshow');
      return {restored: shown.at(-1), reasons: said ?? engine()};
    } finally { await a.close().catch(() => {}); }
  }

  // Destroy is done under the lock: no other page's open falls between A's close and A's
  // destroy, and the store B then opens is new.
  async function destroy(name, a, b, kinds) {
    await start(a, name, kinds.a);
    await granted(a, 'A was not granted a store nobody held');
    await call(a, 'put', 1);
    await start(b, name, kinds.b, {opening: 10000});
    await call(a, 'gate', 'destroy');
    const destroyed = call(a, 'destroy');
    await reached(a, 'destroy', 'A did not post its destroy behind a close');
    if (await call(b, 'until', true, 400)) {
      const put = await call(b, 'put', 2);
      await call(b, 'end');
      await call(a, 'pass');
      await destroyed;
      await start(b, name, kinds.b);
      await granted(b, 'B could not open the store after A\'s destroy');
      const {found} = await call(b, 'has', [2]);
      throw Error(`another page opened the store between A's close and A's destroy: its strict batch was answered ${put} and after the destroy is ${found[0] === true ? 'kept' : 'erased'}`);
    }
    await call(a, 'pass');
    const answer = await destroyed;
    if (answer !== 'ok') throw Error(`A's destroy was answered ${answer}`);
    await granted(b, 'B was not granted the store after the destroy');
    const {found} = await call(b, 'has', [1]);
    if (found[0] !== false) throw Error(`the store B opened after the destroy answered ${found[0]} for A's row`);
    // The open's reply says the store is new, where its count of names made says 0: the names stay.
    const {made, fresh} = (await call(b, 'log')).events.at(-1);
    if (fresh !== true) throw Error(`the store B opened after the destroy said fresh: ${fresh}, with ${made} names made`);
    return {made, fresh, posted: (await call(a, 'log')).posted.slice(-2).join()};
  }

  // A store in the worker's memory has no owner: it survives its page being hidden past
  // the grace, frozen and shown, no lock is held, and another page's store is its own.
  // The worker is one whose origin has no directory call, or, in a `window` that refuses
  // the call as a private one does, the shipped worker.
  async function memory(name, a, b, kinds) {
    const worker = kinds.window ? path : `${dev ? '/dev' : ''}/tests/memory-worker.mjs`;
    await start(a, name, kinds.a, {path: worker, grace: 50});
    await granted(a, 'A was not granted a store in its worker\'s memory');
    await call(a, 'put', 1);
    await call(a, 'signal', 'hide');
    await sleep(300);
    await call(a, 'signal', 'freeze');
    await call(a, 'signal', 'focus');
    await reads(a, [1], 'a store in the worker\'s memory did not survive its page being hidden and shown');
    await start(b, name, kinds.b, {path: worker});
    await granted(b, 'a second page was not granted a memory store of its own');
    const [{found}, locks, log] = [await call(b, 'has', [1]), await call(a, 'locks', lock(name)), await call(a, 'log')];
    if (found[0] !== false || locks.held || locks.pending || log.ended.length || log.events.length !== 1 || log.events[0].storage !== 'memory') {
      throw Error(`a memory store: the other page read ${found[0]}, the lock has ${JSON.stringify(locks)}, and A said ${JSON.stringify(log.events)}`);
    }
    // Its destroy ends that worker and its memory, with nothing posted, and no other store.
    await call(b, 'put', 2);
    const [destroyed, {posted}] = [await call(a, 'destroy'), await call(a, 'log')];
    await reads(b, [2], 'a memory store did not survive the destroy of another page\'s');
    if (destroyed !== 'ok' || posted.includes('close') || posted.includes('destroy')) throw Error(`a memory store's destroy was answered ${destroyed} behind ${posted}`);
    return log.events[0].storage;
  }

  // A memory store's destroy ends that worker's memory and touches nothing else. B's store
  // is in the origin's files; A's window refuses its directory at its worker's first call
  // alone, so A is granted a memory store under no lock, and a destroy that called the
  // directory again would be allowed it.
  async function memoryDestroy(name, a, b, kinds) {
    await start(b, name, kinds.b);
    await granted(b, 'B was not granted a store nobody held');
    await call(b, 'put', 7);
    await call(b, 'end');
    await start(a, name, kinds.a, {path: `${dev ? '/dev' : ''}/tests/seed-worker.mjs?seed=refused-once:UnknownError`});
    await granted(a, 'A was not granted a store in its worker\'s memory');
    const storage = (await call(a, 'log')).events[0].storage;
    if (storage !== 'memory') throw Error(`a window that refused its directory was granted the ${storage} store`);
    await call(a, 'put', 8);
    const answered = await call(a, 'destroy');
    await start(b, name, kinds.b);
    await granted(b, 'B was not granted its store after A\'s destroy');
    const [{found}, {fresh}] = [await call(b, 'has', [7, 8]), (await call(b, 'log')).events.at(-1)];
    if (answered !== 'ok' || found[0] !== true || found[1] !== false || fresh !== false) {
      throw Error(`a memory store's destroy was answered ${answered} and the origin's store of that name then answered ${found} for its row and A's and said fresh: ${fresh}`);
    }
    return {answered, posted: (await call(a, 'log')).posted.join()};
  }

  // What a loss says of the relaxed batches. Behind the page's own acknowledged strict
  // commit every relaxed batch posted before it is flushed, and a loss says nothing; a
  // destroy posts no barrier, so its loss says `unflushed` over a relaxed batch.
  async function covered(name, a, b, kinds) {
    await start(a, name, kinds.a);
    await granted(a, 'A was not granted a store nobody held');
    await call(a, 'put', 1, 1, false);
    await call(a, 'put', 2);
    await call(a, 'signal', 'freeze');
    const frozen = (await call(a, 'log')).events.at(-1);
    if (frozen.owned !== false || frozen.unflushed !== undefined) throw Error(`behind its own acknowledged strict commit A was told ${JSON.stringify(frozen)}`);
    await call(a, 'signal', 'resume');
    await granted(a, 'A did not ask again on resume');
    await call(a, 'put', 3);
    await call(a, 'put', 4, 1, false);
    const answered = await call(a, 'destroy'), destroyed = (await call(a, 'log')).events.at(-1);
    if (answered !== 'ok' || destroyed.owned !== false || destroyed.unflushed !== true) throw Error(`a destroy over a relaxed batch told ${JSON.stringify(destroyed)} and was answered ${answered}`);
    return {strict: frozen.unflushed ?? false, destroy: destroyed.unflushed};
  }

  // The owner's counted work (W10): `count` requests under a grant are one message each,
  // with one open before them and the two of the yield behind; refused, a request posts none.
  async function law(name, a, b, kinds) {
    const counts = {};
    for (const count of [16, 128]) {
      await start(a, `${name}-${count}`, kinds.a);
      await granted(a, 'A was not granted a store nobody held');
      for (let i = 0; i < count; i++) await call(a, 'put', i);
      await call(a, 'end');
      const refused = await call(a, 'put', count), {posted, ended} = await call(a, 'log');
      if (posted.length !== count + 3 || refused !== 'NotOwner' || ended.length !== 1) {
        throw Error(`${count} requests, a yield and one request refused ${refused} posted ${posted.length} messages to ${ended.length} ended workers, where the law allows ${count + 3} to one`);
      }
      counts[count] = posted.length;
    }
    return counts;
  }

  // Readings of a page that returns: an open in a new worker beside a second open in a
  // worker kept across a close, how often the module was fetched for the two, and what a
  // kept worker's open answers while the profile is offline.
  async function returns(name, a) {
    await call(a, 'bare', name, path);
    const before = fetched(), {cold, warm} = await call(a, 'reopen', name, path), fetches = fetched() - before;
    await context.setOffline(true);
    try {
      const [answer, , reason] = await call(a, 'again');
      return {cold: cold[1], warm: warm[1], fetches, offline: `${answer} ${reason ?? ''}`.trim(), reached: fetched() - before - fetches};
    } finally { await context.setOffline(false); }
  }

  const cases = {exclusion, handover, visibleFirst, shownAgain, seenAgain, burst, stops, navigation, destroy, memory, law, returns,
    refusedBarrier, hiddenBarrier, covered, shownBeforeEvent, givenUp, silentOpen, failedWorker, failedOpen, destroyFailed, destroyLagged, destroySilent, endsInYield, staleAsk, memoryDestroy};
  return {
    run: (name, kinds) => pair(cases[name], kinds),
    names: Object.keys(cases),
    // Each seed with the case that refuses it and the words of its own refusal.
    seeds: [
      ['an owner that keeps the store when asked', 'handover', {a: {seed: 'deaf'}}, 'A kept it when asked'],
      ['an owner that closes with no barrier', 'visibleFirst', {a: {seed: 'barrierless'}}, 'bytes that no flush covered'],
      ['an owner that does not ask again on resume', 'seenAgain', {a: {seed: 'unresumed'}}, 'A did not ask again on resume'],
      ['an owner that waits for a close behind a burst', 'burst', {a: {closing: 1e9}}, 'A waited for its close behind the burst'],
      ['a destroy by name outside the lock', 'destroy', {a: {seed: 'unlocked'}}, 'its strict batch was answered ok and after the destroy is erased'],
      ['an owner that does not bound an open\'s reply', 'silentOpen', {a: {silent: 1e9}}, 'was never answered and its owner did not notice'],
      ['an owner that does not bound a destroy\'s reply', 'destroySilent', {a: {silent: 1e9}}, 'left its page with none for an answer'],
      ['an owner that does not send a Busy destroy again', 'destroyLagged', {a: {opening: 0}}, 'was answered Busy'],
      ['a worker whose failure its owner is not told', 'failedWorker', {a: {seed: 'mute'}}, 'was answered none'],
      ...mutants.map(([title, name, , , words], index) => [title, name, {a: {module: `/mutant/${index}.mjs`}, b: {module: `/mutant/${index}.mjs`}}, words]),
      ['an owner that asks the store\'s space before every request', 'law', {a: {module: '/tests/owner-eager.mjs'}}, 'posted 35 messages'],
    ],
    // The stub owner, which opens and never yields, is refused by every case that needs the owner.
    stubbed: ['handover', 'visibleFirst', 'shownAgain', 'seenAgain', 'burst', 'stops', 'navigation', 'destroy', 'law'],
  };
}
