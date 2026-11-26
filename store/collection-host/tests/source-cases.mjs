import {owner} from '/owner.mjs';

const GUARD = 120000;

function event(target, type, accepts = () => true) {
  return new Promise((resolve, reject) => {
    const timer = setTimeout(() => {
      target.removeEventListener(type, heard);
      reject(Error(`hung waiting for ${type} (${accepts})`));
    }, GUARD);
    function heard(each) {
      if (!accepts(each)) return;
      clearTimeout(timer);
      target.removeEventListener(type, heard);
      resolve(each);
    }
    target.addEventListener(type, heard);
  });
}

function wait(promise, goal) {
  return new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(Error(`hung waiting for ${goal}`)), GUARD);
    promise.then(resolve, reject).finally(() => clearTimeout(timer));
  });
}

function check(condition, message) {
  if (!condition) throw Error(message);
}

function ask(worker, op, fields = {}) {
  return new Promise((resolve, reject) => {
    const timer = setTimeout(() => finish(reject, Error(`hung waiting for worker ${op}`)), GUARD);
    function finish(done, reply) {
      clearTimeout(timer);
      worker.removeEventListener('message', answer);
      worker.removeEventListener('error', failed);
      done(reply);
    }
    function failed(error) {
      finish(reject, Error(`worker failed at ${op}: ${error.message}`));
    }
    function answer({data}) {
      if (data.id === 101) finish(resolve, data);
    }
    worker.addEventListener('message', answer);
    worker.addEventListener('error', failed);
    worker.postMessage({id: 101, op, ...fields});
  });
}

function value(reply) {
  if (!reply.ok) throw Error(`request answered ${reply.refusal?.kind ?? "unknown"} ${reply.refusal?.reason ?? ""}`);
  return reply.value;
}

const head = reply => {
  const bytes = value(reply);
  check(bytes[0] === 1 && bytes[1] === 9, 'a reply reached the wrong grant');
  return Number(new DataView(bytes.buffer).getBigUint64(2));
};

const resume = port => wait(port.call('resume', {source: 1}), 'resume').then(head);
const lookup = (port, id) => {
  const key = Uint8Array.of(0, 0, 0, 1, 1, 0, 0, 0, 0, 0, 0, 0, id);
  return port.call('lookup', {collection: 1, key});
};

function bytes(seq, id, strict = true, remove = false) {
  const edit = remove
    ? [0,0,0,1, 1,0,0,0,0,0,0,0,id]
    : [0,0,0,1, 0,0,0,1, 0,0,0,19, 0,0,0,2, 1,0,0,0,0,0,0,0,id, 6,0,0,0,1,id];
  return Uint8Array.of(1,1, 0,0,0,1, 0,0,0,0,0,0,0,seq, 0, strict ? 0 : 1, 0,0,0,1,
    remove ? 1 : 0, 0,0,0,1, 0,0,0,edit.length, ...edit);
}

async function apply(port, seq, strict = true, remove = false) {
  const reply = await wait(port.call('apply', {bytes: bytes(seq, seq - Number(remove), strict, remove)}), 'apply');
  const record = value(reply);
  check(record[0] === 1 && record[1] === 10 && record[2] === 0 && Number(new DataView(record.buffer).getBigUint64(3)) === seq,
    `apply ${seq} was not accepted exactly once: ${Array.from(record)}`);
}

export async function isolated(prefix, name, seeded) {
  const {sourceGrant} = await import(`${prefix}/collection-host/collection-worker.mjs`);
  const worker = new Worker(`${prefix}/tests/collection-fixture?delay${seeded ? '&shared' : ''}`, {type: 'module'});
  try {
    const open = async () => check(value(await ask(worker, 'open', {name, epoch: 1n})).storage === 'opfs', 'the grant did not open OPFS');
    await open();
    const old = sourceGrant(worker);
    check(await resume(old) === 0, 'initial head');
    const oldHeld = event(worker, 'message', ({data}) => data.notice === 'held');
    const owed = old.call('resume', {source: 1});
    await oldHeld;
    value(await ask(worker, 'commit', {bytes: new Uint8Array(4), strict: true}));
    value(await ask(worker, 'close'));
    check((await wait(owed, 'end of the old grant')).unknown, 'the old call did not become unknown');
    await open();
    const next = sourceGrant(worker);
    check(await resume(next) === 0, 'regranted head');
    const nextHeld = event(worker, 'message', ({data}) => data.notice === 'held');
    const pending = lookup(next, 1);
    await nextHeld;
    worker.postMessage({op: 'release-held'});
    const result = value(await wait(pending, 'new grant lookup'));
    check(result.length === 1 && result[0] === 0, 'a reply reached the wrong grant');
    value(await ask(worker, 'close'));
  } finally { worker.terminate(); }
}

