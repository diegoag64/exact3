// One page owns the store and yields it (INTERFACE.md, "The owner in the page";
// LLP 1172.026.004.001 §1). A page loads this between itself and the store's worker.
const notOwner = () => Promise.resolve({ok: false, refusal: {kind: 'NotOwner'}});
const sleep = ms => new Promise(resolve => setTimeout(resolve, ms));

export function owner(name, start, {epoch = 1n, options, grace = 5000, closing = 1000, opening = 2000, change = () => {}} = {}) {
  const title = `exact-store:${name}`, channel = new BroadcastChannel(title), pending = new Map();
  // `state` is none, asking (a request for the lock is pending), opening, owned, yielding or
  // ended. `wanted` says another page asked; `memory` that the store is the worker's own.
  let state = 'none', worker, serial = 0, asking, release, wanted = false, memory = false, hidden, left;
  const visible = () => document.visibilityState !== 'hidden';

  function post(message, transfer = []) {
    return new Promise(resolve => {
      pending.set(message.id = ++serial, resolve);
      worker.postMessage(message, transfer);
    });
  }
  function begin() {
    worker = start();
    worker.onmessage = ({data}) => {
      pending.get(data.id)?.(data);
      pending.delete(data.id);
    };
  }
  // The worker's end: every reply still owed is unknown, never a refusal.
  function stop() {
    worker?.terminate();
    worker = undefined;
    for (const resolve of pending.values()) resolve({unknown: true});
    pending.clear();
  }
  // The grant's end: the page is told once, the lock is released, and a page that can be
  // seen asks again.
  function lose(next = 'none', refusal) {
    const told = state === 'owned' || refusal;
    clearTimeout(hidden);
    stop();
    state = next;
    wanted = false;
    if (told) change({owned: false, ...(refusal && {refusal})});
    release?.();
    release = undefined;
  }

  // The lock is held from before the open until `release`. An open answered `Busy` under it
  // is sent again for `opening` ms: the lease of a page that ended can lag its lock.
  async function granted(request) {
    if (state !== 'asking' || request !== asking) return;
    state = 'opening';
    const held = new Promise(resolve => { release = resolve; });
    begin();
    const mine = worker, until = performance.now() + opening;
    let reply;
    do reply = await post({op: 'open', name, epoch, options});
    while (reply.refusal?.kind === 'Busy' && performance.now() < until && (await sleep(50), worker === mine));
    if (worker !== mine || state !== 'opening') return held;
    if (!reply.ok) return lose('none', reply.refusal);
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
    if (!visible() || state === 'ended') return;
    if (state === 'owned') return clearTimeout(hidden);
    if (state === 'none') {
      state = 'asking';
      const request = asking = new AbortController();
      navigator.locks.request(title, {signal: request.signal}, () => granted(request)).catch(() => {});
    }
    if (state === 'asking' && document.hasFocus()) channel.postMessage('ask');
  }
  // A yield: the barrier, which flushes the relaxed batches a close would not, the close,
  // and the lock's release; the worker is ended where the close has not replied in time.
  // `left` is the yield in flight, or the last.
  function yields(next = 'none') {
    if (state !== 'owned' || memory) return left;
    state = 'yielding';
    clearTimeout(hidden);
    change({owned: false});
    post({op: 'commit', bytes: new Uint8Array(4), strict: true});
    return left = Promise.race([post({op: 'close'}), sleep(closing)]).then(() => {
      if (state !== 'yielding') return;
      lose(next);
      ask();
    });
  }
  // Hidden, an owner keeps the store for the grace; a page with no store gives up its request.
  function hide() {
    if (state === 'asking') asking.abort(state = 'none');
    else if (state === 'owned' && !memory) hidden = setTimeout(yields, grace);
  }
  // At `pagehide` and `freeze` no reply can be waited for: the worker ends and the lock goes.
  function leave() {
    if (memory || state === 'ended' || state === 'none') return;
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
    lose('ended');
  }
  ask();
  return {
    call(op, fields = {}) {
      if (state !== 'owned' || op === 'open' || op === 'close' || op === 'destroy') return notOwner();
      return post({op, ...fields}, fields.bytes ? [fields.bytes.buffer] : []);
    },
    // Close, then destroy by name, with the lock held throughout: no open falls between.
    async destroy() {
      if (state !== 'owned') return notOwner();
      state = 'yielding';
      change({owned: false});
      if (!await Promise.race([post({op: 'close'}), sleep(closing)])) (stop(), begin());
      const reply = state === 'yielding' ? await post({op: 'destroy', name}) : {unknown: true};
      finish();
      return reply;
    },
    async end() {
      memory = false;
      await yields('ended');
      finish();
    },
  };
}
