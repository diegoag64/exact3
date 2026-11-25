// The page of the owner's checks (INTERFACE.md, "The owner in the page"). A driver's page is
// always visible and focused, so the page's own view of both is set here and the events are
// dispatched by `signal`; a navigation, a reload and a closed page are the engine's own.
const query = new URLSearchParams(location.search);
const seen = {visible: true, focused: query.has('focused')};
Object.defineProperty(document, 'visibilityState', {configurable: true, get: () => seen.visible ? 'visible' : 'hidden'});
document.hasFocus = () => seen.focused;
const stamp = () => performance.timeOrigin + performance.now();
const sleep = ms => new Promise(resolve => setTimeout(resolve, ms));
const shown = [];
addEventListener('pageshow', event => shown.push(event.persisted));
// A wait on the page's own timers: a timer the owner armed before this one, for no longer,
// has run when it ends, and so has all that the owner did when its timer ran.
const after = ms => sleep(ms).then(() => sleep(0));
// A machine that stalls (`stalls` in `owner-cases.mjs`): one in `one` of the replies and
// failures of an owner's worker, and of the ends of one, is held back `ms`, drawn from `seed`.
const stall = (([ms, one, seed]) => ({ms, one, drawn: seed >>> 0}))((query.get('stall') ?? '0,1,0').split(',').map(Number));
window.stalled = 0;
const stalled = () => stall.ms > 0 && (stall.drawn = Math.imul(stall.drawn, 1103515245) + 12345 >>> 0, (stall.drawn >>> 16) % stall.one === 0) && ++window.stalled > 0;
// What the owner does at once is noted as it does it: each word it posts on the store's
// channel, in `said`, and the time of each request it makes for the lock, in `asked`. The
// time of each grant of the lock to it is in `got`.
const Channel = BroadcastChannel, held = navigator.locks;
let locks = held;
globalThis.BroadcastChannel = class extends Channel {
  mine = log;
  postMessage(message) {
    this.mine?.said.push(message);
    super.postMessage(message);
  }
};
Object.defineProperty(navigator, 'locks', {configurable: true, value: {
  request(name, options, grant) {
    const mine = log;
    mine?.asked.push(stamp());
    return locks.request(name, options, lock => (mine?.got.push(stamp()), grant(lock)));
  },
  query: () => held.query(),
}});

function keyFor(number) {
  const bytes = new Uint8Array(40);
  new DataView(bytes.buffer).setUint32(0, number);
  return bytes;
}
function batch(first, rows) {
  const bytes = new Uint8Array(4 + rows * 348), view = new DataView(bytes.buffer);
  view.setUint32(0, rows, true);
  for (let row = 0, at = 4; row < rows; row++, at += 348) {
    view.setUint32(at, 40, true);
    view.setUint32(at + 4, 300, true);
    view.setUint32(at + 8, first + row);
    bytes.fill(7, at + 48, at + 348);
  }
  return bytes;
}
const kind = reply => reply.unknown ? 'unknown' : reply.ok ? 'ok' : reply.refusal.kind;

// The seeds that are a platform the owner is given: a channel that hears nothing, a lock
// that excludes no one, and a document that is never told it resumed.
const seeds = {
  unresumed() {
    const add = document.addEventListener;
    document.addEventListener = function (type, ...rest) {
      if (type !== 'resume') add.call(this, type, ...rest);
    };
  },
  deaf() {
    const Real = BroadcastChannel;
    globalThis.BroadcastChannel = class {
      constructor(name) { this.real = new Real(name); }
      postMessage(message) { this.real.postMessage(message); }
      set onmessage(_) {}
      close() { this.real.close(); }
    };
  },
  unlocked() {
    locks = {request: (name, options, held) => Promise.resolve().then(() => (held ?? options)({name}))};
  },
};

