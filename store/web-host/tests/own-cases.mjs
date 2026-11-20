// The cases of the calls a worker makes with no request behind them (INTERFACE.md): a pool
// step one of them is refused, and a store left alone. They take the page's helpers from
// `browser-cases.mjs`, which runs them with its other cases of the pace.
// An allowance that holds a strict commit of one row in a new store and not a second, which
// is 17,400 to 21,700 bytes, and a fall that leaves it under that store's freeze and over
// what a store needs for one row, which is one of 5,700 to 9,800 bytes from 19,000.
const ROOM = 19000, DROP = 7500;
export function ownCases({worker, open, batch, edits, contents, keyFor, get, drained, settle, units}) {
  // A pool step refused in a call of the worker's own (INTERFACE.md): the commit behind it is
  // served after the allowance is read again, and its reply carries the refusal. The seed
  // refuses the step of the first such call as full; the read is the browser's own.
  async function stepRefused(name, seed) {
    const store = worker(seed);
    const put = at => store.send('commit', {bytes: batch(edits(at, 100, contents(3))), strict: true});
    try {
      await open(store, name);
      await store.call('pace');
      // A store just opened is charged from its first commit, so a call follows its reply.
      const replies = await Promise.all([put(0), put(100)]);
      const log = (await drained(store)).map(([letter]) => letter).join('');
      if (!replies.every(reply => reply.ok)) throw Error('a commit beside a refused pool step was refused');
      if (!/^c[me]*mp/.test(log)) throw Error(`no pool step of the worker's own call was refused: ${log}`);
      if (replies[1].preparation?.kind !== 'Full') throw Error('the reply behind a refused pool step did not carry it');
      if (!/pe+c/.test(log)) throw Error(`a commit behind a refused pool step reserved against the allowance read before it: ${log}`);
      await store.call('close');
      return log.replace(/[ms]/g, '').length;
    } finally { store.stop(); }
  }

  // A store left alone settles (INTERFACE.md). A burst whose batches are each posted a few
  // milliseconds after the last was answered is not left alone: it writes what it writes on
  // a worker that never settles. After it, with no request from the page, the worker makes
  // the calls a page's `maintain` to idle makes on that other worker, and owes nothing.
  async function alone(name, seed) {
    const burst = async store => {
      await open(store, `${name}-${store === left ? 'left' : 'never'}`);
      await store.call('pace');
      for (let at = 0; at < 16000; at += 100) {
        const reply = await store.send('commit', {bytes: batch(edits(at, 100, contents(5))), strict: true});
        if (!reply.ok) throw Error(`a commit of a burst was refused: ${reply.refusal.kind}`);
        await new Promise(resolve => setTimeout(resolve, 5));
      }
      return (await drained(store)).reduce((sum, [, wrote]) => sum + wrote, 0);
    };
    const left = worker(seed), never = worker('rest-never');
    try {
      const [wrote, alike] = [await burst(left), await burst(never)];
      if (wrote > alike) throw Error(`a burst wrote ${wrote} bytes for its pauses, and ${alike} without`);
      // Nothing is posted to the store until its own calls have stopped for half a second.
      let own = 0;
      for (let quiet = 0; quiet < 5;) {
        await new Promise(resolve => setTimeout(resolve, 100));
        const {log} = await left.call('pace');
        const calls = log.filter(([letter]) => letter === 's').length;
        own += calls;
        quiet = calls ? 0 : quiet + 1;
      }
      const {disk} = await left.call('space');
      const [after, page] = [await settle(left, 'a settled store owed work'), await settle(never, 'a burst never settled', 100000)];
      if (after.steps !== 1 || own !== page.steps) {
        throw Error(`a store left alone made ${own} calls and then owed ${after.steps - 1}, where a page's maintenance made ${page.steps}`);
      }
      if ((await never.call('space')).disk !== disk) throw Error('a store left alone settled to other bytes');
      await left.call('close');
      await never.call('close');
      return {wrote, own, disk: Number(disk)};
    } finally { left.stop(); never.stop(); }
  }

  // A request that arrives while a store left alone settles waits for at most the call
  // under way: no call is made between a read's arrival and its answer, and the calls go on
  // after it.
  async function aloneRead(name, seed) {
    const store = worker(seed);
    const put = (at, count) => store.call('commit', {bytes: batch(edits(at, count, contents(9))), strict: true});
    try {
      // A slice is a unit, and the second commit leaves a store at rest a flush of some 870
      // calls that no debt asks for.
      await open(store, name, 1n, {sliceBytes: 4096, freezeBytes: 256n, levelRatio: 8n, backpressureBytes: 8n << 20n});
      // The worker's clock is stopped, so that it waits for no allowance read between calls.
      await store.call('clock', {add: 0});
      await put(0, 6400);
      await drained(store);
      await put(6400, 3000);
      let log = '';
      const read = async () => log += (await store.call('pace')).log.map(([letter]) => letter).join('').replace(/e/g, '');
      for (let i = 0; i < 400 && !log.includes('s'); i++) {
        await new Promise(resolve => setTimeout(resolve, 5));
        await read();
      }
      await get(store, keyFor(1));
      for (let i = 0; i < 10 && !/gss/.test(log); i++) {
        await new Promise(resolve => setTimeout(resolve, 100));
        await read();
      }
      const short = log.replace(/([ms])\1*/g, run => `${run[0]}${run.length}`);
      if (/a[ms]+g/.test(log)) throw Error(`a read waited for a store left alone: ${short}`);
      // Two calls at least after the read: one alone is the call of a store that owes nothing.
      if (!/s+agss+$/.test(log)) throw Error(`a read did not arrive while a store left alone settled: ${short}`);
      await store.call('close');
      return {before: log.indexOf('a') - log.indexOf('s'), after: log.length - log.indexOf('g') - 1};
    } finally { store.stop(); }
  }

  // The allowance under a burst of commits alone (INTERFACE.md, "File 0 is the lease"), on
  // an origin and a clock the page sets. The store asks the worker for its figure where its
  // own refuses, so a burst reserves against what the worker read last. Here that figure is
  // the origin's raised quota, read a second after the open; the origin's other storage
  // then takes the room back and more, and a second later the burst is posted whole. The
  // worker reads again before the call of its own that follows the first commit: the
  // commits behind it are refused with no file call, where a worker that read nothing wrote
  // into an origin that had no room and stopped the handle. A freeze the allowance does not
  // hold is then answered full and changes no file, the handle answers, and a quota raised
  // before a call of the worker's own was refused is read after it, before the next commit.
  async function fallen(name, seed) {
    const store = worker(seed);
    const put = at => store.send('commit', {bytes: batch(edits(at, 1, contents(7))), strict: true});
    const met = async reason => {
      if (await store.call('quota')) throw Error(`a call the store admitted met the quota ${reason}`);
    };
    try {
      const limit = ROOM + units;
      await store.call('quota', {limit});
      await store.call('clock', {add: 0});
      await open(store, name);
      await store.call('quota', {limit: 4 * limit});
      await store.call('clock', {add: 1000});
      await get(store, keyFor(0));
      const {allowance} = await store.call('reads', {held: true});
      if (allowance !== BigInt(4 * limit - units)) throw Error('the raised quota was not read before the burst');
      await store.call('pace');
      // The fall, a second on the worker's clock, and the burst, posted whole.
      const fall = [store.call('quota', {other: 3 * limit + DROP}), store.call('clock', {add: 1000})];
      const replies = await Promise.all(Array.from({length: 24}, (_, at) => put(at)));
      await Promise.all(fall);
      const {log, overlap} = await store.call('pace');
      const letters = log.map(([letter]) => letter).join('');
      const {started} = await store.call('reads');
      const kinds = replies.map(reply => reply.ok ? 'ok' : reply.refusal.kind);
      const refused = kinds.filter(kind => kind !== 'ok').length;
      if (kinds[0] !== 'ok') throw Error(`the burst's first commit was refused: ${kinds[0]}`);
      if (!/^qce?[ms]/.test(letters)) throw Error(`no call of the worker's own followed the burst's first commit: ${letters}`);
      await met(`the origin lowered under a burst: ${letters} ${kinds}`);
      if (!refused || kinds.some(kind => kind !== 'ok' && kind !== 'Busy' && kind !== 'Full')) throw Error(`a burst over a fallen allowance was answered ${kinds}`);
      // Reads no refusal asked for: one, for the second the worker's clock moved.
      if (started - refused !== 1) throw Error(`the worker read its allowance ${started - refused} times in a second of a burst: ${letters}`);
      if (overlap) throw Error(`${overlap} commits were served with an allowance read under way`);
      const frozen = await store.send('maintain', {count: true});
      const {write, truncate, flush} = frozen.counts.calls;
      if (frozen.refusal?.kind !== 'Full' || write || truncate || flush) {
        throw Error(`a freeze the allowance does not hold was answered ${frozen.refusal?.kind ?? frozen.value} with ${write ?? 0} writes`);
      }
      // The quota rises, and the read that follows is the last request: its reply reads
      // nothing, the clock being where the last read left it. Left alone, the worker makes
      // the call itself, is refused against the figure it holds, and reads.
      await store.call('quota', {limit: 8 * limit});
      await store.call('pace');
      if ((await get(store, keyFor(0)))?.[0] !== 7) throw Error('the handle did not answer a read after a freeze was refused');
      for (let own = 0, waited = 0; !own; waited++) {
        if (waited > 100) throw Error('a store left alone under a refused freeze made no call');
        await new Promise(resolve => setTimeout(resolve, 50));
        own = (await store.call('pace')).log.filter(([letter]) => letter === 's' || letter === 'm').length;
      }
      const again = await put(1);
      if (!again.ok) throw Error(`a raised quota was not read after a call of the worker's own was refused: ${again.refusal.kind}`);
      await met('after it was raised');
      await store.call('close');
      return {reads: started, refused};
    } finally { store.stop(); }
  }

  // The same read with the browser's own estimate and clock. A store is left alone more
  // than a second after its open and the call that settled it: a commit's reply begins no
  // read, and the worker reads once before the call it makes 250 ms later.
  async function ownRead(name) {
    const store = worker('none');
    const wait = time => new Promise(resolve => setTimeout(resolve, time));
    try {
      await open(store, name);
      await wait(1500);
      await store.call('reads');
      const reply = await store.send('commit', {bytes: batch(edits(0, 1, contents(7))), strict: true});
      const after = (await store.call('reads')).started;
      let started = 0;
      // Until the read begins, and half a second more for a second one.
      for (let quiet = 0, waited = 0; quiet < 5 && waited < 100; waited++) {
        await wait(100);
        started += (await store.call('reads')).started;
        if (started) quiet++;
      }
      if (!reply.ok || after || started !== 1) throw Error(`a store left alone a second after its open began ${after} and ${started} allowance reads`);
      if ((await get(store, keyFor(0)))?.[0] !== 7) throw Error('the handle did not answer a read after its own allowance read');
      await store.call('close');
      return started;
    } finally { store.stop(); }
  }

  return {stepRefused, alone, aloneRead, fallen, ownRead};
}