export async function handover(prefix, name, trustsAck = false, cut = false) {
  const {sourceGrant} = await import(`${prefix}/collection-host/collection-worker.mjs`);
  const words = new EventTarget(), notices = new EventTarget(), workers = [];
  let visible = true, port, worker, allowClose, loss, entered;
  Object.defineProperty(document, 'visibilityState', {configurable: true, get: () => visible ? 'visible' : 'hidden'});
  document.hasFocus = () => visible;
  const signal = (type, shown = visible) => {
    visible = shown;
    document.dispatchEvent(new Event(type));
  };
  const start = () => {
    const real = worker = new Worker(`${prefix}/tests/collection-fixture?fail${cut ? '&cut' : ''}`, {type: 'module'});
    workers.push(real);
    const facade = {
      postMessage(message, transfer) {
        const send = () => real.postMessage(message, transfer);
        if (allowClose && message.op === 'close') {
          const gate = allowClose;
          allowClose = null;
          notices.dispatchEvent(new Event('closing'));
          gate.then(send);
        } else send();
      },
      terminate() {
        port?.end();
        real.terminate();
      },
    };
    real.addEventListener('message', event => {
      if (event.data.id !== undefined) facade.onmessage?.(event);
      if (event.data.loose) loss = event.data.loose;
      if (event.data.notice === 'held') notices.dispatchEvent(new Event('held'));
      if (event.data.ok && event.data.value === null) notices.dispatchEvent(new Event('barrier'));
    });
    real.addEventListener('error', error => {
      error.preventDefault();
      facade.onerror?.(error);
    });
    return facade;
  };
  const mine = owner(name, start, {opening: 1, closing: GUARD, silent: GUARD, grace: GUARD,
    change(word) {
      if (word.owned) {
        check(word.opened.storage === 'opfs', 'owner did not open OPFS');
        port = sourceGrant(worker);
      } else port?.end();
      words.dispatchEvent(new CustomEvent('grant', {detail: word}));
    }});
  const granted = () => event(words, 'grant', ({detail}) => detail.owned || (detail.refusal && detail.refusal.kind !== 'Busy')).then(({detail}) => {
    check(detail.owned, `owner refused ${detail.refusal?.kind}`);
  });
  try {
    await granted();
    check(await resume(port) === 0, 'fresh resume did not return head 0');
    await apply(port, 1);
    check(value(await wait(lookup(port, 1), 'lookup after put'))[0] === 1, 'lookup missed committed row');
    const hidden = event(notices, 'barrier');
    signal('visibilitychange', false);
    await hidden;
    signal('visibilitychange', true);
    check(await resume(port) === 1, 'resume after hide and return did not show head 1');
    if (cut) {
      allowClose = new Promise(resolve => { entered = resolve; });
      const closing = event(notices, 'closing');
      const yielded = event(words, 'grant', ({detail}) => !detail.owned);
      // A foreground peer asks a hidden owner to yield. The wrapper holds the posted close.
      signal('visibilitychange', false);
      const peer = new BroadcastChannel(`exact-store:${name}`);
      peer.postMessage('ask');
      peer.close();
      await closing;
      await apply(port, 2, false);
      entered();
      await yielded;
      check(loss === 1, 'file boundary did not discard a relaxed suffix');
      const reacquired = granted();
      signal('visibilitychange', true);
      await reacquired;
      const recovered = await resume(port);
      check(recovered === 1, 'resume did not show the head before the lost suffix');
      if (!trustsAck) await apply(port, recovered + 1);
      check(await resume(port) === 2, 'acknowledgement hid the lost suffix');
    } else {
      const yielded = event(words, 'grant', ({detail}) => !detail.owned);
      signal('visibilitychange', false);
      const peer = new BroadcastChannel(`exact-store:${name}`);
      peer.postMessage('ask');
      peer.close();
      await yielded;
      const reacquired = granted();
      signal('visibilitychange', true);
      await reacquired;
      check(await resume(port) === 1, 'resume after yield and regrant did not show head 1');
      await apply(port, 2, true, true);
      check(value(await wait(lookup(port, 1), 'lookup after remove'))[0] === 0, 'lookup found removed row');
      const reopened = granted();
      // The worker error is the platform event the owner uses to end a dead grant.
      worker.postMessage({op: 'crash'});
      await reopened;
      check(await resume(port) === 2, 'resume after worker death did not show head 2');
    }
  } finally {
    entered?.();
    await mine.end();
    for (const each of workers) each.terminate();
  }
}
