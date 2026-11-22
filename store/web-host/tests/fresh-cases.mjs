// What an open says of the store it found, and what a window that refuses its directory is
// given (INTERFACE.md, "Whether the store is new" and "A private window").
export function freshCases({worker, open, commit, row, range, get, same, storeName, names, files}) {
  const said = info => [info.fresh, info.made];
  const settled = async store => { while (await store.call('maintain')); };

  // `fresh` is true where the open found no store and began one, and false where it
  // recovered one, however empty. `seed` is a worker that says it by the names it made: a
  // destroyed store keeps its names.
  async function told(name, seed) {
    const store = worker(seed), root = await navigator.storage.getDirectory();
    try {
      const answers = {first: said(await open(store, name))};
      same(answers.first, [true, files], 'a first open');
      await store.call('close');
      answers.reopened = said(await open(store, name));
      same(answers.reopened, [false, 0], 'an open of a store that was opened and never committed to');
      await commit(store, [row(1)]);
      await commit(store, [[[1], null]]);
      await settled(store);
      await store.call('close');
      answers.emptied = said(await open(store, name));
      same([answers.emptied, await range(store)], [[false, 0], []], 'an open of a store that was committed to and emptied');
      await commit(store, [row(2)]);
      await store.call('close');
      await store.call('destroy', {name});
      answers.destroyed = said(await open(store, name));
      same(answers.destroyed, [true, 0], 'an open after a destroy');
      same(await range(store), [], 'the rows after a destroy');
      await store.call('close');
      same(said(await open(store, name)), [false, 0], 'the second open after a destroy');
      await commit(store, [row(3)]);
      await store.call('close');
      // The origin's files removed, as a browser that evicts the origin removes them. The
      // page removed the names, so the worker makes them again in a directory it opened before.
      names.opened.delete(storeName(name));
      await root.removeEntry(storeName(name), {recursive: true});
      answers.removed = said(await open(store, name));
      same([answers.removed, await range(store)], [[true, files], []], 'an open after the origin\'s files were removed');
      await store.call('close');
      // A worker that ended once its names were made and before the module wrote a
      // manifest: every name, and no byte in any.
      const unwritten = await root.getDirectoryHandle(storeName(`${name}-unwritten`), {create: true});
      for (let index = 0; index < files; index++) await unwritten.getFileHandle(index < 2 ? String(index) : `p${index - 2}`, {create: true});
      answers.unwritten = said(await open(store, `${name}-unwritten`));
      same(answers.unwritten, [true, 0], 'an open after a crash before the first manifest');
      await store.call('close');
      same(said(await open(store, `${name}-unwritten`)), [false, 0], 'the open after that one');
      await store.call('close');
      if (seed !== undefined) return answers;
      // A store in the worker's memory is new at each new worker and recovered in the same one.
      answers.memory = [];
      for (const round of [0, 1]) {
        const memory = worker('memory');
        try {
          const first = await open(memory, name);
          same([first.storage, said(first), await get(memory, [round])], ['memory', [true, 0], null], 'a memory store in a new worker');
          await commit(memory, [row(round)]);
          await memory.call('close');
          const second = said(await open(memory, name));
          same([second, await get(memory, [round])], [[false, 0], [round]], 'a memory store opened again in its worker');
          answers.memory.push(first.fresh, second[0]);
        } finally { memory.stop(); }
      }
      return answers;
    } finally { store.stop(); }
  }

  // A window that has the directory call and refuses it. Refused as a private window
  // refuses it, by either name, the open answers with the memory store, at each open of the
  // worker. The refusal leaves no record: a window that refuses the call once and then
  // allows it is answered from the origin's files at the next open, where a store that
  // was there before is found whole. Refused under any other name the open is refused,
  // and so is an open whose directory refuses its first file call under either name.
  // `seed` is a worker that answers every failure of its files with the memory store.
  async function refused(name, seed = 'refused-file') {
    const answers = {};
    const asked = async (at, error, then) => {
      const store = worker(`${at}:${error}`);
      try { return await then(store, await store.send('open', {name: `${name}-${error}`, epoch: 1n})); }
      finally { store.stop(); }
    };
    for (const error of ['SecurityError', 'UnknownError']) {
      answers[error] = await asked('refused-directory', error, async (store, reply) => {
        same(reply.value, {storage: 'memory', allowance: null, persisted: false, durable: false, made: 0, fresh: true}, `an open in a window that refuses its directory as ${error}`);
        await commit(store, [row(1)]);
        await store.call('close');
        const again = await open(store, `${name}-${error}`);
        same([again.storage, again.fresh, await get(store, [1])], ['memory', false, [1]], 'the second open in that worker');
        return reply.value.storage;
      });
      // The window that refuses its first call alone, over a store in the origin's files.
      const kept = worker(), once = worker(`refused-once:${error}`), there = `${name}-${error}-once`;
      try {
        await open(kept, there);
        await commit(kept, [row(7)]);
        await kept.call('close');
        const first = await open(once, there);
        same([first.storage, first.fresh, await get(once, [7])], ['memory', true, null], 'an open in a window that refused its directory once');
        await commit(once, [row(8)]);
        await once.call('close');
        const second = await open(once, there);
        same([second.storage, second.fresh, second.made, await get(once, [7]), await get(once, [8])], ['opfs', false, 0, [7], null], 'the open after it, which the window allows');
        await once.call('close');
        answers[`once ${error}`] = [first.storage, second.storage];
      } finally { kept.stop(); once.stop(); }
    }
    for (const [error, kind] of [['QuotaExceededError', 'Full'], ['InvalidStateError', 'HostFailure'], ['NotFoundError', 'HostFailure'], ['AbortError', 'HostFailure']]) {
      answers[error] = await asked('refused-directory', error, (_, reply) => {
        same([reply.ok, reply.refusal?.kind], [false, kind], `an open in a window that refuses its directory as ${error}`);
        return kind;
      });
    }
    for (const error of ['SecurityError', 'UnknownError']) {
      answers[`file ${error}`] = await asked(seed, error, (_, reply) => {
        if (reply.ok) throw Error(`a refused first file call opened the ${reply.value.storage} store`);
        same(reply.refusal, {kind: 'HostFailure', duringRepair: false, reason: `${error}: the test refused this call`}, 'an open whose first file call is refused');
        return reply.refusal.kind;
      });
    }
    return answers;
  }

  // The shipped worker in a window as the browser gives it, private where the driver
  // opened it so: what the window's own directory call says, and what an open answers.
  async function privateWindow(name) {
    const store = worker(), next = worker();
    try {
      const directory = await navigator.storage.getDirectory().then(() => 'allowed', error => error.name);
      const first = await open(store, name);
      const {storage} = first;
      same([first.fresh, first.durable, first.persisted], [true, false, false], 'a first open in the window');
      same(storage === 'memory' ? [first.made, first.allowance] : [first.made, typeof first.allowance], storage === 'memory' ? [0, null] : [files, 'bigint'], `a first open's ${storage} store`);
      await commit(store, [row(1)]);
      await store.call('close');
      const again = await open(store, name);
      same([again.storage, again.fresh, await get(store, [1])], [storage, false, [1]], 'a second open in the worker');
      await store.call('close');
      // A new worker finds the origin's files, and has a memory of its own.
      const other = await open(next, name);
      same([other.storage, other.fresh, await get(next, [1])], storage === 'memory' ? ['memory', true, null] : ['opfs', false, [1]], 'an open in a new worker');
      await next.call('close');
      return {directory, storage, fresh: [first.fresh, again.fresh, other.fresh]};
    } finally { store.stop(); next.stop(); }
  }

  return {told, refused, privateWindow};
}
