import '../../web/bun-pin.mjs';
import assert from 'node:assert/strict';
import { bounded, failure, now, sleep } from './device.mjs';

// The monitor stays live while a launch, cleanup command or cooldown is pending.
export function thermalMonitor(shell, device, runtime, controller) {
  const dispatchMs = 50, readMs = 1500;
  const timer = new AbortController();
  let anchor, pending, loop, baseline, last, nextTarget, changed = Promise.withResolvers();
  const history = device.thermal;
  const missed = () => failure('POLL_DEADLINE', 'thermal poll missed its deadline; end the sitting and let the phone cool', 77);
  async function read(target) {
    const start = now(runtime);
    const row = { at: new Date().toISOString(), startMs: start - anchor, targetMs: target - anchor };
    history.push(row);
    try {
      if (start - target > dispatchMs) throw missed();
      const [battery, thermal] = await Promise.all([
        shell(['dumpsys', 'battery'], { timeout: readMs }), shell(['dumpsys', 'thermalservice'], { timeout: readMs })]);
      const c = /^\s*temperature:\s*(-?\d+)\s*$/m.exec(battery);
      const status = /^\s*Thermal Status:\s*(\d+)\s*$/mi.exec(thermal);
      assert(c && status, 'cannot read both thermal values');
      if (now(runtime) - start >= readMs) throw missed();
      Object.assign(row, { tenthsC: Number(c[1]), c: Number(c[1]) / 10, status: Number(status[1]) });
      baseline ??= row.tenthsC;
      last = row;
      console.log('battery ' + row.c + ' °C, thermal status ' + row.status);
      if (row.status) throw failure('THERMAL_STATUS', 'end the sitting and let the phone cool', 76);
      if (row.tenthsC - baseline >= 50) throw failure('TEMPERATURE_RISE', 'end the sitting and let the phone cool', 75);
    } catch (error) {
      const reason = error.status ? error : failure('POLL_FAILED', 'thermal read failed; check the cable and let the phone cool', 77);
      row.error = reason.code;
      controller.abort(reason);
      throw reason;
    } finally {
      row.endMs = now(runtime) - anchor;
      changed.resolve();
      changed = Promise.withResolvers();
    }
  }
  const poll = target => {
    pending = read(target).finally(() => { pending = undefined; });
    return pending;
  };
  return {
    async start() {
      anchor = now(runtime);
      await poll(anchor);
      loop = (async () => {
        for (let target = anchor + 2000; !timer.signal.aborted; target += 2000) {
          nextTarget = target;
          await sleep(runtime, Math.max(0, target - now(runtime)), timer.signal);
          timer.signal.throwIfAborted();
          if (pending) await pending;
          await poll(target);
        }
      })().catch(e => { if (!timer.signal.aborted) controller.abort(e); });
    },
    async final() {
      if (pending) await pending.catch(() => { });
      // When the next scheduled poll is close, its sample can close this page.
      // A second pair of reads must not hold up that scheduled poll.
      if (!timer.signal.aborted && !controller.signal.aborted && nextTarget - now(runtime) <= readMs) {
        const left = nextTarget + dispatchMs + readMs - now(runtime);
        await bounded(changed.promise, Math.max(0, left), runtime, controller.signal, missed());
        controller.signal.throwIfAborted();
        return;
      }
      await poll(now(runtime));
    },
    async cool(start) {
      const timeout = Symbol('three minutes');
      let reason = 'within 1 C';
      while (Math.abs(last.tenthsC - baseline) > 10) {
        controller.signal.throwIfAborted();
        const left = start + 180000 - now(runtime);
        try {
          if (left <= 0) throw timeout;
          await bounded(changed.promise, left, runtime, controller.signal, timeout);
        } catch (error) {
          if (error !== timeout) throw error;
          reason = 'three minutes';
          break;
        }
      }
      controller.signal.throwIfAborted();
      return { reason, elapsedMs: now(runtime) - start, c: last.c };
    },
    async stop() {
      if (timer.signal.aborted) return;
      const overdue = !pending && !controller.signal.aborted && now(runtime) - nextTarget > dispatchMs;
      timer.abort();
      await loop;
      if (overdue) await poll(nextTarget).catch(() => {});
    }
  };
}
