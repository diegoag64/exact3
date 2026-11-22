// The cases of the owner in the page (INTERFACE.md; LLP 1172.026.004.001 §1), driven from
// the test's process over two pages of one browser profile. `owner-page.mjs` is the page.
// A case throws what it refuses. `kinds` are the options each page's owner is started
// with: a seed is the sound owner under a platform, a worker or a bound that breaks one rule.
const sleep = ms => new Promise(resolve => setTimeout(resolve, ms));
const call = (page, method, ...args) => page.evaluate(([method, args]) => window.rig[method](...args), [method, args]);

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
    await sleep(100);
    const locks = await call(b, 'locks', lock(name));
    if (locks.held || locks.pending) throw Error(`a hidden page that yielded has ${JSON.stringify(locks)} of the lock`);
    await call(a, 'signal', 'show');
    await granted(a, 'A did not ask again when it could be seen');
    await reads(a, [1], 'A does not read its row under its third grant');
    const said = (await call(a, 'log')).events.map(event => event.owned).join();
    if (said !== 'true,false,true,false,true') throw Error(`frozen, resumed, hidden and shown, A said ${said}`);
    return said;
  }

  // A's close waits behind a burst of queued batches: A ends its worker at the bound, the
  // replies still owed are unknown, and B reads every strict batch A was acknowledged.
  async function burst(name, a, b, kinds) {
    await start(a, name, kinds.a, {closing: 60});
    await granted(a, 'A was not granted a store nobody held');
    const keys = [];
    for (let i = 0; i < 8; i++) keys.push(i), await call(a, 'put', i);
    await start(b, name, kinds.b);
    await call(a, 'post', 1000, 800, 100);
    await call(a, 'signal', 'blur');
    await call(b, 'signal', 'focus');
    await granted(b, 'B was not granted the store behind A\'s burst', 60000);
    const sent = await call(a, 'sent'), count = answer => sent.filter(entry => entry.answer === answer).length;
    if (!count('unknown') || count('ok') + count('unknown') !== sent.length) {
      throw Error(`A waited for its close behind the burst: of ${sent.length} batches ${count('ok')} were acknowledged and ${count('unknown')} unknown`);
    }
    for (const entry of sent) if (entry.answer === 'ok') keys.push(entry.first, entry.first + 99);
    await reads(b, keys, 'B does not read strict batches A was acknowledged before it ended its worker');
    return {acknowledged: count('ok'), unknown: count('unknown')};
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
    return log.events[0].storage;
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

  const cases = {exclusion, handover, visibleFirst, shownAgain, seenAgain, burst, stops, navigation, destroy, memory, law, returns};
  return {
    run: (name, kinds) => pair(cases[name], kinds),
    names: Object.keys(cases),
    // Each seed with the case that refuses it and the words of its own refusal.
    seeds: [
      ['an owner that keeps the store when asked', 'handover', {a: {seed: 'deaf'}}, 'A kept it when asked'],
      ['an owner that closes with no barrier', 'visibleFirst', {a: {seed: 'barrierless'}}, 'bytes that no flush covered'],
      ['an owner that does not ask again on resume', 'seenAgain', {a: {seed: 'unresumed'}}, 'A did not ask again on resume'],
      ['an owner that does not retry after a grant', 'stops', {b: {opening: 0}}, 'a worker whose end lagged'],
      ['an owner that waits for a close behind a burst', 'burst', {a: {closing: 1e9}}, 'A waited for its close behind the burst'],
      ['a destroy by name outside the lock', 'destroy', {a: {seed: 'unlocked'}}, 'after the destroy is erased'],
      ['an owner that asks the store\'s space before every request', 'law', {a: {module: '/tests/owner-eager.mjs'}}, 'posted 35 messages'],
    ],
    // The stub owner, which opens and never yields, is refused by every case that needs the owner.
    stubbed: ['handover', 'visibleFirst', 'shownAgain', 'seenAgain', 'burst', 'stops', 'navigation', 'destroy', 'law'],
  };
}
