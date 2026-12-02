import '../../web/bun-pin.mjs';
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { slotDuration } from './reading.mjs';

const sum = values => values.reduce((a, b) => a + b, 0);
const valid = n => Number.isFinite(n) && n >= 0;

export function totals(reading) {
  const collect = values => ({ sum: sum(values), count: values.length });
  return {
    calls: collect(reading.ticks.map(t => t.ms)),
    ticks: { sum: sum(reading.ticks.filter(t => t.n > 0).map(t => t.ms)), count: sum(reading.ticks.map(t => t.n)) },
    frames: collect(reading.frames.map(f => f.ms)),
    submits: collect(reading.frames.filter(f => f.submitMs != null).map(f => f.submitMs)),
    intervals: collect(reading.intervals),
  };
}
function stats(rows, resolution) {
  rows.sort((a, b) => a.ms - b.ms);
  const count = sum(rows.map(r => r.n)), total = sum(rows.map(r => r.ms * r.n));
  const percentile = p => {
    let rank = Math.ceil(count * p);
    for (const { n, ms } of rows) if ((rank -= n) <= 0) return ms;
  };
  const display = ms => Math.max(resolution, Math.round(ms / resolution) * resolution);
  const rawP95 = percentile(0.95);
  return { sum: total, count, mean: total / count, p50: display(percentile(0.5)), p95: display(rawP95), rawP95, resolution };
}
export function closingRest(r) {
  const last = r.frames?.at(-1);
  return last?.restAfter === true && r.ticks?.at(-1)?.resting !== false ? r.startMs + r.elapsedMs - last.at : null;
}
export function summarize(r) {
  if (r.scope === 'sitting' && r.outcome?.state === 'stopped') return { scope: 'sitting', outcome: r.outcome };
  assert(!r.outcome || ['completed', 'incomplete'].includes(r.outcome.state), 'stopped reading: ' + (r.outcome?.reason ?? 'repeat the sitting'));
  const q = r.workerResolutionMs;
  assert(q > 0 && Number.isFinite(q) && Number.isFinite(r.pageResolutionMs) && r.pageResolutionMs > 0, 'measure both timer resolutions');
  assert(r.ticks?.length && r.ticks.every(t => valid(t.ms) && Number.isSafeInteger(t.n) && t.n >= 0 && typeof t.input === 'boolean'), 'missing or invalid tick samples; check the live export wrapper');
  assert(r.frames?.length && r.frames.every(f => valid(f.ms) && (f.submitMs === null || valid(f.submitMs))), 'missing or invalid frame samples; check the frame wrapper');
  const inputs = sum(r.ticks.filter(t => t.input).map(t => t.n));
  assert(r.intervals?.length && r.intervals.every(ms => valid(ms)), 'record consecutive animation frames');
  const total = totals(r);
  if (r.totals) assert.deepEqual(r.totals, total, 'saved counts and sums must agree with the samples');
  if (r.routeSlots !== undefined) {
    assert(Array.isArray(r.routeSlots) && r.routeSlots.length === 60000 / slotDuration(r.game) &&
      r.routeSlots.every(s => s === 'run' || s === 'missed'), 'record each scripted route slot as run or missed');
    const missedSlots = r.routeSlots.flatMap((s, i) => s === 'missed' ? [i] : []);
    if (missedSlots.length) return { game: r.game, trees: r.trees, device: r.device, route: 'incomplete', missedSlots };
  }
  assert(r.outcome?.state !== 'incomplete', 'record the missed route slots');
  assert(inputs, 'zero ticks with input; check the scripted route');
  if (r.game === 'watchfire') {
    assert([10000, 64000].includes(r.trees), 'select the measured forest size');
    assert(r.carriedLogs > 0, 'no logs collected; reach and fell a pine during the route');
  }
  const submits = r.frames.filter(f => f.submitMs !== null);
  assert(submits.length, 'missing queue submits; check the queue wrapper');
  const advancing = r.ticks.filter(t => t.n);
  const bar = r.game === 'drift' ? 4 : 12;
  const amortised = stats(advancing.map(t => ({ ms: t.ms / t.n, n: t.n })), q);
  const conservative = stats(advancing.map(t => ({ ms: t.ms, n: t.n })), q);
  const percentiles = ({ p50, p95 }) => ({ p50, p95 });
  const tick = {
    ...total.ticks, mean: total.ticks.sum / total.ticks.count, resolution: q, amortised: percentiles(amortised),
    conservative: percentiles(conservative), longestCallMs: r.ticks.reduce((m, t) => Math.max(m, t.ms), 0),
    callsOverBar: r.ticks.filter(t => t.ms > bar).length, advancingCallP95: stats(advancing.map(t => ({ ms: t.ms, n: 1 })), q).p95
  };
  const tickBarVerdict = conservative.rawP95 < bar ? 'under' : amortised.rawP95 > bar ? 'over by the batch rule' : 'not established';
  const frame = stats(r.frames.map(f => ({ ms: f.ms, n: 1 })), q);
  const submit = stats(submits.map(f => ({ ms: f.submitMs, n: 1 })), q);
  return {
    game: r.game, trees: r.trees, device: r.device, thermalStartIndex: r.thermalStartIndex, hostStartupMs: r.firstFrameMs, startup: startupSplit(r),
    route: r.routeSlots ? 'complete' : 'unrecorded', closingRestMs: closingRest(r), tick, tickBarMs: bar, tickBarVerdict, frame, submit, ticksWithInput: inputs,
    driverClock: { resolutionMs: r.pageResolutionMs, meanIntervalMs: total.intervals.sum / total.intervals.count,
      callbacksPerSecond: total.intervals.count * 1000 / r.elapsedMs },
    workerBuildsPerSecond: r.frames.length * 1000 / r.elapsedMs, workerBuildGaps: pacing(r.frames, q)
  };
}
function pacing(frames, resolution) {
  assert(frames.every((f, i) => valid(f.at) && (!i || f.at >= frames[i - 1].at)),
    'record ordered worker frame timestamps');
  const known = frames[0].restAfter !== undefined;
  assert(frames.every(f => known ? typeof f.restAfter === 'boolean' : f.restAfter === undefined),
    'record rest answers for the whole worker sample');
  if (frames.length < 2) return null;
  const gaps = frames.slice(1).map((f, i) => f.at - frames[i].at);
  const active = known ? gaps.filter((_, i) => !frames[i].restAfter) : gaps;
  const binMs = Math.max(0.25, resolution), bins = new Map();
  gaps.sort((a, b) => a - b);
  let period, largestBin = 0;
  for (const ms of gaps) {
    const center = Math.round(ms / binMs) * binMs;
    const count = (bins.get(center) ?? 0) + 1;
    bins.set(center, count);
    if (count > largestBin) { period = center; largestBin = count; }
  }
  const shares = sample => {
    const above = factor => sample.length && period > 0 ? sample.filter(ms => ms > period * factor).length / sample.length : null;
    return {late: above(1.5), missed: above(2.5)};
  };
  const middle = (gaps.length - 1) / 2;
  const p50 = (gaps[Math.floor(middle)] + gaps[Math.ceil(middle)]) / 2;
  return {binMs, period, p50, p95: gaps[Math.ceil(0.95 * gaps.length) - 1], longest: gaps.at(-1),
    over100: gaps.filter(ms => ms > 100).length, over250: gaps.filter(ms => ms > 250).length,
    rests: known ? gaps.length - active.length : null, ...shares(active),
    through250: known ? null : shares(gaps.filter(ms => ms <= 250))};
}
function startupSplit(r) {
  const marks = r.startup ?? {}, end = r.firstFrameMs;
  const spans = [['navigation to response end', { start: 0, end: marks.documentResponseEnd }], ['module fetch', marks.moduleFetch],
  ['adapter request', marks.adapter], ['device request', marks.device]].filter(([, s]) => s && valid(s.start) && valid(s.end));
  const points = [marks.workerStart, marks.firstTick, marks.firstSubmit, ...spans.flatMap(([, s]) => [s.start, s.end])];
  const times = [0, ...new Set(points.filter(t => t > 0 && t < end).sort((a, b) => a - b)), end];
  const intervals = times.slice(1).map((to, i) => {
    const from = times[i];
    const active = spans.filter(([, s]) => s.start <= from && s.end >= to).map(([name]) => name);
    return { from, to, ms: to - from, label: active.join(' + ') || 'unattributed' };
  });
  return { marks, intervals };
}
const table = (headers, lines) => [headers, headers.map(() => '---'), ...lines].map(cells => '| ' + cells.join(' | ') + ' |').join('\n');
const game = r => r.game + (r.trees ? ' ' + r.trees : '');
export function markdown(rows) {
  const sections = [];
  for (const [route, title] of [['complete', 'Complete routes'], ['unrecorded', 'Route coverage unrecorded']]) {
    const group = rows.filter(r => r.route === route);
    if (group.length) sections.push('## ' + title, measurements(group));
  }
  const partial = rows.filter(r => r.route === 'incomplete');
  if (partial.length) sections.push('## Incomplete routes', table(['Game', 'Missed slots (zero based)'],
    partial.map(r => [game(r), r.missedSlots.join(', ')])));
  for (const r of rows.filter(r => r.scope === 'sitting')) sections.push('Sitting stopped: ' + r.outcome.reason);
  return sections.join('\n\n');
}
function measurements(rows) {
  const fmt = n => Number.isFinite(n) ? String(Number(n.toPrecision(4))) : 'unavailable';
  const pair = s => fmt(s.p50) + ' / ' + fmt(s.p95);
  const shares = s => Number.isFinite(s?.late) ? [s.late, s.missed].map(v => fmt(100 * v) + '%').join(' / ') : 'unavailable';
  const stamp = ms => Number.isFinite(ms) ? String(Math.round(ms * 1000) / 1000) : 'unavailable';
  const timeline = ({ marks, intervals }) => {
    const events = [[marks.documentResponseEnd, 'document response end'], [marks.workerStart, 'worker prelude entry'],
    [marks.firstTick, 'first tick call'], [marks.firstSubmit, 'first returning submit'], [marks.hostStamp, 'host stamp']];
    for (const [name, span] of [['module fetch', marks.moduleFetch], ['adapter', marks.adapter], ['device', marks.device]]) {
      if (span) events.push([span.start, name + ' start'], [span.end, name + ' end']);
    }
    return intervals.map(({ label, from, to }) => {
      const at = events.filter(([ms]) => ms === to).map(([, name]) => name);
      const duration = (Math.round(1000 * to) - Math.round(1000 * from)) / 1000;
      return label + ' ' + duration + (at.length ? ' (' + at.join(', ') + ')' : '');
    }).join(' → ');
  };
  return [table(['Game', 'Device', 'Exact tick mean ms', 'Amortised p50 / p95 ms', 'Conservative p50 / p95 ms',
    'Longest call ms', 'Calls over bar', 'Advancing call p95 ms', 'p95 bar ms', 'Worker quantum ms'], rows.map(r => [
      game(r), r.device.model.replaceAll('|', '/'), fmt(r.tick.mean), pair(r.tick.amortised), pair(r.tick.conservative),
      stamp(r.tick.longestCallMs), r.tick.callsOverBar, fmt(r.tick.advancingCallP95), r.tickBarMs + ' (' + r.tickBarVerdict + ')', fmt(r.tick.resolution)])),
  table(['Game', 'Module frame call mean / p95 ms', 'Frame entry to first returning submit mean ms', 'Battery °C start → end'], rows.map(r => {
      const temp = r.device.thermal;
      return [game(r), fmt(r.frame.mean) + ' / ' + fmt(r.frame.p95), fmt(r.submit.mean),
      Array.isArray(temp) && temp.length ? temp[r.thermalStartIndex ?? 0].c + ' → ' + temp.at(-1).c : temp ?? 'unavailable'];
    })),
  table(['Game', 'Worker frame builds/s (presentation unobserved)', 'Modal gap (bin width) ms', 'Gap median / p95 ms',
    'Rest gaps', 'Shares >1.5× / >2.5× mode, reported rests excluded', 'Same shares for gaps ≤250 ms when rests unrecorded',
    'Gaps >100 / >250 ms', 'Longest gap ms', 'Last build to end in a reported closing rest ms'], rows.map(r => {
      const p = r.workerBuildGaps;
      return [game(r), fmt(r.workerBuildsPerSecond), p ? fmt(p.period) + ' (' + fmt(p.binMs) + ')' : 'unavailable',
        p ? stamp(p.p50) + ' / ' + stamp(p.p95) : 'unavailable', p?.rests ?? 'unrecorded', shares(p),
        p?.through250 ? shares(p.through250) : '—', p ? p.over100 + ' / ' + p.over250 : '0 / 0', stamp(p?.longest), stamp(r.closingRestMs)];
    })),
  table(['Game', 'Host start-up stamp ms', 'Worker prelude entry / first tick / first returning submit ms', 'Module fetch start / end ms and transferred bytes', 'Intervals to host stamp (ms, in time order)'],
    rows.map(r => {
      const m = r.startup.marks, f = m.moduleFetch;
      return [game(r), stamp(r.hostStartupMs), [m.workerStart, m.firstTick, m.firstSubmit].map(stamp).join(' / '),
      f ? fmt(f.start) + ' / ' + fmt(f.end) + ', ' + f.transferSize + ' B' : 'unavailable',
      timeline(r.startup)];
    }))].join('\n\n');
}
if (import.meta.main) {
  const args = process.argv.slice(2), files = args.filter(v => v !== '--json');
  assert(files.length, 'pass one or more reading files');
  const rows = [];
  for (const file of files) for (const line of (await readFile(file, 'utf8')).trim().split('\n')) rows.push(summarize(JSON.parse(line)));
  console.log(args.includes('--json') ? JSON.stringify(rows, null, 2) : markdown(rows));
}
