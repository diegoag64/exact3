import { readFileSync, writeFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { frames, inputPoint, navigate, pageFor, servePublication, summarize, traceStart, until } from './bar-driver.mjs';

const count = 120;
const profiles = {
  linux_epyc_9454: { cpu_slowdown: 1 },
  mobile_lab: Bun.TOML.parse(readFileSync(resolve(import.meta.dir, '../../apps/web-fixture/bar.toml'), 'utf8')).profiles.mobile_lab,
};

export function moveFailures(label, moves) {
  if (moves.length !== count) return [`pointer-move/${label}: measured ${moves.length} of ${count} moves`];
  const next = moves.filter(move => move.next).length;
  if (next === count) return [];
  const worst = Math.max(0, ...moves.map(move => move.ms ?? 0));
  const missing = moves.filter(move => move.ms === null).length;
  return [`pointer-move/${label}: ${next}/${count} next frame; worst ${worst} ms; ${missing} without an observed outcome`];
}

// Join each renderer animation slice with its own Chromium presentation feedback.
export function presentedFrames(trace) {
  const feedback = new Map(trace.filter(e => e.name === 'AnimationFrame::Presentation' &&
    e.args?.begin_frame_id?.sequence_number > 0).map(e => [e.args.id, e]));
  const events = trace.filter(e => e.name === 'AnimationFrame' && ['b','e'].includes(e.ph)).sort((a,b) => a.ts - b.ts);
  let start;
  return events.flatMap(e => {
    if (e.ph === 'b') {
      start = e;
      return [];
    }
    const shown = start && feedback.get(start.args?.id);
    const id = shown?.args.begin_frame_id;
    const frame = shown && { start: start.ts, end: e.ts, shown: shown.ts, sequence: id.sequence_number, source: id.source_id };
    start = undefined;
    return frame ? [frame] : [];
  });
}

export function nextFrame(scheduled, input, shown) {
  const first = scheduled.find(frame => frame.frame_time_us >= input &&
    (frame.source_id >>> 0) === (shown.source >>> 0));
  return !!first && shown.sequence <= first.sequence_number;
}

export function scriptMillis(trace, from, to, url) {
  const intervals = trace.filter(e => e.name === 'FunctionCall' && e.ph === 'X' &&
    e.args?.data?.url === url && e.ts < to && e.ts + e.dur > from)
    .map(e => [Math.max(from, e.ts), Math.min(to, e.ts + e.dur)]).sort(([a],[b]) => a-b);
  let used = 0, end = from;
  for (const [a,b] of intervals) {
    used += Math.max(0, b - Math.max(a, end));
    end = Math.max(end, b);
  }
  return used / 1000;
}

function probe(pointFor) {
  const button = 'button[data-testid^="station-"]';
  const candidates = [...document.querySelectorAll(button)];
  candidates[0]?.scrollIntoView({ block: 'center', inline: 'nearest' });
  const v = visualViewport;
  const visible = candidates.map(node => [node, node.getBoundingClientRect()])
    .filter(([node, box]) => node.checkVisibility() && box.height > 0 &&
      box.top >= v.offsetTop && box.bottom <= v.offsetTop + v.height);
  const targets = visible.slice(0, 2).map(([node, box]) => ({ id: node.dataset.testid, point: pointFor(box, v) }));
  if (targets.length !== 2) throw Error('The station list needs two visible hover targets');
  const reading = globalThis.moveReading = { updates: [], pointer: [] };
  const mark = () => {
    const hot = document.querySelector('[data-testid^="station-hot-"]')?.closest(button)?.dataset.testid ?? null;
    if (hot !== reading.hot) {
      reading.hot = hot;
      reading.updates.push({ target: hot, at: performance.mark('bar-hover-state').startTime });
    }
  };
  new MutationObserver(mark).observe(document.querySelector('[data-testid="stations-screen"]'),
    { childList: true, subtree: true, attributes: true, attributeFilter: ['data-testid', 'style'] });
  document.addEventListener('pointermove', event => {
    if (event.isTrusted) reading.pointer.push({ target: event.target.closest(button)?.dataset.testid, at: event.timeStamp });
  }, { capture: true, passive: true });
  reading.origin = performance.timeOrigin;
  return targets;
}

function forTrace(sent, reading, trace, url, period) {
  const clock = trace.find(e => e.name === 'bar-move-clock');
  if (!clock) throw Error('missing trace clock mark');
  const renderer = trace.filter(e => e.pid === clock.pid && e.tid === clock.tid);
  const time = at => clock.ts + (at - reading.clock) * 1000;
  const presentations = presentedFrames(renderer);
  if (!presentations.length) throw Error('missing presentation feedback');
  const scheduled = trace.filter(e => e.pid === clock.pid && e.name === 'Scheduler::BeginFrame' && e.args?.args)
    .map(e => e.args.args).sort((a,b) => a.frame_time_us - b.frame_time_us);
  if (!scheduled.length) throw Error('missing compositor frame schedule');
  const native = trace.filter(e => e.name === 'InputLatency::MouseMove' && e.ph === 'b').length;
  if (native !== sent.length) throw Error(`Chrome recorded ${native} of ${sent.length} dispatched mouse moves`);
  const moves = sent.map((send, i) => {
    const due = send.epoch - reading.origin;
    const nextDue = sent[i+1] ? sent[i+1].epoch - reading.origin : due + period;
    const observed = reading.pointer.find(p => p.target === send.target && p.at >= due - 1.1 && p.at < nextDue - 1.1);
    const until = sent[i+2] ? sent[i+2].epoch - reading.origin : Infinity;
    const update = observed && reading.updates.find(u => u.at >= observed.at && u.at < until && u.target === send.target);
    const shown = update && presentations.find(frame => frame.end >= time(update.at) && frame.shown >= time(update.at));
    const ms = shown ? Number(((shown.shown - time(observed.at)) / 1000).toFixed(3)) : null;
    return { move: i+1, target: send.target, trusted: !!observed, ms,
      next: !!shown && nextFrame(scheduled, time(observed.at), shown),
      script_ms: scriptMillis(renderer, time(due), time(nextDue), url) };
  });
  return { moves, presentations: presentations.length, native };
}

async function sample(profile, server, tracePath) {
  const p = await pageFor(profile);
  let finish;
  try {
    const url = new URL('/stations', server.url).href;
    await navigate(p, url, 'stations-screen');
    const targets = await p.evaluate(`(${probe})(${inputPoint})`);
    // Check that the published behaviour reacts to this input before arming the clock.
    const move = (point, epoch = Date.now()) => p.call('Input.dispatchMouseEvent', {
      type: 'mouseMoved', ...point, timestamp: epoch / 1000,
    });
    await move(targets[1].point);
    await until(p, `self.moveReading.hot === ${JSON.stringify(targets[1].id)}`);
    const period = await p.evaluate(`new Promise(done => {
      const points = [];
      const read = t => {
        points.push(t);
        if (points.length < 25) requestAnimationFrame(read);
        else done(points.slice(1).map((end, i) => end - points[i]).sort((a,b) => a-b)[12]);
      };
      requestAnimationFrame(read);
    })`);
    if (!Number.isFinite(period) || period <= 0) throw Error('missing display cadence');
    finish = await traceStart(p, ['blink.user_timing', 'cc', 'viz', 'input', 'latencyInfo']);
    await p.evaluate("moveReading.clock = performance.mark('bar-move-clock').startTime");
    const started = performance.now(), sent = [], pending = [];
    for (let i=0; i<count; i++) {
      const wait = started + (i+1) * period - performance.now();
      if (wait > 0) await Bun.sleep(wait);
      const epoch = Date.now(), target = targets[i % targets.length];
      sent.push({ epoch, target: target.id });
      pending.push(move(target.point, epoch));
    }
    await Promise.all(pending);
    await frames(p);
    await frames(p);
    const reading = await p.evaluate('self.moveReading');
    const trace = await finish();
    finish = null;
    if (tracePath) writeFileSync(tracePath, JSON.stringify(trace));
    const { moves, presentations, native } = forTrace(sent, reading, trace, url, period);
    const duration = moves.map(m => m.ms).filter(Number.isFinite);
    return { period, input_count: native, trusted_dom_pointer: moves.filter(m => m.trusted).length,
      interval: summarize(sent.slice(1).map((event, i) => event.epoch - sent[i].epoch)),
      app_updates: reading.updates.filter(u => u.at >= reading.clock).length, presentations, moves,
      next: moves.filter(m => m.next).length, worst_ms: duration.length ? Math.max(...duration) : null,
      script: summarize(moves.map(m => m.script_ms)) };
  } finally {
    if (finish) await finish();
    await p.close();
  }
}

if (import.meta.main) {
  const [site, output, publication = 'release', only, trace] = process.argv.slice(2);
  if (!site || !output) throw Error('Pass the Caltrain publication directory and the output JSON path');
  const { server } = servePublication(site);
  const readings = [], findings = [];
  try {
    for (const [name, profile] of Object.entries(profiles)) {
      if (only && only !== name) continue;
      try {
        const row = await sample(profile, server, trace);
        readings.push({ publication, profile: name, ...row });
        findings.push(...moveFailures(`${publication}/${name}`, row.moves));
        console.info(JSON.stringify({ publication, profile: name, period: row.period, next: row.next,
          worst_ms: row.worst_ms, app_updates: row.app_updates, trusted_dom_pointer: row.trusted_dom_pointer, script: row.script }));
      } catch (error) { findings.push(`pointer-move/${publication}/${name}: ${error.message}`); }
    }
    if (!readings.length && !findings.length) findings.push(`pointer-move: unknown profile ${only}`);
    writeFileSync(output, JSON.stringify({ readings, findings }, null, 2));
    for (const finding of findings) console.info(finding);
    process.exitCode = findings.length ? 1 : 0;
  } finally { server.stop(true); }
}
