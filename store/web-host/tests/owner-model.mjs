// The owner's explorer (INTERFACE.md, "The owner in the page"; LLP 1172.026.004.001 §1): the
// shipped owner's text under a platform this file owns, every order of what is pending against
// every event a platform can deliver, to a bound. `load` binds the platform's names around the
// text, so the module is run as it is shipped and reaches nothing of the test's process.
//
// What it does not model is said in `owner-explorer.test.mjs`, beside the bounds.
const NAMES = ['BroadcastChannel', 'document', 'window', 'navigator', 'performance', 'setTimeout', 'clearTimeout', 'reportError'];
const EXPORT = 'export function owner(';
export function load(text) {
  const found = text.split(EXPORT).length - 1;
  if (found !== 1) throw Error(`the owner's text holds "${EXPORT}" ${found} times, where the explorer binds it once`);
  return new Function(...NAMES, `${text.replace(EXPORT, () => 'function owner(')}\nreturn owner;`);
}
export const BOUNDS = {grace: 5000, closing: 300, opening: 120, silent: 1000};
const tick = () => new Promise(resolve => process.nextTick(resolve));
// A promise the owner left rejected with no handler is a throw of the owner's. Under a test
// runner that fails the test at such a promise itself, that failure is the refusal.
let unhandled = () => {};
process.on('unhandledRejection', error => unhandled(error));

