export const settings = Object.freeze({ warmup: 100, blocks: 40, frames: 50 });
export const workloads = [['steady', 17, 4], ['draws18', 16, 18], ['draws200', 16, 200], ['draws2000', 16, 2000], ['draws20000', 16, 20000]];
const require = (ok, why) => { if (!ok) throw Error(`${why}; fix: retain the declared measurement protocol`); };
export function order(block, floor) {
  const pair = block % 2 ? ['web', 'ring'] : ['ring', 'web'];
  return floor ? block % 2 ? ['floor', ...pair] : [...pair, 'floor'] : pair;
}
export function statistics(values, expected = values.length) {
  require(values.length === expected && expected > 0, `expected ${expected} blocks`);
  require(values.every(Number.isFinite), 'times must be finite');
  require(values.every(v => v >= 0), 'times must be nonnegative');
  const sorted = values.toSorted((a, b) => a - b);
  const quantile = p => { const n = (sorted.length - 1) * p, i = Math.floor(n); return sorted[i] + (sorted[Math.ceil(n)] - sorted[i]) * (n - i); };
  return { median: quantile(0.5), q1: quantile(0.25), q3: quantile(0.75), least: sorted[0] };
}
export function verdict(processes) {
  require(processes.length === 3, 'expected three processes');
  const perProcess = processes.map(p => statistics(p.ring, 40).median <= statistics(p.web, 40).median ? 'PASS' : 'MISSED');
  const ring = statistics(processes.flatMap(p => p.ring), 120), web = statistics(processes.flatMap(p => p.web), 120);
  return { perProcess, ring, web, verdict: perProcess.filter(v => v === 'PASS').length >= 2 && ring.median <= web.median ? 'PASS' : 'MISSED' };
}
// The scheduler resumes in timer tasks, so the measured RunMicrotasks intervals
// contain executor callbacks, not this harness's polling or reply verification.
export function measureBlocks(implementations, workload, environment, config = settings) {
  const { now, mark, schedule } = environment, results = [], ids = Object.fromEntries(Object.keys(implementations).map(k => [k, 2n]));
  const plan = Object.keys(implementations).map(name => ({ name, count: config.warmup, block: -1 }));
  for (let block = 0; block < config.blocks; block++) for (const name of order(block, !!implementations.floor)) plan.push({ name, count: config.frames, block });
  return new Promise((resolve, reject) => {
    let index = 0;
    const next = () => {
      if (index === plan.length) { resolve(results); return; }
      const { name, count, block } = plan[index++], implementation = implementations[name];
      const submissions = Array.from({ length: count }, () => ids[name]++), key = `${workload}:${name}:${block}`;
      const batches = []; let pollMs = 0, polls = 0;
      try {
        if (block >= 0) mark(`gpuring:${key}:start`);
        const start = now();
        for (const id of submissions) implementation.submit(id);
        const submitMs = now() - start, deadline = now() + 30000;
        const drain = () => {
          try {
            require(now() < deadline, `${key} drain timeout`);
            const began = now(), bytes = implementation.poll(), pending = implementation.pending();
            pollMs += now() - began; polls++; batches.push(bytes);
            if (pending) { schedule(drain); return; }
            if (block >= 0) mark(`gpuring:${key}:end`);
            implementation.verify(batches, submissions);
            if (block >= 0) results.push({ key, workload, implementation: name, block, frames: count, submitMs, pollMs, polls });
            schedule(next);
          } catch (error) { reject(error); }
        };
        schedule(drain);
      } catch (error) { reject(error); }
    };
    schedule(next);
  });
}
export function addDeferred(blocks, events) {
  const marks = events.filter(e => e.name?.startsWith('gpuring:'));
  const tasks = events.filter(e => e.name === 'RunMicrotasks');
  return blocks.map(block => {
    const starts = marks.filter(e => e.name === `gpuring:${block.key}:start`), ends = marks.filter(e => e.name === `gpuring:${block.key}:end`);
    require(starts.length === 1 && ends.length === 1, `${block.key} trace marks absent or duplicated`);
    const [start] = starts, [end] = ends;
    require(end.ts > start.ts && end.pid === start.pid && end.tid === start.tid, 'trace marks order or thread');
    let microtaskDurationUs = 0, microtaskBatches = 0, instantMicrotaskBatches = 0;
    for (const task of tasks) {
      if (task.pid !== start.pid || task.tid !== start.tid || task.ts < start.ts || task.ts >= end.ts) continue;
      if (task.ph === 'I') { instantMicrotaskBatches++; microtaskBatches++; continue; }
      require(task.ph === 'X' && Number.isFinite(task.dur) && task.dur >= 0, 'microtask duration missing');
      require(task.ts + task.dur <= end.ts, 'microtask straddles measurement boundary');
      microtaskDurationUs += task.dur; microtaskBatches++;
    }
    const submitUs = block.submitMs * 1000 / block.frames, pollUs = block.pollMs * 1000 / block.frames, microtaskUs = microtaskDurationUs / block.frames;
    return { ...block, microtaskDurationUs, microtaskBatches, instantMicrotaskBatches, submitUs, pollUs, microtaskUs, totalUs: submitUs + pollUs + microtaskUs };
  });
}