let store, log, sent = [];
// The worker the owner is given: the shipped one, with each message it is posted noted. Where
// a case asks, the first of one operation is held at a gate with every message posted to that
// worker behind it, until the case lets them pass; and a worker the owner ends goes on, as
// one whose end lags, until the case releases it. The owner's barrier is answered here, and
// not sent, where a case names its answer: `ok` under the seed, or the refusal `barrier`. A
// worker's failure is the engine's own `error` event, counted, and passed on unless the seed
// is a worker that fails without a word.
function worker({path, seed, lag, barrier, busy}) {
  const real = new Worker(new URL(path, location.href), {type: 'module'});
  let behind, last;
  // What the worker says reaches the owner in the order it was said, behind any of it held.
  const held = run => {
    const hold = stalled() ? sleep(stall.ms) : last;
    if (!hold) return run();
    const mine = last = Promise.all([last, hold]).then(run).finally(() => { if (last === mine) last = undefined; });
  };
  const mine = log, ops = new Map(), own = [], port = {
    onmessage: null,
    onerror: null,
    postMessage(message, transfer = []) {
      mine.posted.push(message.op);
      own.push(message.op);
      ops.set(message.id, message.op);
      mine.at[message.op] ??= stamp();
      // Every open answered `Busy` at once, where a case counts the opens of one grant.
      if (busy && message.op === 'open') return void queueMicrotask(() => port.onmessage({data: {id: message.id, ok: false, refusal: {kind: 'Busy'}}}));
      if ((barrier || seed === 'barrierless') && message.op === 'commit' && message.strict && message.bytes.byteLength === 4) {
        const reply = barrier ? {ok: false, refusal: {kind: barrier}} : {ok: true, value: null};
        return void queueMicrotask(() => port.onmessage({data: {id: message.id, ...reply}}));
      }
      const send = () => real.postMessage(message, transfer);
      if (behind) behind.push(send);
      else if (mine.gate === message.op) {
        behind = [send];
        mine.gate = `${message.op} reached`;
        mine.pass = () => {
          for (const each of behind) each();
          behind = undefined;
        };
      } else send();
    },
    terminate() {
      mine.ended.push(stamp());
      if (lag) mine.release = () => real.terminate();
      else if (stalled()) setTimeout(() => real.terminate(), stall.ms);
      else real.terminate();
    },
  };
  real.onmessage = event => held(() => {
    if (event.data.loose) mine.loose += event.data.loose;
    if (event.data.id === undefined) return;
    mine.answered.push(ops.get(event.data.id));
    port.onmessage?.(event);
  });
  real.onerror = event => {
    event.preventDefault();
    held(() => {
      mine.failed++;
      if (seed !== 'mute') port.onerror?.(event);
    });
  };
  mine.real = real;
  mine.workers.push(own);
  return port;
}