// One world: the pages of `shapes`, each with an owner over the one store. `memory` names the
// workers whose open says the store is their memory (`A0`: page A's first), `slow` the clock
// time an open takes, `throws` which of a page's calls of `start` and of `change` throw
// (`{start: [2]}`: each page's second), which of a page's barriers its worker's `postMessage`
// throws at (`{barrier: [1]}`) and whether the platform's `reportError` throws or is
// missing (`{report: 'throws'}`), `refusals` the kinds a refused open is answered with, and
// `without` the steps a generator is crippled of, by a part of their key.
export const REFUSALS = ['UnsupportedFormat', 'HostFailure', 'Full', 'CannotRecover', 'NotAByteStore'];
export function world(make, {pages: shapes, bounds = BOUNDS, events = 0, faults = 0, late = 1, slow = 0, memory = [], throws = {}, refusals = ['UnsupportedFormat'], without = []} = {}) {
  let now = 0, serial = 0, during = '';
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
  const waits = p => lock.queue.some(request => request.page === p) || (lock.held?.page === p && lock.held.state === 'granted');
  // The lock's callback, run in its page, a step after the manager's grant: the lock is held
  // until its promise settles. A request the manager has granted can no longer be given up.
  function enter(request) {
    request.state = 'running';
    let result;
    try { result = request.callback({name: lock.title, mode: 'exclusive'}); } catch (error) { return void (release(request), request.reject(error)); }
    Promise.resolve(result).then(value => (release(request), request.resolve(value)), error => (release(request), request.reject(error)));
  }

  function page(shape, index) {
    const p = {name: 'ABC'[index], life: 'running', visible: shape.visible ?? true, focused: !!shape.focused, heard: new Map(), timers: new Map(),
      channels: new Set(), workers: [], words: [], calls: [], asked: false, starts: 0, changes: 0, barriers: 0, thrown: 0, reported: 0, streak: 0, row: 0};
    const target = kind => ({
      addEventListener: (type, listener) => p.heard.set(`${kind}:${type}`, [...(p.heard.get(`${kind}:${type}`) ?? []), listener]),
      removeEventListener: (type, listener) => p.heard.set(`${kind}:${type}`, (p.heard.get(`${kind}:${type}`) ?? []).filter(each => each !== listener)),
    });
    class BroadcastChannel {
      constructor() { p.channels.add(this); }
      postMessage(data) {
        if (!p.channels.has(this)) throw new DOMException('the channel is closed', 'InvalidStateError');
        if (p.ending || p.over) refuse('an ended owner asks for nothing', 'an owner that was ending or ended posted on the channel');
        // Each message says what its page is to the store now.
        if (data === 'ask' && !(p.focused && p.visible && waits(p))) refuse('the channel says what a page is', `a page posted ask ${!p.focused ? 'without the focus' : !p.visible ? 'hidden' : 'with no request pending'}`);
        if (data === 'seen' && !(!p.focused && p.visible && waits(p))) refuse('the channel says what a page is', `a page posted seen ${p.focused ? 'with the focus' : !p.visible ? 'hidden' : 'with no request pending'}`);
        if (data === 'owned' && !(p.words.at(-1)?.owned && !p.memory && !(p.focused && p.visible))) refuse('the channel says what a page is', `a page posted owned ${!p.words.at(-1)?.owned ? 'without the store' : p.memory ? 'over a memory store' : 'with the focus'}`);
        // A page hears in the order of the posts, and has at most two of each word waiting: a
        // third `ask`, `seen` or `owned` says nothing the two do not.
        for (const q of pages) {
          if (q !== p) for (const channel of q.channels) if (things.filter(thing => thing.channel === channel && thing.data === data).length < 2) things.push({id: ++serial, page: q, lane: `${q.name}:heard`, key: `${q.name}:heard:${data}`, channel, data, from: p, due: now, run: () => hear(q, channel, data, p)});
        }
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
        if (p.words.at(-1)?.final && !p.words.at(-1).signal) refuse('a refusal ends the asking', 'an owner asked for the lock behind an open its worker refused, with no signal of its page between');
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
    // A throw of the page's own `change` is the page's to see, once, and nothing else is: by
    // the platform's report, or uncaught from a timer where that report throws or is missing.
    const seen = error => {
      p.reported++;
      if (error?.message !== 'the page\'s change threw') refuse('the owner throws', `the owner reported an error that is not the page's: ${error?.message}`);
    };
    const platform = {
      BroadcastChannel,
      document: {...target('document'), hasFocus: () => p.focused, get visibilityState() { return p.visible ? 'visible' : 'hidden'; }},
      window: target('window'),
      navigator: {locks},
      performance: {now: () => now},
      setTimeout(run, ms = 0, ...args) {
        // A timer of no delay holds an error for the page and nothing of the owner's: the
        // page sees it uncaught, which is taken here where the timer is armed.
        if (!ms) {
          try { run(...args); } catch (error) { return void seen(error); }
          return void refuse('the owner throws', 'a timer of no delay threw nothing for its page to see');
        }
        const id = ++serial, level = Math.log2(ms / bounds.opening), bound = Math.log2(ms / bounds.silent);
        // A wait of `opening`, doubled, is armed behind each open that gave no answer: `streak`
        // follows the owner's count of them, which nothing else on the platform shows, and
        // `row` is the model's own count, which the wait and the next bound are held to.
        if (Number.isInteger(level) && level >= 0) {
          p.streak = level + 1;
          if (level !== Math.min(p.row - 1, 6)) refuse('the backoff', `the wait to ask again is not \`opening\` doubled for each open in a row before the last that gave no answer (${ms} ms behind ${p.row})`);
        }
        if (Number.isInteger(bound) && bound >= 0 && bound !== Math.min(p.row, 6)) refuse('the backoff', `the bound on a reply is not \`silent\` doubled for each open in a row that gave no answer (${ms} ms behind ${p.row})`);
        p.timers.set(id, {id, ms, due: now + ms, run: () => run(...args)});
        return id;
      },
      clearTimeout: id => void p.timers.delete(id),
      reportError: throws.report === 'missing' ? undefined : error => {
        if (throws.report) throw Error('the platform\'s report threw');
        seen(error);
      },
    };
    function start() {
      if (throws.start?.includes(++p.starts)) throw Error((p.destroying || p.row++, 'the worker did not start'));
      const w = {page: p, alive: true, queue: [], held: null, loose: 0, memory: memory.includes(`${p.name}${p.workers.length}`), answered: new Set(), posted: 0, uncloned: 0, barred: 0, opens: 0};
      w.port = {
        onmessage: null,
        onerror: null,
        postMessage(message) {
          // A message that holds a function cannot be cloned, and nothing of it is posted.
          if (Object.values(message).some(value => typeof value === 'function')) throw (w.uncloned++, new DOMException('a function could not be cloned', 'DataCloneError'));
          // The owner's barrier is the one strict commit of four bytes: the page's own are of eight.
          if (message.op === 'commit' && message.strict && message.bytes.length === 4 && throws.barrier?.includes(++p.barriers)) throw (w.barred++, Error('the barrier could not be posted'));
          w.posted++;
          w.last = message.id;
          if (!w.alive) return;
          // A grant sends its open again each 50 ms while `opening` has not passed.
          if (message.op === 'open' && ++w.opens > Math.ceil(bounds.opening / 50)) refuse('an open is sent again within its bound', `a grant posted ${w.opens} opens, where one for each 50 ms begun of its bound is ${Math.ceil(bounds.opening / 50)}`);
          if (message.op === 'close' && w.loose && !p.destroying) refuse('a yield is its barrier', 'a close was posted over a relaxed commit behind no strict commit that was acknowledged');
          if (message.op === 'commit' && !message.strict) w.loose = message.id;
          if (message.op === 'open') w.open = message.id;
          w.queue.push({...message, seq: ++serial, due: now + (message.op === 'open' ? slow : 0)});
        },
        terminate() {
          // An open given up at a timer or at its worker's failure gave no answer.
          if (w.alive && !p.destroying && (/:timer:/.test(during) ? w.open && !w.answered.has(w.open) : during.endsWith(':failed'))) p.row++;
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
      const owned = p.words.at(-1)?.owned === true, threw = throws.change?.includes(++p.changes), w = p.workers.at(-1);
      if (p.over) refuse('an ended owner asks for nothing', 'an owner that had ended told its page a word');
      if (word.owned) {
        if (owned) refuse('a page is told the truth', 'a page was told a grant under a grant');
        p.granted = p.workers.at(-1);
        p.memory = word.opened?.storage === 'memory';
        const from = !p.memory && pages.find(q => q !== p && q.yielded), {by, to, how} = from?.yielded ?? {};
        marks.add(p.memory ? 'a memory grant' : !from ? 'a grant' : to === p ? `a handover to the page that ${how}` : to ? `a handover to another page than the one that ${how}` : `a handover ${by}`);
        if (from) from.yielded = undefined;
        p.yielded = undefined;
      } else if (owned) {
        if (word.refusal) refuse('a page is told the truth', 'a grant\'s loss carried a refusal');
        if (!!word.unflushed !== !!p.granted.loose) {
          refuse('a page is told the truth', word.unflushed ? 'a loss said unflushed where every relaxed commit was behind an acknowledged strict one' : 'a loss said nothing of a relaxed commit behind no strict commit that was acknowledged');
        }
        p.memory = false;
        marks.add(word.unflushed ? 'a loss that says unflushed' : 'a plain loss');
      } else if (!word.refusal) refuse('a page is told the truth', 'a page was told a loss with no grant');
      // A refusal the worker answered, but `Busy`, is the page's word at once, and ends its asking.
      if (w?.refused && word.refusal?.kind !== w.refused) refuse('a page is told the truth', `an open was refused and its page was not told that refusal (${w.refused}, and told ${JSON.stringify(word)})`);
      if (word.refusal) marks.add(`a grant refused as ${word.refusal.kind}${w?.refused ? ' by its worker' : ''}`);
      if (word.refusal?.kind === 'Busy') p.row = p.streak = 0;
      p.words.push({owned: word.owned, refusal: word.refusal?.kind, unflushed: word.unflushed, final: !!w?.refused});
      if (w) w.refused = undefined;
      if (threw) throw Error((p.thrown++, 'the page\'s change threw'));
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
        destroyed.push({page: w.page, at: serial, locked: lock.held?.page === w.page && lock.held.state === 'running'});
        return ok(null);
      default: return w.held ? ok(null) : no('Closed');
    }
  }
  // A request answered, or one of the three faults at it: refused, as an open is with each
  // kind of `refusals`, the worker failed with an `error` event, which it can be with nothing
  // owed too, or silent from here on.
  function answer(w, fault, kind) {
    if (fault === 'silent') return void (w.silent = true);
    if (fault === 'failed') return void (w.silent = true, w.page.destroying && !w.queue.length && (w.page.destroying.failed = true), guard('onerror', () => w.port.onerror?.({message: 'the model failed it'})));
    const message = w.queue.shift();
    const reply = fault ? {ok: false, refusal: {kind: kind ?? (message.op === 'commit' ? 'Busy' : 'HostFailure')}} : respond(w, message);
    if (message.op === 'open' && reply.refusal?.kind !== 'Busy') (w.page.row = w.page.streak = 0, w.refused = reply.refusal?.kind);
    w.answered.add(message.id);
    if (reply.ok && message.op === 'commit' && message.strict && message.id > w.loose) w.loose = 0;
    guard('onmessage', () => w.port.onmessage?.({data: {id: message.id, ...reply}}));
  }
  // A yield that begins in `run` posts its barrier there, or is thrown at as it posts it: who
  // it was to, and by what. One to a page heard, by its `ask` or with `seen` its word that it
  // can be seen and has no focus.
  function yielding(q, by, to, run, seen) {
    const w = q && q.words.at(-1)?.owned && !q.memory && q.workers.at(-1), posted = w && w.posted + w.barred;
    run();
    if (!w || w.posted + w.barred === posted) return;
    q.yielded = {by, to, how: seen ? 'was seen' : 'asked'};
    marks.add(`a yield ${by}`);
    if (seen && q.visible) refuse('a page that can be seen has the store from one that cannot', 'an owner that can be seen yielded to a page without the focus');
    // The word was in flight while its page lost the focus, was hidden or gave up its request.
    const still = to?.life === 'running' && to.visible && waits(to);
    if (to && !(seen ? still : still && to.focused)) marks.add(seen ? 'a yield to a page seen that no longer waits in sight' : 'a yield to an ask whose page no longer waits with the focus');
  }

  // A hidden owner that hears `ask` or `seen` between its grant and its yield, its destroy or
  // its end begins its yield in that step, and on no timer.
  function hear(q, channel, data, from) {
    const owes = data !== 'owned' && !q.visible && q.words.at(-1)?.owned && !q.memory && !q.yielded && !q.destroying && !q.ending;
    q.asked = true;
    yielding(q, data === 'seen' ? 'to a page that can be seen' : 'to an ask', from, () => guard('onmessage', () => channel.onmessage?.({data})), data === 'seen');
    if (owes && !q.yielded) refuse('a page that can be seen has the store from one that cannot', `a hidden owner that heard ${data} did not begin its yield at once`);
  }
  const fire = (p, key, event = {}) => {
    if (p.words.at(-1)?.final) p.words.at(-1).signal = true;
    for (const listener of [...(p.heard.get(key) ?? [])]) guard(key, () => listener(event));
  };
  // A commit of the page's, or with `uncloned` one whose message the worker's `postMessage`
  // throws at: `tried` is the worker the owner posted to, and `worker` the one that took it.
  function commit(p, strict, uncloned) {
    const counts = p.workers.map(w => w.posted + w.uncloned);
    const promise = guard('call', () => p.api.call('commit', {bytes: new Uint8Array(8), strict, ...(uncloned && {hook() {}})}));
    const tried = p.workers.find((w, at) => w.posted + w.uncloned !== counts[at]) ?? null, worker = uncloned ? null : tried, call = {worker, id: worker?.last, lost: uncloned && !!tried};
    p.calls.push(call);
    promise?.then(reply => {
      call.reply = reply;
      const not = reply?.refusal?.kind === 'NotOwner';
      marks.add(not ? 'a call refused as NotOwner' : call.lost ? 'a call whose message could not be cloned' : reply?.unknown ? 'a reply that is unknown' : reply?.ok ? 'a call answered ok' : 'a call refused by the worker');
      if (not !== !tried) refuse('a page is told the truth', not ? 'a request answered NotOwner was posted' : 'a request that was not posted was not answered NotOwner');
      if (call.lost && !(reply?.ok === false && reply.refusal?.kind === 'HostFailure' && reply.refusal.reason)) refuse('a page is told the truth', 'a request whose message could not be cloned was not answered as the host\'s failure, with its reason');
      if (worker && !!reply?.unknown === worker.answered.has(call.id)) refuse('a page is told the truth', reply?.unknown ? 'a request the worker answered was told as unknown' : 'a reply owed at a worker\'s end was not told as unknown');
    }, error => refuse('the owner throws', `call() was rejected: ${error.message}`));
  }
  // `destroy()` and `end()`: what was promised, and that the owner is ended behind each.
  function ends(p, name) {
    const memory = p.memory, owned = p.words.at(-1)?.owned, mine = p[name === 'end' ? 'ending' : 'destroying'] = {settled: false, at: serial};
    let promise;
    yielding(name === 'end' && p, 'at an end', null, () => { promise = guard(name, () => p.api[name]()); });
    Promise.resolve(promise).then(reply => {
      mine.settled = true;
      marks.add(name === 'end' ? `an end ${owned ? 'of an owner' : 'with no store'}` : `a destroy answered ${reply?.ok ? 'ok' : reply?.unknown ? 'as unknown' : reply?.refusal?.kind}${mine.failed && reply?.refusal ? ' behind its worker\'s failure' : ''}`);
      if (name === 'destroy' && reply?.refusal?.kind === 'NotOwner') return void (p.destroying = undefined);
      if (name === 'destroy' && reply?.ok && !memory && !destroyed.some(each => each.page === p && each.locked)) refuse('destroy', 'a destroy was answered ok and no worker of the page destroyed the store under the lock');
      if (name === 'destroy' && !reply?.ok && !reply?.unknown && !reply?.refusal) refuse('destroy', `a destroy was answered ${JSON.stringify(reply)}`);
      if (mine.cut === 'between two sendings') marks.add('a destroy cut between two sendings');
      if (name === 'destroy' && mine.cut && !reply?.unknown) refuse('destroy', 'a destroy in flight at a freeze or a pagehide was not answered as unknown');
      if (name === 'destroy' && reply?.refusal && destroyed.some(each => each.page === p && each.at > mine.at)) refuse('destroy', 'a destroy was answered with a refusal and a worker of the page had destroyed the store');
      p.over = true;
    }, error => (mine.settled = true, p.over = true, refuse('the owner throws', `${name}() was rejected: ${error.message}`)));
  }
  // A page's focus ends a step after the event that takes it: `owe` leaves the `blur`, or with
  // `quiet` the end of `hasFocus()` with no event, to be delivered as anything pending is.
  function owe(q, quiet) {
    q.owes = quiet ? 'unfocused' : 'blur';
    things.push({id: ++serial, page: q, key: `${q.name}:${q.owes}`, focus: true, due: now, run: () => (q.owes = undefined, q.focused = false, quiet || (q.visible || marks.add('a blur that finds its page hidden'), fire(q, 'window:blur')))});
  }
  function settled(q) {
    q.owes = undefined;
    for (let at = things.length; at--;) if (things[at].focus && things[at].page === q) things.splice(at, 1);
  }
  // The events a platform can deliver to a page, and the calls a page can make. The focus
  // moves with the widest overlap a platform can give: the incoming page's `focus` first, so
  // that two pages read `hasFocus()` true until the outgoing page's `blur`, which always
  // comes. A page is hidden in one of four ways: behind its `blur`; with no `blur` and
  // `hasFocus()` false; with `hasFocus()` still true, until a later step ends it with no
  // event; and ahead of its `blur`, which finds it hidden. A hidden page can be told of a
  // `focus`, and is then shown with the focus or without it. A page hidden or shown can be
  // told so twice.
  function happenings(p) {
    const list = [], add = (key, run) => list.push({key: `${p.name}:${key}`, page: p, due: now, cost: 'events', run});
    const blur = quiet => (settled(p), p.focused && (p.focused = false, quiet || fire(p, 'window:blur')));
    const sight = visible => p.visible !== visible && (p.visible = visible, fire(p, 'document:visibilitychange'));
    // A destroy that has not replied when its page is frozen or cached is cut there: behind
    // a request, or in the 50 ms between two sendings of a destroy answered `Busy`.
    const cut = () => p.destroying && !p.destroying.settled && (p.destroying.cut = [...p.timers.values()].some(timer => timer.ms === 50) ? 'between two sendings' : 'behind a request');
    if (p.life === 'closed') return list;
    add('closed', () => {
      Object.assign(p, {life: 'closed', visible: false, focused: false, owes: undefined});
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
    if (!p.visible) add('shown', () => (blur(true), sight(true)));
    if (!p.visible && p.focused && !p.owes) add('shown:focused', () => sight(true));
    if (!p.visible) add('hidden:again', () => fire(p, 'document:visibilitychange'));
    if (!p.visible) add('freeze', () => (cut(), fire(p, 'document:freeze'), p.life = 'frozen'));
    if (p.visible) add('hidden', () => (blur(), sight(false)));
    if (p.visible && p.focused) add('hidden:quiet', () => (blur(true), sight(false)));
    if (p.visible && p.focused) add('hidden:focused', () => (settled(p), owe(p, true), sight(false)));
    if (p.visible && p.focused) add('hidden:early', () => (settled(p), owe(p), sight(false)));
    // A page takes the focus where it can be seen, or is told of it while it is still hidden.
    if (!p.focused) add(p.visible ? 'focus' : 'focus:hidden', () => {
      for (const q of pages) if (q !== p && q.focused && !q.owes) owe(q);
      p.focused = true;
      if (!p.visible) marks.add('a focus that finds its page hidden');
      fire(p, 'window:focus');
    });
    if (p.focused && p.visible && !p.owes) add('blur', () => blur());
    add('pagehide', () => (cut(), blur(), fire(p, 'window:pagehide', {persisted: true}), sight(false), p.life = 'cached'));
    if (!p.api) return list;
    add('relaxed', () => commit(p, false));
    add('strict', () => commit(p, true));
    add('uncloned', () => commit(p, false, true));
    if (!p.destroying) add('destroy', () => ends(p, 'destroy'));
    if (!p.ending) add('end', () => ends(p, 'end'));
    return list;
  }

  // Every step that can be taken now. A page that is frozen or cached runs nothing. With
  // `wanted`, a key that a replay takes, the events and calls are listed only where no step
  // before them has that key: the first step of a key is the same in either list.
  function enabled(budget = left, wanted) {
    const list = [];
    const head = lock.queue[0];
    if (!lock.held && head) {
      list.push({key: 'lock:grant', due: now, seq: head.id, run: () => {
        lock.held = lock.queue.shift();
        lock.held.state = 'granted';
      }});
    }
    if (store.lease && !store.lease.alive) list.push({key: 'lease:freed', due: now, seq: 0, run: () => { store.lease = null; }});
    const first = new Set();
    for (const thing of things) {
      if (thing.page.life !== 'running' || first.has(thing.lane ?? thing.key)) continue;
      first.add(thing.lane ?? thing.key);
      const take = run => () => (things.splice(things.indexOf(thing), 1), run());
      list.push({key: thing.key, page: thing.page, due: thing.due, seq: thing.id, run: take(thing.run)});
      if (thing.asked && JSON.stringify(thing.asked) !== JSON.stringify(snapshot())) list.push({key: `${thing.key}!later`, page: thing.page, due: thing.due, seq: thing.id, extra: true, run: take(thing.later)});
    }
    for (const p of pages) {
      if (p.life !== 'running') continue;
      const timer = [...p.timers.values()].sort((a, b) => a.due - b.due || a.id - b.id)[0];
      // A timer that runs ahead of a reply its page's worker owes is a late reply: `late` of them.
      const owed = p.workers.some(w => w.alive && !w.silent && w.queue.length);
      if (timer && (!owed || budget.late > 0)) list.push({key: `${p.name}:timer:${timer.ms}`, page: p, due: timer.due, seq: timer.id, cost: owed ? 'late' : undefined, run: () => (p.timers.delete(timer.id), yielding(timer.ms === bounds.grace && p, 'at the grace', null, () => guard('a timer', timer.run)))});
      for (const w of p.workers) {
        if (!w.alive || w.silent) continue;
        const name = `${p.name}:${w.queue[0]?.op ?? 'idle'}${w === p.workers.at(-1) ? '' : `#${p.workers.indexOf(w)}`}`, fault = (kind, more) => list.push({key: `${name}:${kind}${more ? `:${more}` : ''}`, page: p, due: now, seq: w.queue[0]?.seq ?? 0, cost: 'faults', run: () => answer(w, kind, more)});
        if (!w.queue.length) {
          if (budget.faults > 0) fault('failed');
          continue;
        }
        const {due, seq, op} = w.queue[0];
        list.push({key: `${name}:answered`, page: p, due, seq, run: () => answer(w)});
        if (budget.faults > 0) for (const kind of ['failed', 'silent']) fault(kind);
        if (budget.faults > 0) for (const kind of op === 'open' ? refusals : [undefined]) fault('refused', kind);
      }
    }
    for (const p of pages) if (lock.held?.page === p && lock.held.state === 'granted' && p.life === 'running') list.push({key: `${p.name}:granted`, page: p, due: now, seq: lock.held.id, run: () => enter(lock.held)});
    if (wanted && list.some(step => step.key === wanted)) return list;
    if (budget.events > 0) for (const p of pages) list.push(...happenings(p));
    return without.length ? list.filter(step => !without.some(part => step.key.includes(part))) : list;
  }

  // What holds in every state.
  function check() {
    const owners = pages.filter(p => p.life !== 'closed' && p.words.at(-1)?.owned && !p.memory);
    if (owners.length > 1) refuse('one owner', 'two pages were told they own the store');
    const holder = store.lease?.alive && store.lease.page;
    if (holder && !(lock.held?.page === holder && lock.held.state === 'running')) refuse('one owner', 'a live worker holds the lease and its page does not hold the lock');
    for (const p of pages) {
      if (p.life === 'closed') continue;
      // A lock the manager granted is the page's from its callback: until that runs, which
      // it cannot in a page that is frozen or cached, the page can give nothing up.
      const holds = lock.held?.page === p && lock.held.state === 'running', asks = lock.queue.some(request => request.page === p), live = p.workers.filter(w => w.alive);
      if (holds && !live.length) refuse('the lock follows the worker', 'a page holds the lock with no live worker');
      if (p.reported !== p.thrown) refuse('a change that throws is the page\'s to see', `a throw of the page's own change was not reported to it once (${p.thrown} thrown, ${p.reported} reported)`);
      if (p.workers.some(w => w.refused)) refuse('a page is told the truth', 'an open was refused and its page was not told that refusal');
      const still = p.life !== 'running' ? p.life : p.over ? 'ended' : null;
      const kept = still === 'ended' ? live : live.filter(w => w.held !== 'memory');
      if (still) for (const [what, has] of [['the lock', holds], ['a request for the lock', asks], ['a worker', kept.length], ['a timer', p.timers.size]]) if (has) refuse('the lock follows the worker', `a page that is ${still} holds ${what}`);
      if (p.calls.some(call => call.worker && !call.worker.alive && !call.reply)) refuse('nothing hangs', 'a reply owed at a worker\'s end was not answered');
      if (p.calls.some(call => call.lost && !call.reply)) refuse('nothing hangs', 'a request whose message could not be cloned was not answered');
      if ([...p.timers.values()].filter(timer => timer.ms === bounds.grace).length > 1) refuse('one grace', 'a page holds two timers of the grace');
    }
  }
  // What holds once everything pending has happened.
  function rest() {
    for (const p of pages) {
      if (p.life !== 'running') continue;
      const last = p.words.at(-1);
      // A page whose lock the manager granted to a page that cannot run waits for that page.
      const stuck = lock.held?.state === 'granted' && lock.held.page.life !== 'running';
      // A refusal its worker answered ends a page's asking only until a signal of the page.
      if (p.visible && p.focused && !p.ending && !p.destroying && !last?.owned && !(last?.final && !last.signal) && !stuck) {
        refuse('the store follows the focus', `a page that is visible and focused came to rest without the store, told ${last ? JSON.stringify(last) : 'nothing'}`);
      }
      const holder = lock.held?.state === 'running' && lock.held.page;
      if (p.visible && holder && !holder.visible && lock.queue.some(request => request.page === p)) refuse('a page that can be seen has the store from one that cannot', 'a page that can be seen came to rest in the lock\'s queue behind a holder that is hidden');
      for (const name of ['ending', 'destroying']) if (p[name] && !p[name].settled) refuse('nothing hangs', `${name === 'ending' ? 'end()' : 'destroy()'} did not settle`);
    }
  }

  // `checked`: the step is one a replay takes again, whose state was checked when it was reached.
  async function take(step, checked) {
    during = step.key;
    if (step.cost && left[step.cost] !== Infinity) left[step.cost]--;
    now = Math.max(now, step.due);
    step.run();
    await tick();
    if (lock.held?.state === 'granted' && !['running', 'closed'].includes(lock.held.page.life)) marks.add('a lock granted to a page that cannot run');
    if (!checked) check();
  }
  // The state, as far as the platform and the checks tell states apart.
  function print() {
    return JSON.stringify([left, lock.held && [lock.held.page.name, lock.held.state], lock.queue.map(request => request.page.name),
      store.lease && [store.lease.page.name, store.lease.alive], store.fresh, destroyed.map(each => [each.page.name, each.locked]),
      things.map(thing => [thing.key, thing.asked]),
      pages.map(p => [p.life, p.visible, p.focused, p.asked, Math.min(p.starts, Math.max(0, ...throws.start ?? [])), Math.min(p.changes, Math.max(0, ...throws.change ?? [])), Math.min(p.barriers, Math.max(0, ...throws.barrier ?? [])), p.streak, p.over, p.destroying?.failed, p.ending?.settled, p.destroying?.settled, p.words.at(-1), p.channels.size,
        [...p.heard.values()].reduce((sum, list) => sum + list.length, 0),
        [...p.timers.values()].sort((a, b) => a.due - b.due || a.id - b.id).map(timer => [timer.ms, Math.max(0, timer.due - now)]),
        p.workers.filter(w => w.alive).map(w => [w.held, w.loose ? w.queue.filter(message => message.id <= w.loose).length : -1, w.silent, w.memory, w.refused, w.queue.map(message => [message.op, message.strict, Math.max(0, message.due - now)]), w === p.granted]),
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
        // Nothing is left but an owner's grace, and none of it is run for this: no page that
        // has the focus is waiting for it, and no page that can be seen behind a hidden owner.
        if (all.every(step => step.key.endsWith(`:timer:${bounds.grace}`))) {
          const waiting = pages.filter(p => p.visible && lock.queue.some(request => request.page === p)), owner = lock.held?.page;
          if (waiting.some(p => p.focused)) refuse('the store follows the focus', 'a page with the focus waits for the grace of an owner that was asked');
          if (waiting.length && owner.words.at(-1)?.owned && !owner.visible) refuse('a page that can be seen has the store from one that cannot', 'a page that can be seen waits for the grace of an owner that cannot');
          if (bad.length) return;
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
  let taken = 0, had = new Set();
  for (const key of keys) {
    if (w.bad.length && !through) break;
    w.bad.length = 0;
    const step = w.enabled(undefined, key).find(each => each.key === key), last = taken === keys.length - 1;
    if (!step) throw Error(`the explorer cannot take ${key} after ${keys.slice(0, taken).join(' ')}`);
    if (last) had = new Set(w.marks);
    await w.take(step, !last && !through);
    taken++;
  }
  // What the last step reached, which no step before it had.
  return {w, taken, reached: [...w.marks].filter(mark => !had.has(mark))};
}
export const law = text => text.replace(/ \(.*| in \d+ steps.*|, told .*/s, '');

// Every interleaving of `scenario` to its bounds, breadth first: each state reached is let come
// to rest once, and extended by every enabled step while its depth is under `depth`. Returns
// the states, the interleavings run, and for each law broken its shortest schedule. `marks`
// counts, for each outcome, the schedules whose last step reached it, and `first` is the
// shortest of them: an outcome met only while a state is let come to rest is not counted,
// and neither is one that a schedule's earlier step had reached.
// `through` goes on past a broken law, to find what lies behind it, and `until` ends the search
// at the first broken law it accepts.
export async function explore(make, scenario, {depth = 100, states = Infinity, through = false, until = () => false} = {}) {
  const seen = new Set(), found = new Map(), queue = [[]];
  let runs = 0, cut = 0, deepest;
  const marks = new Map(), first = new Map();
  const record = (bad, keys) => { for (const text of bad) if (!found.has(law(text))) found.set(law(text), {text, keys}); };
  for (let at = 0; at < queue.length && seen.size < states && ![...found.values()].some(each => until(each.text)); at++) {
    const keys = queue[at];
    queue[at] = undefined;
    const {w, taken, reached} = await replay(make, scenario, keys, through);
    runs++;
    if (w.bad.length) record(w.bad, keys.slice(0, taken));
    if (w.bad.length && !through) continue;
    w.bad.length = 0;
    for (const mark of reached) (marks.set(mark, (marks.get(mark) ?? 0) + 1), first.has(mark) || first.set(mark, keys));
    const state = w.print();
    if (seen.has(state)) continue;
    seen.add(state);
    if (keys.length < depth) for (const step of w.enabled()) queue.push([...keys, step.key]);
    else (cut++, deepest ??= keys);
    await w.settle();
    if (w.bad.length) record(w.bad, [...keys, '(rest)']);
  }
  return {states: seen.size, runs, cut, deepest, whole: seen.size < states, found, marks, first};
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
