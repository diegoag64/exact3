// The cases of the worker's queue (INTERFACE.md, "What waits"): a held reply and a close, a
// question of the debt that throws, and a commit that calls owed would admit. They take
// the page's helpers from `browser-cases.mjs`, which runs them with its other cases.
export function queueCases({worker, open, batch, edits, contents, keyFor, get, range, drained, answers, summary, units}) {
  // A slice of one unit: a commit of 6,400 rows over a store that holds as many owes the
  // some 2,300 calls of its rewrite, and its reply is held behind them.
  const slow = {sliceBytes: 4096, freezeBytes: 256n, levelRatio: 8n, backpressureBytes: 8n << 20n};
  const put = (store, at, count, stamp = 9) => store.send('commit', {bytes: batch(edits(at, count, contents(stamp))), strict: true});
  const kinds = replies => replies.map(reply => reply.ok ? 'ok' : reply.refusal.kind).join();

  // The held reply is posted before a request that releases the handle is served: a page
  // that ends its handle on the close's reply has the acknowledgement, and with a close,
  // an open and a read posted behind the commit the replies come in the order posted. It
  // runs on the shipped worker and on the instrumented one.
  async function closeBehind(name, seed) {
    const store = worker(seed);
    try {
      await open(store, name, 1n, slow);
      await put(store, 0, 6400);
      // On the instrumented worker a second of its clock passes before the commit, so the
      // first call behind the held reply waits for an allowance read: the close arrives
      // during that read, where no turn of the loop has looked at the queue.
      if (seed) await store.call('clock', {add: 0});
      if (seed) store.send('clock', {add: 1000});
      const order = [], noted = name => reply => (order.push(name), reply);
      const replies = await Promise.all([put(store, 6400, 6400).then(noted('commit')), store.send('close').then(noted('close')),
        store.send('open', {name, epoch: 2n, options: slow}).then(noted('open')), store.send('get', {bytes: Uint8Array.from(keyFor(6400))}).then(noted('get'))]);
      if (order.join() !== 'commit,close,open,get') throw Error(`a commit whose reply is held, a close, an open and a read were answered in the order ${order}`);
      if (kinds(replies) !== 'ok,ok,ok,ok' || !replies[3].value) throw Error(`a commit, a close, an open and a read of the commit's row were answered ${kinds(replies)}`);
      await store.call('close');
      return order.length;
    } finally { store.stop(); }
  }

  // A question of the debt that throws is a call of the worker's own that did not return
  // (INTERFACE.md): the commit it was asked of was written, so its reply is posted as it
  // stood; the failure stands; `close` is answered; and the next open finds the row. The
  // module here traps when it is asked of a commit's bytes.
  async function debtThrows(name, seed) {
    const store = worker(seed), next = worker();
    try {
      await open(store, name);
      const replies = await answers([put(store, 0, 1), store.send('get', {bytes: Uint8Array.from(keyFor(0))}), store.send('close')]);
      const reason = replies[1].refusal?.reason ?? '';
      if (kinds(replies) !== 'ok,HostFailure,ok' || !reason.startsWith('the worker\'s own maintenance call did not return (')) {
        throw Error(`behind a question of the debt that threw, a commit, a read and a close were answered ${kinds(replies)} ${reason}`);
      }
      await open(next, name, 2n);
      if (!await get(next, keyFor(0))) throw Error('a commit acknowledged before the debt\'s question threw is not in the files');
      await next.call('close');
      return replies.length;
    } finally { store.stop(); next.stop(); }
  }

  // A commit that calls owed would admit is not refused (INTERFACE.md, "What waits"). A
  // store is left with its logs at nine tenths of the bound on records by a worker that
  // made no call. A new worker's open owes a flush; a read and a commit of 1,000 rows,
  // more than the tenth that is left, are posted with it, so the commit is not the request
  // served ahead of the open's calls. It is accepted: the worker made the calls first.
  // With `room`, the origin's quota holds the store's logs at three quarters of the bound
  // and neither that commit nor a freeze: the worker tries the commit, makes the one call
  // the open owes, which the allowance refuses, tries the commit once more and answers
  // `Busy`. No quota was found that refuses the commit and holds the flush.
  async function admitted(name, seed, room) {
    const filler = worker('debt-none'), store = worker(seed), filled = room ? 7000 : 8200;
    try {
      await filler.call('rest');
      await open(filler, name);
      for (let at = 0; at < filled; at += 100) {
        const reply = await filler.send('commit', {bytes: batch(edits(at, 100, contents(2))), strict: false});
        if (!reply.ok) throw Error(`a commit under nine tenths of the bound was refused: ${reply.refusal.kind}`);
      }
      await filler.call('close');
      await store.call('rest');
      await store.call('pace');
      if (room) await store.call('quota', {limit: room});
      const replies = await Promise.all([store.send('open', {name, epoch: 2n}), store.send('get', {bytes: Uint8Array.from(keyFor(0))}), put(store, filled, 1000, 2)]);
      const log = (await drained(store)).map(([letter]) => letter).join('').replace(/[^cm]/g, '');
      if (kinds(replies) !== (room ? 'ok,ok,Busy' : 'ok,ok,ok')) throw Error(`an open over logs near a bound, a read and a commit of more than ${room ? 'the allowance holds' : 'is left'} were answered ${kinds(replies)}: ${summary(log)}`);
      // The commit entered the module, was refused there, and entered again behind the calls.
      if (!/^cm+c/.test(log)) throw Error(`a commit refused where an open owed calls entered the module behind them: ${summary(log)}`);
      const rows = filled + (room ? 0 : 1000);
      if ((await range(store, rows + 1)).length !== rows) throw Error('rows behind a commit refused where an open owed calls');
      await store.call('close');
      return log.indexOf('c', 1) - 1;
    } finally { filler.stop(); store.stop(); }
  }

  // A loop of light commits under an allowance (INTERFACE.md): strict one-row commits, each
  // posted on the reply to the one before, on an origin whose quota holds 400,000 bytes of
  // the store. From some commit on each is answered `Busy`, and so is each sending of it
  // again: the store holds less than a freeze is owed at, nothing is charged, and the
  // caller owes a `maintain` or 250 ms. Each `Busy` reply arrives with the module saying
  // that no commit waits: none is posted ahead of calls that are owed.
  async function allowed(name, seed) {
    const store = worker(seed);
    try {
      await store.call('quota', {limit: 400_000 + units});
      await open(store, name, 1n);
      let accepted = 0, busy = 0, waited = 0;
      for (let key = 0, sent = 0; sent < 200; sent++) {
        const reply = await put(store, key, 1);
        const {waits} = await store.call('pace', {waits: true});
        if (reply.ok) { accepted++; key++; continue; }
        if (reply.refusal.kind !== 'Busy') throw Error(`a commit under a quota was refused ${reply.refusal.kind}`);
        busy++;
        if (waits) waited++;
      }
      if (accepted < 40 || !busy || waited) throw Error(`a loop of light commits under an allowance: ${accepted} accepted, ${busy} answered busy, ${waited} of them while the module said a commit waits`);
      await store.call('close');
      return {accepted, busy};
    } finally { store.stop(); }
  }

  // A call of the worker's own that the module refuses ends the calls a held reply waits
  // for (INTERFACE.md, "What waits"): the reply is posted before the commit behind it is
  // served, so that commit neither passes it nor adds its charge to what it waits for. A
  // commit of 600 rows is held; behind its first call the origin's other storage takes all
  // the room and a commit of 100 rows arrives; the next call's write is refused, and the
  // replies come in the order posted, the second a refusal the store states.
  async function refusedBehind(name, seed) {
    const store = worker(seed);
    try {
      const limit = (16 << 20) + units;
      await store.call('rest');
      await store.call('quota', {limit});
      await store.call('clock', {add: 0});
      await open(store, name, 1n, slow);
      await store.call('pace');
      const order = [], noted = name => reply => (order.push(name), reply);
      const sent = [put(store, 0, 600).then(noted('first')), store.call('quota', {other: limit}), put(store, 600, 100).then(noted('second'))];
      const replies = [await sent[0], await sent[2]];
      const log = (await store.call('pace')).log.map(([letter]) => letter).join('');
      // The fixture: a call made, the fall, a call refused by the origin, and the second commit.
      if (!/^cm+qm[^cm]*c/.test(log) || await store.call('quota') !== 1 || kinds(replies) !== 'ok,Full') throw Error(`no call of the worker's own was refused between two commits: ${summary(log)}, answered ${kinds(replies)}`);
      if (order.join() !== 'first,second') throw Error(`a commit whose reply is held and a commit behind it were answered in the order ${order} behind a call the module refused`);
      await store.call('close');
      return order.length;
    } finally { store.stop(); }
  }

  // A light commit that crosses five sixths of a bound where no figure stands is held for
  // what is owed above the float (INTERFACE.md, "A light commit does not wait"). A worker
  // that made no call leaves the logs just past two thirds of the bound on entries, 41
  // relaxed commits of 400 two-byte keys. A new worker's open owes a flush and no figure;
  // twelve such commits are posted with it, each light. Ten are answered as they are
  // written. The eleventh crosses five sixths and its reply is held; the twelfth is answered
  // once the flush leaves the logs under five sixths; and the held reply is posted behind
  // the last call, which owes nothing more: the worker makes no call behind it.
  async function crossed(name, seed) {
    const filler = worker('debt-none'), store = worker(seed);
    const light = at => batch(Array.from({length: 400}, (_, entry) => [[(at + entry) >> 8, (at + entry) & 255], []]));
    try {
      await filler.call('rest');
      await open(filler, name);
      for (let at = 0; at < 16400; at += 400) {
        const reply = await filler.send('commit', {bytes: light(at), strict: false});
        if (!reply.ok) throw Error(`a commit under two thirds of the bound on entries was refused: ${reply.refusal.kind}`);
      }
      await filler.call('close');
      await store.call('rest');
      await store.call('pace');
      const replies = await Promise.all([store.send('open', {name, epoch: 2n}), ...Array.from({length: 12}, (_, sent) => store.send('commit', {bytes: light(16400 + 400 * sent), strict: false}))]);
      const log = (await drained(store)).map(([letter]) => letter).join('').replace(/[^cmsr]/g, '');
      const [written, calls] = /^r(?:cr){10}c(m+)/.exec(log) ?? [];
      if (replies.some(reply => !reply.ok) || !calls) throw Error(`an open over logs past two thirds of a bound and twelve light commits were answered ${kinds(replies)} with the calls and replies ${summary(log)}`);
      const behind = /^crm*r(.*)$/.exec(log.slice(written.length))?.[1] ?? log.slice(written.length);
      if (behind) throw Error(`the reply of a light commit that crossed five sixths of a bound was posted ahead of what it owed: ${summary(log)}`);
      await store.call('close');
      return calls.length;
    } finally { filler.stop(); store.stop(); }
  }

  // The cases above with their seeds: a worker that serves a close ahead of the reply it
  // holds, one whose loop lets the debt's throw out, and one that holds no reply and tries
  // no commit again, over the bound and under the allowance.
  async function queue(seeded, faults) {
    const close = [await closeBehind('queue-close'), await closeBehind('queue-close-counted', 'none')];
    faults.push(await seeded(() => closeBehind('queue-close-seed', 'queue-close-first'), 'were answered in the order close,commit,open,get'));
    const debt = await debtThrows('queue-debt', 'module-debt-traps');
    faults.push(await seeded(() => debtThrows('queue-debt-seed', 'module-debt-traps-escapes'), 'the worker answered 0 of 3 requests'));
    const calls = [await admitted('queue-admitted', 'none'), await admitted('queue-short', 'quota-own', 3_200_000 + units)];
    faults.push(await seeded(() => admitted('queue-admitted-seed', 'debt-holds-none'), 'a commit of more than is left were answered ok,ok,Busy'));
    faults.push(await seeded(() => admitted('queue-short-seed', 'quota-own-untried', 3_200_000 + units), 'a commit refused where an open owed calls entered the module behind them: cm'));
    const refused = await refusedBehind('queue-refused', 'quota-own');
    faults.push(await seeded(() => refusedBehind('queue-refused-seed', 'quota-own-jumps'), 'were answered in the order second,first behind a call the module refused'));
    const share = await crossed('queue-crossed', 'debt-held');
    faults.push(await seeded(() => crossed('queue-crossed-seed', 'debt-held-light'), 'the reply of a light commit that crossed five sixths of a bound was posted ahead of what it owed: rc'));
    return {close, debt, calls, refused, share, allowed: await allowed('queue-allowed', 'quota-own')};
  }

  return {closeBehind, debtThrows, admitted, allowed, refusedBehind, crossed, queue};
}
