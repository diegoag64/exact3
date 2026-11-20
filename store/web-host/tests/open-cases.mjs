// An open that is refused releases the lease (INTERFACE.md). Refused for its options, by
// the worker and by the module, or for a module without an export, over a store that
// exists, it leaves slot 0 free: the next open in the same worker is accepted and makes
// no name. A `lease-late` worker takes the lease 30 ms after the module's load has
// settled, so the refusal lands while the lease's handle is still being made, where a
// worker that releases at the refusal keeps the handle that arrives afterwards.
export async function refusedOpens({worker, open, same}, name, seed) {
  const good = {sliceBytes: 32768, freezeBytes: 1n << 20n, levelRatio: 8n, backpressureBytes: 8n << 20n};
  const refused = seed?.endsWith('debt') ? [undefined] : [{...good, sliceBytes: -1}, {...good, levelRatio: 0n}];
  const maker = worker(), store = worker(seed);
  try {
    await open(maker, name);
    await maker.call('close');
    const refusals = [];
    for (const options of refused) {
      const reply = await store.send('open', {name, epoch: 1n, options});
      if (reply.ok) throw Error('an open that was to be refused was accepted');
      refusals.push(reply.refusal.reason ?? reply.refusal.kind);
      const again = await store.send('open', {name, epoch: 2n, options: good});
      if (!again.ok) throw Error(`an open after a refused open was answered ${again.refusal.kind}`);
      same(again.value.made, 0, 'names made by an open after a refused open');
      await store.call('close');
    }
    return refusals;
  } finally { maker.stop(); store.stop(); }
}

// A store opened, read and left (INTERFACE.md). An open takes no pool step: a new store's
// open leaves the pool holding the first log alone, and its reads take none. The rest of
// a store that owes no maintenance takes the steps the open left, so after a second with
// no request the pool also holds the two files the store asked for ahead. `seed` is a
// worker that never takes a store for left alone.
export async function readAndLeft({worker, open, get, listing}, name, seed) {
  const numbers = async left => {
    const store = worker(seed);
    try {
      await open(store, `${name}-${left}`);
      for (let read = 0; read < 8; read++) await get(store, [read]);
      await new Promise(resolve => setTimeout(resolve, left));
      await store.call('close');
      return (await listing(`${name}-${left}`)).filter(number => number > 1);
    } finally { store.stop(); }
  };
  const held = [await numbers(0), await numbers(1000)];
  if (String(held) !== '2,2,3,4') throw Error(`a store read and left a second holds the files ${JSON.stringify(held)}`);
  return held;
}
