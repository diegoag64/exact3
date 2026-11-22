// The owner's explorer (INTERFACE.md, "The owner in the page"; LLP 1172.026.004.001 §1): the
// shipped owner's text under a platform this file owns, every order of what is pending against
// every event a platform can deliver, to a bound. `load` binds the platform's names around the
// text, so the module is run as it is shipped and reaches nothing of the test's process.
//
// What it does not model is said in `owner-explorer.test.mjs`, beside the bounds.
const NAMES = ['BroadcastChannel', 'document', 'window', 'navigator', 'performance', 'setTimeout', 'clearTimeout'];
const EXPORT = 'export function owner(';
export function load(text) {
  const found = text.split(EXPORT).length - 1;
  if (found !== 1) throw Error(`the owner's text holds "${EXPORT}" ${found} times, where the explorer binds it once`);
  return new Function(...NAMES, `${text.replace(EXPORT, () => 'function owner(')}\nreturn owner;`);
}
export const BOUNDS = {grace: 5000, closing: 300, opening: 120, silent: 1000};
const tick = () => new Promise(resolve => setImmediate(resolve));
// A promise the owner left rejected with no handler is a throw of the owner's.
let unhandled = () => {};
process.on('unhandledRejection', error => unhandled(error));

// One world: the pages of `shapes`, each with an owner over the one store. `memory` names the
// workers whose open says the store is their memory (`A0`: page A's first), `slow` the clock
// time an open takes, `throws` what throws once: the first `start` or the first `change`.
export function world(make, {pages: shapes, bounds = BOUNDS, events = 0, faults = 0, late = 1, slow = 0, memory = [], throws} = {}) {
  let now = 0, serial = 0;
  const bad = [], things = [], pages = [], destroyed = [], marks = new Set();
  const lock = {held: null, queue: []}, store = {lease: null, fresh: true}, left = {events, faults, late};
  const refuse = (law, text) => bad.push(`${law}: ${text}`);
  const guard = (where, run) => { try { return run(); } catch (error) { refuse('the owner throws', `${where}: ${error.message}`); } };
  unhandled = error => refuse('the owner throws', `a promise of the owner's was rejected and not handled: ${error?.message}`);
  const snapshot = () => ({held: lock.held ? [{name: lock.title}] : [], pending: lock.queue.map(() => ({name: lock.title}))});
  const release = request => {
    if (lock.held === request) lock.held = null;
    request.state = 'released';
  };
  // The lock's callback, run in its page: the lock is held until its promise settles.
  function enter(request) {
    request.state = 'running';
    let result;
    try { result = request.callback({name: lock.title, mode: 'exclusive'}); } catch (error) { return void (release(request), request.reject(error)); }
    Promise.resolve(result).then(value => (release(request), request.resolve(value)), error => (release(request), request.reject(error)));
  }

  function page(shape, index) {
    const p = {name: 'ABC'[index], life: 'running', visible: shape.visible ?? true, focused: !!shape.focused, heard: new Map(), timers: new Map(),
      channels: new Set(), workers: [], words: [], calls: [], asked: false, threw: false, streak: 0};
    const target = kind => ({
      addEventListener: (type, listener) => p.heard.set(`${kind}:${type}`, [...(p.heard.get(`${kind}:${type}`) ?? []), listener]),
      removeEventListener: (type, listener) => p.heard.set(`${kind}:${type}`, (p.heard.get(`${kind}:${type}`) ?? []).filter(each => each !== listener)),
    });
    class BroadcastChannel {
      constructor() { p.channels.add(this); }
      postMessage(data) {
        if (!p.channels.has(this)) throw new DOMException('the channel is closed', 'InvalidStateError');
        if (p.ending || p.over) refuse('an ended owner asks for nothing', 'an owner that was ending or ended posted on the channel');
        // A page has at most two messages waiting: a third says nothing the two do not.
        for (const q of pages) if (q !== p && things.filter(thing => thing.channel && thing.page === q).length < 2) for (const channel of q.channels) things.push({id: ++serial, page: q, key: `${q.name}:heard`, channel, due: now, run: () => (q.asked = true, channel.onmessage?.({data}))});
      }
      close() {
        p.channels.delete(this);
        for (let at = things.length; at--;) if (things[at].channel === this) things.splice(at, 1);
      }
    }
    const locks = {
      request(title, options, callback) {
        const request = {page: p, callback, state: 'queued', id: ++serial};
        const promise = new Promise((resolve, reject) => Object.assign(request, {resolve, reject}));
        if (p.ending || p.over) refuse('an ended owner asks for nothing', 'an owner that was ending or ended asked for the lock');
        if (lock.queue.some(each => each.page === p)) refuse('one request', 'a page asked for the lock with a request of its own pending');
        options.signal?.addEventListener('abort', () => {
          if (request.state !== 'queued') return;
          request.state = 'aborted';
          lock.queue.splice(lock.queue.indexOf(request), 1);
          request.reject(new DOMException('the request was given up', 'AbortError'));
        });
        lock.title = title;
        lock.queue.push(request);
        return promise;
      },
      // Answered later, with the queue as it stood when it was asked or as it stands then.
      query() {
        const asked = snapshot();
        return new Promise(resolve => things.push({id: ++serial, page: p, key: `${p.name}:query`, due: now, run: () => resolve(asked), asked, later: () => resolve(snapshot())}));
      },
    };
    const platform = {
      BroadcastChannel,
      document: {...target('document'), hasFocus: () => p.focused, get visibilityState() { return p.visible ? 'visible' : 'hidden'; }},
      window: target('window'),
      navigator: {locks},
      performance: {now: () => now},
      setTimeout(run, ms = 0, ...args) {
        const id = ++serial, level = Math.log2(ms / bounds.opening);
        // A wait of `opening`, doubled, is armed behind each open that gave no answer: `streak`
        // follows the owner's count of them, which nothing else on the platform shows.
        if (Number.isInteger(level) && level >= 0) p.streak = level + 1;
        p.timers.set(id, {id, ms, due: now + ms, run: () => run(...args)});
        return id;
      },
      clearTimeout: id => void p.timers.delete(id),
    };
    function start() {
      if (throws === 'start' && !p.threw) throw Error((p.threw = true, 'the worker did not start'));
      const w = {page: p, alive: true, queue: [], held: null, loose: 0, memory: memory.includes(`${p.name}${p.workers.length}`), answered: new Set(), posted: 0, opens: 0};
      w.port = {
        onmessage: null,
        onerror: null,
        postMessage(message) {
          w.posted++;
          w.last = message.id;
          if (!w.alive) return;
          // A grant sends its open again each 50 ms while `opening` has not passed.
          if (message.op === 'open' && ++w.opens > Math.ceil(bounds.opening / 50)) refuse('an open is sent again within its bound', `a grant posted ${w.opens} opens, where one for each 50 ms begun of its bound is ${Math.ceil(bounds.opening / 50)}`);
          if (message.op === 'close' && w.loose && !p.destroying) refuse('a yield is its barrier', 'a close was posted over a relaxed commit behind no strict commit that was acknowledged');
          if (message.op === 'commit' && !message.strict) w.loose = message.id;
          w.queue.push({...message, seq: ++serial, due: now + (message.op === 'open' ? slow : 0)});
        },
        terminate() {
          w.alive = false;
          w.queue.length = 0;
        },
      };
      p.workers.push(w);
      return w.port;
    }
    // The page's own `change`: the words alternate, and a loss says `unflushed` exactly where
    // a relaxed commit posted under the grant is behind no strict commit that was acknowledged.
    function change(word) {
      const owned = p.words.at(-1)?.owned === true, threw = throws === 'change' && !p.threw;
      if (p.over) refuse('an ended owner asks for nothing', 'an owner that had ended told its page a word');
      if (word.owned) {
        if (owned) refuse('a page is told the truth', 'a page was told a grant under a grant');
        p.granted = p.workers.at(-1);
        p.memory = word.opened?.storage === 'memory';
        marks.add(p.memory ? 'a memory grant' : pages.some(q => q !== p && q.words.some(each => each.owned)) ? 'a handover' : 'a grant');
      } else if (owned) {
        if (word.refusal) refuse('a page is told the truth', 'a grant\'s loss carried a refusal');
        if (!!word.unflushed !== !!p.granted.loose) {
          refuse('a page is told the truth', word.unflushed ? 'a loss said unflushed where every relaxed commit was behind an acknowledged strict one' : 'a loss said nothing of a relaxed commit behind no strict commit that was acknowledged');
        }
        p.memory = false;
        marks.add(word.unflushed ? 'a loss that says unflushed' : 'a plain loss');
      } else if (!word.refusal) refuse('a page is told the truth', 'a page was told a loss with no grant');
      if (word.refusal) marks.add(`a grant refused as ${word.refusal.kind}`);
      p.words.push({owned: word.owned, refusal: word.refusal?.kind, unflushed: word.unflushed});
      if (threw) throw Error((p.threw = true, 'the page\'s change threw'));
    }
    p.platform = platform;
    p.begin = () => guard('owner()', () => { p.api = make(...NAMES.map(name => platform[name]))('model', start, {...bounds, change}); });
    return p;
  }

  // The store's worker, as the interface says it answers: one holder of file 0, the lease.
  function respond(w, message) {
    const ok = value => ({ok: true, value}), no = kind => ({ok: false, refusal: {kind}});
    switch (message.op) {
      case 'open':
        if (w.held) return no('Busy');
        if (w.memory) return ok({storage: w.held = 'memory', fresh: true, made: 0});
        if (store.lease) return no('Busy');
        store.lease = w;
        return ok({storage: w.held = 'opfs', fresh: [store.fresh, store.fresh = false][0], made: 0});
      case 'close':
        if (store.lease === w) store.lease = null;
        w.held = null;
        return ok(null);
      case 'destroy':
        if (w.held) refuse('destroy', 'a destroy was posted to a worker that holds the store open, which can only answer Busy');
        if (w.held || store.lease) return no('Busy');
        store.fresh = true;
        destroyed.push({page: w.page, locked: lock.held?.page === w.page && lock.held.state === 'running'});
        return ok(null);
      default: return w.held ? ok(null) : no('Closed');
    }
  }
  // A request answered, or one of the three faults at it: refused, the worker failed with an
  // `error` event, or silent from here on.
  function answer(w, fault) {
    if (fault === 'silent') return void (w.silent = true);
    if (fault === 'failed') return void (w.silent = true, guard('onerror', () => w.port.onerror?.({message: 'the model failed it'})));
    const message = w.queue.shift();
    if (message.op === 'open') w.page.streak = 0;
    const reply = fault ? {ok: false, refusal: {kind: {open: 'UnsupportedFormat', commit: 'Busy'}[message.op] ?? 'HostFailure'}} : respond(w, message);
    w.answered.add(message.id);
    if (reply.ok && message.op === 'commit' && message.strict && message.id > w.loose) w.loose = 0;
    guard('onmessage', () => w.port.onmessage?.({data: {id: message.id, ...reply}}));
  }

  const fire = (p, key, event = {}) => { for (const listener of [...(p.heard.get(key) ?? [])]) guard(key, () => listener(event)); };
  function commit(p, strict) {
    const counts = p.workers.map(w => w.posted);
    const promise = guard('call', () => p.api.call('commit', {bytes: new Uint8Array(8), strict}));
    const worker = p.workers.find((w, at) => w.posted !== counts[at]) ?? null, call = {worker, id: worker?.last};
    p.calls.push(call);
    promise?.then(reply => {
      call.reply = reply;
      const not = reply?.refusal?.kind === 'NotOwner';
      marks.add(not ? 'a call refused as NotOwner' : reply?.unknown ? 'a reply that is unknown' : 'a call answered');
      if (not !== !worker) refuse('a page is told the truth', not ? 'a request answered NotOwner was posted' : 'a request that was not posted was not answered NotOwner');
      if (worker && !!reply?.unknown === worker.answered.has(call.id)) refuse('a page is told the truth', reply?.unknown ? 'a request the worker answered was told as unknown' : 'a reply owed at a worker\'s end was not told as unknown');
    }, error => refuse('the owner throws', `call() was rejected: ${error.message}`));
  }
  // `destroy()` and `end()`: what was promised, and that the owner is ended behind each.
  function ends(p, name) {
    const memory = p.memory, mine = p[name === 'end' ? 'ending' : 'destroying'] = {settled: false};
    const promise = guard(name, () => p.api[name]());
    Promise.resolve(promise).then(reply => {
      mine.settled = true;
      marks.add(name === 'end' ? 'an end' : `a destroy answered ${reply?.ok ? 'ok' : reply?.unknown ? 'as unknown' : reply?.refusal?.kind}`);
      if (name === 'destroy' && reply?.refusal?.kind === 'NotOwner') return void (p.destroying = undefined);
      if (name === 'destroy' && reply?.ok && !memory && !destroyed.some(each => each.page === p && each.locked)) refuse('destroy', 'a destroy was answered ok and no worker of the page destroyed the store under the lock');
      if (name === 'destroy' && !reply?.ok && !reply?.unknown && !reply?.refusal) refuse('destroy', `a destroy was answered ${JSON.stringify(reply)}`);
      p.over = true;
    }, error => (mine.settled = true, p.over = true, refuse('the owner throws', `${name}() was rejected: ${error.message}`)));
  }
  // The events a platform can deliver to a page, and the calls a page can make: at most one
  // page focused, and a focused page visible.
  function happenings(p) {
    const list = [], add = (key, run) => list.push({key: `${p.name}:${key}`, page: p, due: now, cost: 'events', run});
    const blur = () => p.focused && (p.focused = false, fire(p, 'window:blur'));
    const sight = visible => p.visible !== visible && (p.visible = visible, fire(p, 'document:visibilitychange'));
    if (p.life === 'closed') return list;
    add('closed', () => {
      Object.assign(p, {life: 'closed', visible: false, focused: false});
      for (const w of p.workers) w.port.terminate();
      lock.queue = lock.queue.filter(request => request.page !== p);
      if (lock.held?.page === p) lock.held = null;
      p.channels.clear();
      p.timers.clear();
      for (let at = things.length; at--;) if (things[at].page === p) things.splice(at, 1);
    });
    if (p.life === 'frozen') add('resume', () => (p.life = 'running', fire(p, 'document:resume')));
    if (p.life === 'cached') add('pageshow', () => (p.life = 'running', fire(p, 'window:pageshow', {persisted: true}), sight(true)));
    if (p.life !== 'running') return list;
    if (!p.visible) add('shown', () => sight(true));
    if (!p.visible) add('freeze', () => (fire(p, 'document:freeze'), p.life = 'frozen'));
    if (p.visible) add('hidden', () => (blur(), sight(false)));
    if (p.visible && !pages.some(each => each.focused)) add('focus', () => (p.focused = true, fire(p, 'window:focus')));
    if (p.focused) add('blur', blur);
    add('pagehide', () => (blur(), fire(p, 'window:pagehide', {persisted: true}), sight(false), p.life = 'cached'));
    if (!p.api) return list;
    add('relaxed', () => commit(p, false));
    add('strict', () => commit(p, true));
    if (!p.destroying) add('destroy', () => ends(p, 'destroy'));
    if (!p.ending) add('end', () => ends(p, 'end'));
    return list;
  }

  // Every step that can be taken now. A page that is frozen or cached runs nothing.
  function enabled(budget = left) {
    const list = [];
    const head = lock.queue[0];
    if (!lock.held && head) {
      list.push({key: 'lock:grant', due: now, seq: head.id, run: () => {
        lock.held = lock.queue.shift();
        lock.held.state = 'granted';
        if (lock.held.page.life === 'running') enter(lock.held);
      }});
    }
    if (store.lease && !store.lease.alive) list.push({key: 'lease:freed', due: now, seq: 0, run: () => { store.lease = null; }});
    const first = new Set();
    for (const thing of things) {
      if (thing.page.life !== 'running' || first.has(thing.key)) continue;
      first.add(thing.key);
      const take = run => () => (things.splice(things.indexOf(thing), 1), run());
      list.push({key: thing.key, page: thing.page, due: thing.due, seq: thing.id, run: take(thing.run)});
      if (thing.asked && JSON.stringify(thing.asked) !== JSON.stringify(snapshot())) list.push({key: `${thing.key}!later`, page: thing.page, due: thing.due, seq: thing.id, extra: true, run: take(thing.later)});
    }
    for (const p of pages) {
      if (p.life !== 'running') continue;
      const timer = [...p.timers.values()].sort((a, b) => a.due - b.due || a.id - b.id)[0];
      // A timer that runs ahead of a reply its page's worker owes is a late reply: `late` of them.
      const owed = p.workers.some(w => w.alive && !w.silent && w.queue.length);
      if (timer && (!owed || budget.late > 0)) list.push({key: `${p.name}:timer:${timer.ms}`, page: p, due: timer.due, seq: timer.id, cost: owed ? 'late' : undefined, run: () => (p.timers.delete(timer.id), guard('a timer', timer.run))});
      for (const w of p.workers) {
        if (!w.alive || w.silent || !w.queue.length) continue;
        const key = `${p.name}:${w.queue[0].op}${w === p.workers.at(-1) ? '' : `#${p.workers.indexOf(w)}`}`, {due, seq} = w.queue[0];
        list.push({key: `${key}:answered`, page: p, due, seq, run: () => answer(w)});
        if (budget.faults > 0) for (const fault of ['refused', 'failed', 'silent']) list.push({key: `${key}:${fault}`, page: p, due: now, seq, cost: 'faults', run: () => answer(w, fault)});
      }
    }
    for (const p of pages) if (lock.held?.page === p && lock.held.state === 'granted' && p.life === 'running') list.push({key: `${p.name}:granted`, page: p, due: now, seq: lock.held.id, run: () => enter(lock.held)});
    if (budget.events > 0) for (const p of pages) list.push(...happenings(p));
    return list;
  }

  // What holds in every state.
  function check() {
    const owners = pages.filter(p => p.life !== 'closed' && p.words.at(-1)?.owned && !p.memory);
    if (owners.length > 1) refuse('one owner', 'two pages were told they own the store');
    const holder = store.lease?.alive && store.lease.page;
    if (holder && !(lock.held?.page === holder && lock.held.state === 'running')) refuse('one owner', 'a live worker holds the lease and its page does not hold the lock');
    for (const p of pages) {
      if (p.life === 'closed') continue;
      const holds = lock.held?.page === p, asks = lock.queue.some(request => request.page === p), live = p.workers.filter(w => w.alive);
      if (holds && lock.held.state === 'running' && !live.length) refuse('the lock follows the worker', 'a page holds the lock with no live worker');
      const still = p.life !== 'running' ? p.life : p.over ? 'ended' : null;
      const kept = still === 'ended' ? live : live.filter(w => w.held !== 'memory');
      if (still) for (const [what, has] of [['the lock', holds], ['a request for the lock', asks], ['a worker', kept.length], ['a timer', p.timers.size]]) if (has) refuse('the lock follows the worker', `a page that is ${still} holds ${what}`);
      if (p.calls.some(call => call.worker && !call.worker.alive && !call.reply)) refuse('nothing hangs', 'a reply owed at a worker\'s end was not answered');
      if ([...p.timers.values()].filter(timer => timer.ms === bounds.grace).length > 1) refuse('one grace', 'a page holds two timers of the grace');
    }
  }
  // What holds once everything pending has happened.
  function rest() {
    for (const p of pages) {
      if (p.life !== 'running') continue;
      const last = p.words.at(-1);
      if (p.visible && p.focused && !p.ending && !p.destroying && !last?.owned && last?.refusal !== 'UnsupportedFormat') {
        refuse('the store follows the focus', `a page that is visible and focused came to rest without the store, told ${last ? JSON.stringify(last) : 'nothing'}`);
      }
      for (const name of ['ending', 'destroying']) if (p[name] && !p[name].settled) refuse('nothing hangs', `${name === 'ending' ? 'end()' : 'destroy()'} did not settle`);
    }
  }

  async function take(step) {
    if (step.cost && left[step.cost] !== Infinity) left[step.cost]--;
    now = Math.max(now, step.due);
    step.run();
    await tick();
    check();
  }
  // The state, as far as the platform and the checks tell states apart.
  function print() {
    return JSON.stringify([left, lock.held && [lock.held.page.name, lock.held.state], lock.queue.map(request => request.page.name),
      store.lease && [store.lease.page.name, store.lease.alive], store.fresh, destroyed.length,
      things.map(thing => [thing.key, thing.asked]),
      pages.map(p => [p.life, p.visible, p.focused, p.asked, p.threw, p.streak, p.over, p.ending?.settled, p.destroying?.settled, p.words.at(-1), p.channels.size,
        [...p.heard.values()].reduce((sum, list) => sum + list.length, 0),
        [...p.timers.values()].sort((a, b) => a.due - b.due || a.id - b.id).map(timer => [timer.ms, Math.max(0, timer.due - now)]),
        p.workers.filter(w => w.alive).map(w => [w.held, !!w.loose, w.silent, w.memory, w.queue.map(message => [message.op, message.strict, Math.max(0, message.due - now)]), w === p.granted]),
        p.calls.filter(call => call.worker && !call.reply).length])]);
  }
  return {
    bad, marks, enabled, take, print, rest,
    async begin() {
      for (const [index, shape] of shapes.entries()) pages.push(page(shape, index));
      for (const p of pages) p.begin();
      await tick();
      check();
    },
    // Lets everything pending happen with no further event, the earliest due first, and says
    // whether it came to rest within `most` steps.
    async settle(most = 400) {
      for (let steps = 0; steps < most; steps++) {
        const all = enabled({events: 0, faults: 0, late: Infinity}).filter(step => !step.extra).sort((a, b) => a.due - b.due || a.seq - b.seq), next = all[0];
        if (!next) return void rest();
        // Nothing is left but an owner's grace: no page that has the focus is waiting for it.
        if (all.every(step => step.key.endsWith(`:timer:${bounds.grace}`)) && pages.some(p => p.focused && lock.queue.some(request => request.page === p))) {
          return void refuse('the store follows the focus', 'a page with the focus waits for the grace of an owner that was asked');
        }
        await take(next);
        if (bad.length) return;
      }
      refuse('the store follows the focus', `the pages did not come to rest in ${most} steps: the store, or a request for it, goes round without end`);
    },
  };
}

