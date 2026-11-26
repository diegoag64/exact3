import assert from 'node:assert/strict';
import { fixture, live } from './upload-fixture.mjs';

// The page's drain, bounded by microtask turns in the controllable session double.
async function drained(s) {
  const rows = [];
  let done = false;
  const drain = (async () => {
    while (s.device.pending()) {
      rows.push(...s.replies());
      if (s.device.pending()) await s.device.settled();
    }
    done = true;
  })();
  drain.catch(() => {});
  for (let i = 0; i < 64; i++) await Promise.resolve();
  assert(done, 'answered frame drains without waiting for optional pool work');
  await drain;
  return rows;
}

export function uploadChecks(api) {
  return {
    async optionalScopes() {
      const s = await fixture(api);
      try {
        s.raw.delayStagingScopes = true;
        const target = await s.create();
        const slots = s.access.uploads.get(target);
        s.submit(live());
        await drained(s);
        assert.equal(s.counts().copies, 0, 'unconfirmed slots cannot enter a staged copy');
        assert.equal(s.counts().writes, 1, 'unanswered optional scopes use direct writes');
        assert(!s.device.pending(), 'a pool whose scopes never answer cannot hold a drain');
        s.scopes.shift()(); s.scopes.shift()(); await s.microtasks();
        assert(slots.every(slot => !slot.confirmed), 'two answers cannot confirm a slot');
        s.scopes.shift()(); await s.microtasks();
        s.submit(live(320000, 29)); await drained(s);
        assert.equal(s.counts().copies, 1, 'late confirmation is kept for the next frame');
        assert(target.bytes.every(byte => byte === 29), 'staged bytes match the declared write');
      } finally { s.device.free(); await s.deliver(); }
    },
    async uploadScopeRefusal() {
      const s = await fixture(api);
      try {
        await s.create(); s.raw.delayScopes = true;
        s.submit(live());
        const record = s.access.tasks.size;
        assert(record > 0, 'staged copy has a frame scope reader');
        s.replies(); let woken = false;
        const ready = s.device.settled().then(() => { woken = true; });
        await s.microtasks();
        assert(s.device.pending() && !woken, 'copy validation must answer before drain completes');
        s.scopes.shift()({ message: 'copy refused' }); await ready;
        const rows = await drained(s);
        assert(rows.some(r => r.body.name === 'Fault' && /copy refused/.test(r.body.reason)), 'the drain hears the copy refusal');
      } finally { s.device.free(); await s.deliver(); }
    },
    async remapLate() {
      const s = await fixture(api);
      try {
        const target = await s.create();
        s.submit(live()); await drained(s);
        assert.equal(s.maps.length, 1, 'submit asks for one remap');
        assert(!s.device.pending(), 'remapping alone is not frame work');
        const slot = s.access.uploads.get(target)[0];
        assert(slot.pending && !slot.mapped);
        await s.deliver();
        assert(slot.mapped && !slot.pending, 'late mapping is kept');
        s.submit(live(320000, 31)); await drained(s);
        assert.equal(s.counts().copies, 2, 'next frame uses the pool');
      } finally { s.device.free(); await s.deliver(); }
    },
    async heldUploads() {
      const s = await fixture(api);
      try {
        const target = await s.create();
        s.submit(live()); await drained(s); s.device.hold(true);
        await s.deliver(); await drained(s);
        assert(s.access.uploads.get(target).every(slot => !slot.mapped), 'late remaps stay unmapped while held or hidden');
        s.device.hold(false); await drained(s);
        assert.equal(s.maps.length, 3, 'resume asks for each unmapped slot');
        await s.deliver();
        assert(s.access.uploads.get(target).every(slot => slot.mapped), 'resume retains all remaps');
      } finally { s.device.free(); await s.deliver(); }
    },
    async uploadLoss() {
      for (const beforeSubmit of [true, false]) {
        const s = await fixture(api);
        try {
          await s.create(); s.raw.delayScopes = true; s.raw.rejectDestroy = false;
          s.raw.loseBeforeSubmit = beforeSubmit;
          s.submit(live()); s.replies();
          const late = s.maps.splice(0);
          let woke = false;
          const waiting = s.device.settled().then(() => { woke = true; });
          if (!beforeSubmit) s.raw.lose();
          await s.microtasks(); assert(woke, 'loss wakes a drain before its scope or remap answers'); await waiting;
          const rows = await drained(s);
          assert(rows.some(r => r.body.name === 'DeviceLost'), 'loss reaches the drain');
          assert.equal(s.access.uploads.size, 0, 'loss drops every upload slot');
          for (const answer of s.scopes.splice(0)) answer({ message: 'old scope' });
          for (const map of late) map.resolve();
          await s.deliver(); await drained(s);
          assert.equal(s.access.available.length, 0, 'old readers do not recycle into a later device');
          assert.equal(s.counts().staleReads, 0, 'late maps never read destroyed buffers');
        } finally { s.device.free(); await s.deliver(); }
      }
    },
    async submissionReaders() {
      const s = await fixture(api);
      try {
        await s.create(); s.raw.delayScopes = true;
        for (let i = 1; i <= 3; i++) s.submit(live(320000, i), BigInt(i));
        s.replies();
        assert.equal(s.access.available.length, 0, 'records with readers are not reused');
        assert.equal(s.scopes.length, 3);
        for (let i = 3; i >= 1; i--) {
          const waiting = s.device.settled(); s.scopes.pop()({ message: `scope ${i}` }); await waiting;
          const rows = s.replies();
          assert(rows.some(r => r.submission === BigInt(i) && r.body.reason?.startsWith(`scope ${i};`)), 'out-of-order readers retain their submission');
        }
        await drained(s); assert.equal(s.access.available.length, 3, 'answered records return to the pool');
      } finally { s.device.free(); await s.deliver(); }
    },
  };
}
