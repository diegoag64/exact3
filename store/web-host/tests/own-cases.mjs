// The cases of the calls a worker makes with no request behind them (INTERFACE.md): a pool
// step one of them is refused, and a store left alone. They take the page's helpers from
// `browser-cases.mjs`, which runs them with its other cases of the pace.
export function ownCases({worker, open, batch, edits, contents, keyFor, get, drained, settle}) {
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
      if (!/^cm+p/.test(log)) throw Error(`no pool step of the worker's own call was refused: ${log}`);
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

  return {stepRefused, alone, aloneRead};
}