// Runs `keys` from the beginning; the world, and the keys taken before a law was broken.
async function replay(make, scenario, keys, through) {
  const w = world(make, scenario);
  await w.begin();
  let taken = 0;
  for (const key of keys) {
    if (w.bad.length && !through) break;
    w.bad.length = 0;
    const step = w.enabled().find(each => each.key === key);
    if (!step) throw Error(`the explorer cannot take ${key} after ${keys.slice(0, taken).join(' ')}`);
    await w.take(step);
    taken++;
  }
  return {w, taken};
}
const law = text => text.replace(/ \(.*| in \d+ steps.*|, told .*/s, '');

// Every interleaving of `scenario` to its bounds, breadth first: each state reached is let come
// to rest once, and extended by every enabled step while its depth is under `depth`. Returns
// the states, the interleavings run, and for each law broken its shortest schedule.
// `through` goes on past a broken law, to find what lies behind it, and `until` ends the search
// at the first broken law it accepts.
export async function explore(make, scenario, {depth = 100, states = Infinity, through = false, until = () => false} = {}) {
  const seen = new Set(), found = new Map(), queue = [[]];
  let runs = 0, cut = 0, deepest;
  const marks = new Map();
  const record = (bad, keys) => { for (const text of bad) if (!found.has(law(text))) found.set(law(text), {text, keys}); };
  for (let at = 0; at < queue.length && seen.size < states && ![...found.values()].some(each => until(each.text)); at++) {
    const keys = queue[at];
    queue[at] = undefined;
    const {w, taken} = await replay(make, scenario, keys, through);
    runs++;
    if (w.bad.length) record(w.bad, keys.slice(0, taken));
    if (w.bad.length && !through) continue;
    w.bad.length = 0;
    const state = w.print();
    if (seen.has(state)) continue;
    seen.add(state);
    if (keys.length < depth) for (const step of w.enabled()) queue.push([...keys, step.key]);
    else (cut++, deepest ??= keys);
    await w.settle();
    if (w.bad.length) record(w.bad, [...keys, '(rest)']);
    for (const mark of w.marks) marks.set(mark, (marks.get(mark) ?? 0) + 1);
  }
  return {states: seen.size, runs, cut, deepest, whole: seen.size < states, found, marks};
}

// Walks beyond the exhaustive bound: `walks` schedules of up to `steps` steps, each step drawn
// from a generator of `seed`, an event or a fault one time in four where others are enabled.
export async function sample(make, scenario, {seed, walks, steps = 60}) {
  let state = seed >>> 0;
  const random = () => (state = (state + 0x6D2B79F5) >>> 0, ((Math.imul(state ^ state >>> 15, 1 | state) ^ state) >>> 7) / 0x2000000);
  const found = new Map();
  let taken = 0;
  for (let walk = 0; walk < walks; walk++) {
    const w = world(make, scenario), keys = [];
    await w.begin();
    for (let step = 0; step < steps && !w.bad.length; step++) {
      const all = w.enabled(), free = all.filter(each => !each.cost || each.cost === 'late'), costly = all.filter(each => each.cost && each.cost !== 'late');
      const from = !free.length || (costly.length && random() < 0.25) ? costly : free;
      if (!from.length) break;
      const next = from[Math.floor(random() * from.length)];
      keys.push(next.key);
      await w.take(next);
      taken++;
    }
    if (!w.bad.length) (keys.push('(rest)'), await w.settle());
    for (const text of w.bad) if (!found.has(law(text)) || found.get(law(text)).keys.length > keys.length) found.set(law(text), {text, keys: [...keys]});
  }
  return {walks, taken, found};
}
