import { check, compile, gameWorker, pageHost, turns } from './lifecycle-cases.mjs';

export const recoveryCases = {
  async recoveryEnds(s) {
    for (const assets of [false, true]) for (const suspended of [false, true]) for (const reset of [false, true]) {
      let broken = false;
      const w = gameWorker(s.worker, { rest: true, failDraw: () => broken, flags: { ASSETS: assets }, modules: { './assets.mjs': s.assets } });
      try {
        await w.start(); w.frame(); await turns();
        if (suspended) { w.send('suspend', { value: true }); await turns(); }
        broken = true; w.raw.destroy(); await turns();
        if (suspended) { w.send('suspend', { value: false }); await turns(); }
        // The lost original device and three failed replacements precede the fourth replacement.
        for (let n = 0; n < 3; n++) { w.frame(); await turns(); }
        if (reset) {
          broken = false; w.frame(); await turns();
          check(!w.messages.some(m => m.type === 'failure'), 'a fourth replacement can present');
          broken = true; w.raw.destroy(); await turns();
        }
        const before = w.recovered();
        for (let n = 0; n < 4; n++) { w.frame(); await turns(); }
        const failures = w.messages.filter(m => m.type === 'failure');
        check(failures.length === 1 && /lost five times/.test(failures[0].error), `five losses refuse after startup: assets=${assets}, suspended=${suspended}, reset=${reset}, recoveries=${w.recovered()}`);
        check(w.recovered() === (reset ? 8 : 4), `only a shown frame resets the count: ${before} -> ${w.recovered()}`);
        const end = w.submits(); w.frame(); await turns();
        check(w.submits() === end, 'a fatal recovery schedules no frame');
      } finally { await w.stop(); }
    }
  },
  async storedRefusals(s) {
    for (const mounted of [false, true]) for (const callback of [false, true]) for (const kind of ['corrupt', 'kept', 'quota']) {
      const corrupt = kind === 'corrupt', values = new Map([['whole-save', new Uint8Array([1])]]), dropped = [], written = [], aside = [];
      const store = compile(s.store.replace('export default function use', 'function use'), {}, '({ page, pack, unpack, refusal })');
      const storage = { get: async name => values.get(name), drop: async name => { dropped.push(name); values.delete(name); }, put: async (name, bytes) => { written.push(name); values.set(name, bytes); }, close() {},
        refused: async () => aside[0] ?? null, dropRefused: async () => { aside.length = 0; },
        putRefused: async (save, identity, bytes) => { if (kind === 'quota') throw store.refusal('quota', bytes.length); aside.push({ save, identity, bytes: Uint8Array.from(bytes) }); } };
      const refused = !corrupt && store.pack([1], {});
      if (refused) values.set('whole-save', refused);
      const sentence = 'E0112: saved game refused; fix: load a compatible save', where = `mount=${mounted}, callback=${callback}, ${kind}`;
      const h = await pageHost(mounted ? s.storedMount : s.storedHost, {
        flags: { EMBED: mounted }, embed: mounted && s.embed, callback,
        started: corrupt ? {} : { storeError: sentence },
        env: { loadModule: async () => ({ default: (kind, keys, config) => store.page(keys, config, storage) }) },
      }).catch(error => ({ failed: error }));
      check(!h.failed, `a page whose refused save cannot be kept still opens: ${where}: ${h.failed}`);
      try {
        const reports = kind === 'quota' ? 2 : 1;
        check(h.errors.length === reports && (corrupt ? /E0743:.*fix:/.test(h.errors[0]) : h.errors[0] === sentence), `the load's refusal reaches its sink: ${where}: ${h.errors}`);
        check(kind !== 'quota' || /E0742:.*stays where it is.*fix:/.test(h.errors[1]), `the storage's refusal is reported beside it: ${where}: ${h.errors}`);
        check(h.sinks.length === reports && h.sinks.every(sink => sink === (callback ? 'callback' : 'console')), 'the configured sink reports each');
        const same = (a, b) => a?.length === b.length && a.every((byte, i) => byte === b[i]);
        if (kind === 'kept') check(written.join() === 'whole-save' && store.unpack(values.get('whole-save')).save.length === 0 && aside.length === 1 && aside[0].save === 'whole-save' && same(aside[0].bytes, refused), `a load refusal is kept aside before the fresh world replaces it: ${where}`);
        if (kind === 'quota') check(!written.length && values.get('whole-save') === refused && !aside.length, `a copy that cannot be written writes nothing: ${where}`);
        if (corrupt) check(dropped.length === 1, 'corrupt stored state is dropped');
        if (!corrupt && !mounted) {
          if (kind === 'kept') check(same((await h.game.refused()).bytes, refused), 'the page host reads the kept copy');
          await h.game.forget(); check(aside.length === (kind === 'kept' ? 1 : 0) && written.at(-1) === 'whole-save', 'a reset writes a fresh world and leaves the kept copy');
        }
      } finally { await h.game.close(); h.remove(); }
    }
  },
  async fatalRejections(s) {
    for (const mounted of [false, true]) for (const callback of [false, true]) {
      const h = await pageHost(s.host, { flags: { EMBED: mounted }, embed: mounted && s.embed, callback, delay: !mounted, delayStart: mounted });
      try {
        if (!mounted) h.resize(200);
        const rejected = mounted ? h.game.ready.catch(error => error) : undefined;
        h.instance().onmessage({ data: { type: 'failure', error: 'fatal refusal; fix: reload' } });
        await turns();
        check(h.errors.length === 1 && h.errors[0] === 'fatal refusal; fix: reload', `fatal rejection reports once: mount=${mounted}, callback=${callback}: ${h.errors}`);
        check(h.sinks.join() === (callback ? 'callback' : 'console'), 'the fatal refusal uses the configured sink once');
        if (mounted) { const error = await rejected; check(error instanceof Error && error.reported, 'fatal start rejects ready with its reported marker'); }
      } finally { await h.game.close(); h.remove(); }
    }
  },
};
