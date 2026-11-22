// One page owns the store and yields it (INTERFACE.md, "The owner in the page";
// LLP 1172.026.004.001 §1). A page loads this between itself and the store's worker.
const notOwner = () => Promise.resolve({ok: false, refusal: {kind: 'NotOwner'}});
const sleep = (ms, value) => new Promise(resolve => setTimeout(resolve, ms, value));

export function owner(name, start, {epoch = 1n, options, grace = 30000, closing = 1000, opening = 2000, silent = 10000, change = () => {}} = {}) {
  const title = `exact-store:${name}`, channel = new BroadcastChannel(title), pending = new Map();
  // `state` is none, asking (a request for the lock is pending), opening, owned, yielding or
  // destroying. `wanted`: another page asked. `memory`: the store is the worker's own. `over`:
  // the page ended the owner. `loose`: the last relaxed commit no barrier is known to cover.
  let state = 'none', worker, serial = 0, asking, release, wanted = false, memory = false, hidden, left, over = false, loose = 0;
  const visible = () => document.visibilityState !== 'hidden';

  function post(message, transfer = []) {
    return new Promise(resolve => {
      pending.set(message.id = ++serial, resolve);
      worker.postMessage(message, transfer);
    });
  }
  // A worker that fails is ended. Under a grant the page is told and asks again; in an open
  // the grant is refused; a destroy goes on in a new worker.
  function begin() {
    const mine = worker = start();
    mine.onmessage = ({data}) => {
      pending.get(data.id)?.(data);
      pending.delete(data.id);
    };
    mine.onerror = event => {
      if (worker !== mine) return;
      const refusal = state === 'opening' && {kind: 'HostFailure', reason: `the worker failed: ${event.message}`};
      if (state === 'destroying') (stop(), begin());
      else (lose(refusal), refusal || ask());
    };
  }
  // The worker's end: every reply still owed is unknown, never a refusal.
  function stop() {
    worker?.terminate();
    worker = undefined;
    for (const resolve of pending.values()) resolve({unknown: true});
    pending.clear();
  }
  // The grant's end: the page is told once, with `unflushed` where a relaxed commit it
  // posted is behind no barrier that took, and the lock is released.
  function lose(refusal) {
    const told = state === 'owned' || state === 'yielding' || refusal;
    clearTimeout(hidden);
    stop();
    state = 'none';
    wanted = false;
    if (told) change({owned: false, ...(refusal && {refusal}), ...(loose && {unflushed: true})});
    loose = 0;
    release?.();
    release = undefined;
  }
  // An `open` or a `destroy`, sent under the lock. One answered `Busy` is sent again 50 ms
  // later while `opening` has not passed, so `opening / 50` times in all at the most: the
  // lease of a worker that ended can lag its lock. One with no reply in `silent` ms is unknown.
  async function sends(message) {
    const mine = worker, until = performance.now() + opening;
    let reply;
    do reply = await Promise.race([post({...message}), sleep(silent, {unknown: true})]);
    while (reply.refusal?.kind === 'Busy' && (await sleep(50), worker === mine && performance.now() < until));
    return reply;
  }

  // The lock is held from before the open until `release`.
  async function granted(request) {
    if (state !== 'asking' || request !== asking) return;
    state = 'opening';
    const held = new Promise(resolve => { release = resolve; });
    begin();
    const mine = worker, reply = await sends({op: 'open', name, epoch, options});
    // An ask heard while this page was asking stands while its page still waits for the lock.
    if (wanted) wanted = (await navigator.locks.query()).pending.some(lock => lock.name === title);
    if (worker !== mine || state !== 'opening') return held;
    if (!reply.ok) {
      // Given up as `Busy`, or with no reply, the grant is asked for again: the lock's queue is the backoff.
      lose(reply.refusal ?? {kind: 'HostFailure', reason: `the worker's open did not reply in ${silent} ms`});
      return void ((reply.unknown || reply.refusal.kind === 'Busy') && ask());
    }
    state = 'owned';
    if ((memory = reply.value.storage === 'memory')) release();
    change({owned: true, opened: reply.value});
    if (!visible()) hide();
    else if (wanted && !document.hasFocus()) yields();
    return held;
  }
  // A page that can be seen and has no store asks: one request for the lock, and on the
  // channel where it has the focus.
  function ask() {
    if (!visible() || over) return;
    if (state === 'owned') return clearTimeout(hidden);
    if (state === 'none') {
      state = 'asking';
      const request = asking = new AbortController();
      navigator.locks.request(title, {signal: request.signal}, () => granted(request)).catch(() => {});
    }
    if (state === 'asking' && document.hasFocus()) channel.postMessage('ask');
  }
  // The barrier: an empty strict commit, which flushes the relaxed batches a close would
  // not. Answered `ok` it took, and covers every commit posted before it.
  const barrier = (at = serial + 1) => post({op: 'commit', bytes: new Uint8Array(4), strict: true})
    .then(({ok}) => (ok && loose < at && (loose = 0), ok));
  // A yield: the barrier, the close behind its `ok`, and the lock's release; the worker is
  // ended where the barrier is refused or the two have not replied within `closing`.
  // `left` is the yield in flight, or the last.
  function yields() {
    if (state !== 'owned' || memory) return left;
    state = 'yielding';
    return left = Promise.race([barrier().then(took => took && post({op: 'close'})), sleep(closing)]).then(() => {
      if (state !== 'yielding') return;
      lose();
      ask();
    });
  }
  // Hidden, an owner posts the barrier at once and keeps the store for the grace, which
  // yields only a page that still cannot be seen; a page with no store gives up its request.
  function hide() {
    if (state === 'asking') asking.abort(state = 'none');
    else if (state === 'owned' && !memory) hidden = (barrier(), setTimeout(() => visible() || yields(), grace));
  }
  // At `pagehide` and `freeze` no reply can be waited for: the worker ends and the lock goes.
  function leave() {
    if (memory || state === 'none') return;
    if (state === 'asking') asking.abort();
    lose();
  }
  const heard = [[document, 'visibilitychange', () => visible() ? ask() : hide()], [document, 'freeze', leave], [document, 'resume', ask],
    [window, 'pagehide', leave], [window, 'pageshow', ask], [window, 'focus', ask], [window, 'blur', () => wanted && yields()]];
  for (const [target, type, listener] of heard) target.addEventListener(type, listener);
  channel.onmessage = () => {
    wanted = state !== 'none';
    if (!document.hasFocus()) yields();
  };
  function finish() {
    for (const [target, type, listener] of heard) target.removeEventListener(type, listener);
    channel.close();
    if (state === 'asking') asking.abort();
    over = true;
    lose();
  }
  ask();
  return {
    call(op, fields = {}) {
      if (state !== 'owned' || op === 'open' || op === 'close' || op === 'destroy') return notOwner();
      if (op === 'commit' && !fields.strict) loose = serial + 1;
      return post({op, ...fields}, fields.bytes ? [fields.bytes.buffer] : []);
    },
    // Close, then destroy by name, with the lock held throughout: no open falls between. A
    // close with no reply within `closing` ends the worker, and the destroy is a new
    // worker's. A memory store is its worker's own and ends with it: nothing is posted.
    async destroy() {
      if (state !== 'owned') return notOwner();
      state = 'destroying';
      loose = 0;
      change({owned: false});
      if (memory) return finish(), {ok: true, value: null};
      if (!await Promise.race([post({op: 'close'}), sleep(closing)])) (stop(), begin());
      const reply = state === 'destroying' ? await sends({op: 'destroy', name}) : {unknown: true};
      finish();
      return reply;
    },
    async end() {
      memory = false;
      over = true;
      await yields();
      finish();
    },
  };
}