window.rig = {
  shown: () => [shown, performance.getEntriesByType('navigation')[0]?.notRestoredReasons ?? null],
  signal(name) {
    const fire = (target, type, init) => target.dispatchEvent(type.startsWith('page') ? new PageTransitionEvent(type, init) : new Event(type));
    switch (name) {
      case 'hide': Object.assign(seen, {visible: false, focused: false}); fire(window, 'blur'); fire(document, 'visibilitychange'); break;
      case 'show': seen.visible = true; fire(document, 'visibilitychange'); break;
      // The page can be seen and its event has not come: a timer that runs here runs before it.
      case 'seen': seen.visible = true; break;
      case 'focus': Object.assign(seen, {visible: true, focused: true}); fire(document, 'visibilitychange'); fire(window, 'focus'); break;
      case 'blur': seen.focused = false; fire(window, 'blur'); break;
      case 'freeze': case 'resume': fire(document, name); break;
      case 'cache': fire(window, 'pagehide', {persisted: true}); break;
      case 'restore': fire(window, 'pageshow', {persisted: true}); break;
      default: throw Error(`no signal ${name}`);
    }
    return stamp();
  },
  // An owner over a store: `module` is the owner's, sound or the stub, and the rest its options.
  // `gate` holds the first of that operation from the owner's first worker on.
  async start(name, {module = '/owner.mjs', path = '/worker.mjs', seed, lag, slow, barrier, busy, gate, ...options} = {}) {
    seeds[seed]?.();
    const mine = log = {posted: [], answered: [], workers: [], at: {}, ended: [], events: [], said: [], asked: [], got: [], failed: 0, loose: 0, gate};
    sent = [];
    const {owner} = await import(module);
    store = owner(name, () => worker({path, seed, lag, barrier, busy}), {...options,
      ...(slow && {options: {sliceBytes: 4096, freezeBytes: 256n, levelRatio: 8n, backpressureBytes: 8n << 20n}}),
      change: ({owned, opened, refusal, unflushed}) => mine.events.push({owned, at: stamp(), made: opened?.made, fresh: opened?.fresh, storage: opened?.storage, refusal: refusal?.kind, unflushed})});
  },
  // `workers` are the operations each worker the owner started was posted, and `answered` the operations replied to.
  // `said`, `asked` and `failed` are above; `destroyed` is how `destroys` was answered.
  log: () => ({posted: log.posted, answered: log.answered, workers: log.workers, at: log.at, ended: log.ended, events: log.events, gate: log.gate, loose: log.loose,
    said: log.said, asked: log.asked, got: log.got, failed: log.failed, destroyed: log.destroyed}),
  after,
  // Waits until the page's last word is `owned`, and says whether it came: false where a
  // grant was refused, and null where `ms` ended a wait that hung.
  async until(owned, ms) {
    for (const end = performance.now() + ms; performance.now() < end; await sleep(5)) {
      const last = log.events.at(-1);
      if (last && last.owned === owned && !last.refusal) return true;
      if (owned && last?.refusal) return false;
    }
    return null;
  },
  gate(op) { log.gate = op; },
  pass() { log.gate = undefined; log.pass(); },
  // Ends the worker behind the owner's back: it answers nothing more and says nothing.
  kill() { log.real.terminate(); },
  // Ends, for the engine, the worker whose end lagged.
  release() { log.release(); },
  // Ends a worker `bare` kept, and its lease with it.
  drop() { window.kept.port.terminate(); },
  // Every message an owner posts on the store's channel from here on, this page's included.
  listen(title) {
    window.heard = [];
    window.listening = new Channel(title);
    window.listening.onmessage = event => window.heard.push(event.data);
  },
  heard: () => window.heard,
  put: async (first, rows = 1, strict = true) => kind(await store.call('commit', {bytes: batch(first, rows), strict})),
  // Posts batches with no wait between them; `sent` then says how each was answered.
  post(first, count, rows, strict = true) {
    for (let i = 0; i < count; i++) {
      const entry = {first: first + i * rows, answer: 'pending'};
      sent.push(entry);
      store.call('commit', {bytes: batch(entry.first, rows), strict}).then(reply => { entry.answer = kind(reply); });
    }
  },
  sent: () => sent,
  async has(keys) {
    const began = performance.now(), found = [];
    for (const key of keys) {
      const reply = await store.call('get', {bytes: keyFor(key)});
      found.push(reply.ok ? reply.value !== null && reply.value !== undefined : kind(reply));
    }
    return {found, ms: performance.now() - began};
  },
  call: async (op, fields) => kind(await store.call(op, fields)),
  // A request whose reply may never come: `sent` says how it was answered.
  owe(op) {
    const entry = {op, answer: 'pending'};
    sent.push(entry);
    store.call(op).then(reply => { entry.answer = kind(reply); });
  },
  destroy: async () => kind(await store.destroy()),
  // A destroy whose reply may never come: the log says how it was answered.
  destroys() {
    const mine = log;
    mine.destroyed = 'pending';
    store.destroy().then(reply => { mine.destroyed = kind(reply); });
  },
  end: () => store.end(),
  locks: async name => {
    const {held: has, pending} = await held.query();
    return {held: has.filter(lock => lock.name === name).length, pending: pending.filter(lock => lock.name === name).length};
  },
  // The engine's clock: for each of `count` new names, a new worker timed from its start
  // over the open that makes the store, a close and, where `whole`, a second open and its
  // close; and where `whole` a second worker, over its open of the store that is there, a
  // close and a destroy.
  async clock(name, path, count, whole) {
    const times = {made: [], close: [], again: [], open: [], destroy: []};
    for (let i = 0; i < count; i++) {
      for (const ops of whole ? [['made', 'close', 'again', 'close'], ['open', 'close', 'destroy']] : [['made', 'close']]) {
        let began = performance.now(), id = 0;
        const port = new Worker(new URL(path, location.href), {type: 'module'});
        for (const as of ops) {
          const op = as === 'close' || as === 'destroy' ? as : 'open', reply = await new Promise(resolve => {
            port.onmessage = ({data}) => data.id === id && resolve(data);
            port.postMessage({id: ++id, op, name: `${name}-${i}`, epoch: 1n});
          });
          if (!reply.ok) throw Error(`the clock's ${op} was answered ${kind(reply)}`);
          times[as].push(performance.now() - began);
          began = performance.now();
        }
        port.terminate();
      }
    }
    return times;
  },
  // A worker with no owner: an open's answer, and the order of its calls where the worker records it.
  async bare(name, path, epoch = 1, keep = false) {
    const port = new Worker(new URL(path, location.href), {type: 'module'});
    const ask = message => new Promise(resolve => {
      port.addEventListener('message', function heard({data}) {
        if (data.id !== message.id) return;
        port.removeEventListener('message', heard);
        resolve(data);
      });
      port.postMessage(message);
    });
    const began = performance.now(), reply = await ask({id: 1, op: 'open', name, epoch: BigInt(epoch)});
    const ms = performance.now() - began;
    const order = path.includes('seed=order') ? (await ask({id: 2, op: 'order'})).value : null;
    if (keep) window.kept = {port, ask};
    else port.terminate();
    return {answer: kind(reply), reason: reply.refusal?.reason, storage: reply.value?.storage, made: reply.value?.made, order, ms};
  },
  // A worker kept across a close: its first open, and its second behind the close.
  async reopen(name, path) {
    const port = new Worker(new URL(path, location.href), {type: 'module'});
    let serial = 0;
    const ask = (op, fields) => new Promise(resolve => {
      const id = ++serial;
      port.addEventListener('message', function heard({data}) {
        if (data.id !== id) return;
        port.removeEventListener('message', heard);
        resolve(data);
      });
      port.postMessage({id, op, ...fields});
    });
    const timed = async () => {
      const began = performance.now(), reply = await ask('open', {name, epoch: 1n});
      if (reply.ok) await ask('close');
      return [kind(reply), performance.now() - began, reply.refusal?.reason];
    };
    window.kept = timed;
    return {cold: await timed(), warm: await timed()};
  },
  again: () => window.kept(),
};
if (query.has('auto')) window.rig.start(query.get('auto'), JSON.parse(query.get('options') ?? '{}'));
