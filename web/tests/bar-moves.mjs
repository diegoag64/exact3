import { readFileSync, writeFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { execFileSync } from 'node:child_process';
import { controlPoint, frames, navigate, pageFor, presentationVerdict, servePublication, summarize, traceStart, until } from './bar-driver.mjs';
import { firstPaintAfter, frameCategories, frameTiming, observedRefreshes, paintCategory, rendererAt, rendererFrames, scriptWork, taggedPaintKey } from './bar-frames.mjs';

const count = 120;
const profiles = {
  unthrottled: { cpu_slowdown: 1 },
  mobile_lab: Bun.TOML.parse(readFileSync(resolve(import.meta.dir, '../../apps/web-fixture/bar.toml'), 'utf8')).profiles.mobile_lab,
};

export function moveFailures(label, moves) {
  return moveVerdict(label, moves).failures;
}

function moveVerdict(label, moves) {
  const prefix = `pointer-move/${label}`;
  const failures = new Map();
  const reasons = moves.length === count ? [] : [`${prefix}: measured ${moves.length} of ${count} moves`];
  const misses = [], repetitions = new Map();
  for (const [sample, move] of moves.entries()) {
    const kind = 'pointer-move', description = move.target ?? 'changed row';
    const leg = `${kind}/${description}`;
    repetitions.set(leg, (repetitions.get(leg) ?? 0) + 1);
    if (['browser-coalesced', 'superseded', 'unchanged'].includes(move.status)) continue;
    if (move.status === 'presented' && move.next === true && Number.isFinite(move.boundaries) &&
        move.boundaries <= 1 && move.classification !== 'LATE WORK') continue;
    if (move.status === 'presented' && move.classification) {
      misses.push({ label: `${prefix}/${sample + 1}`, sample, kind, description, hardware: move.hardware,
        classification: move.classification, evidence: move.evidence, allowable: !!move.evidence,
        task_end: move.task_end, commit: move.commit, deadline: move.deadline, shown: move.frame?.shown,
        failure: move.classification === 'LATE WORK' ? 'event task or paint commit exceeded the first deadline' :
          (move.next ? `presented after ${move.boundaries} frame boundaries` : 'missed the first presentation opportunity') });
      continue;
    }
    const reason = move.status === 'presented' ? (!Number.isFinite(move.boundaries) || move.next == null
      ? 'without cadence' : 'late') : move.status;
    failures.set(reason, (failures.get(reason) ?? 0) + 1);
  }
  if (!moves.some(move => move.status === 'presented')) failures.set('presented changed rows', 0);
  if (failures.size) reasons.push(`${prefix}: ${[...failures].map(([reason, n]) => `${n} ${reason}`).join(', ')}`);
  const verdict = presentationVerdict(misses, moves.length, repetitions);
  return { ...verdict, failures: [...reasons, ...verdict.failures] };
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

export function associateMoves(deliveries, changes, frames, initial, final = changes.at(-1)?.target ?? initial) {
  const writes = changes.map(change => ({
    ...change, owner: deliveries.findLastIndex(delivery => delivery.at <= change.at),
    frame: firstPaintAfter(frames, change.at),
  }));
  const shown = writes.filter((write, i) => {
    const nodes = write.nodes ?? [write.node];
    return nodes.length && Number.isFinite(write.frame?.shown) && write.frame.shown !== writes[i + 1]?.frame?.shown &&
      nodes.every(node => write.frame.paintNodes?.includes(node));
  });
  return deliveries.map((delivery, index) => {
    const frame = frames.find(frame => delivery.at < (frame.paint ?? frame.end));
    const owned = writes.filter(write => write.owner === index);
    const last = owned.at(-1);
    const before = writes.findLast(write => write.at <= delivery.at)?.target ?? initial;
    const cutoff = frame?.paint ?? frame?.end;
    const terminal = index === deliveries.length - 1;
    let status;
    if (delivery.at === undefined || !frame) status = 'missing delivery frame';
    else if (last) status = last.target === delivery.target && shown.includes(last) ? 'presented' : 'unpresented';
    else if (deliveries[index + 1]?.at < cutoff) status = 'superseded';
    else status = delivery.target === before ? 'unchanged' : 'missing change';
    if (terminal && status === 'unchanged' &&
        (delivery.target !== final || delivery.target !== (shown.at(-1)?.target ?? initial))) status = 'missing change';
    if (terminal && status === 'presented' && delivery.target !== final) status = 'missing change';
    return { status, write: last?.at, frame: last?.frame, paint_clients: last?.nodes,
      before, ...(terminal && { final }), delivery_frame: frame?.sequence };
  });
}

function probe(tagPaint) {
  const button = 'button[data-testid^="station-"]';
  const candidates = [...document.querySelectorAll(button)];
  candidates[0]?.scrollIntoView({ block: 'center', inline: 'nearest' });
  const v = visualViewport;
  const visible = candidates.map(node => [node, node.getBoundingClientRect()])
    .filter(([node, box]) => node.checkVisibility() && box.height > 0 &&
      box.top >= v.offsetTop && box.bottom <= v.offsetTop + v.height);
  const rows = visible.slice(0, 2).map(([node], index) => ({
    node: node.firstElementChild, id: node.dataset.testid,
    key: tagPaint(node.firstElementChild, 'bar-hover-row-' + index),
  }));
  if (rows.length !== 2) throw Error('The station list needs two visible hover targets');
  const reading = globalThis.moveReading = { updates: [], pointer: [], paintKeys: rows.map(row => row.key) };
  const colors = () => rows.map(row => getComputedStyle(row.node).backgroundColor);
  const hot = values => {
    const active = rows.filter((row, i) => values[i] !== 'rgba(0, 0, 0, 0)');
    return active.length === 1 ? active[0].id : null;
  };
  let last = colors();
  reading.hot = hot(last);
  globalThis.barMoveFinal = () => hot(colors());
  const observer = new MutationObserver(() => {
    const current = colors();
    const nodes = rows.filter((row, i) => last[i] !== current[i]).map(row => row.key);
    if (!nodes.length) return;
    reading.hot = hot(current);
    performance.mark('bar-hover-state-' + reading.updates.length);
    reading.updates.push({ target: reading.hot, nodes, colors: current });
    last = current;
  });
  for (const { node } of rows) observer.observe(node,
    { attributes: true, attributeFilter: ['style', 'class', 'data-testid'] });
  document.addEventListener('pointermove', event => {
    if (!event.isTrusted) return;
    const samples = event.getCoalescedEvents();
    performance.mark('bar-pointer-' + reading.pointer.length);
    reading.pointer.push({ target: event.target.closest(button)?.dataset.testid,
      samples: (samples.length ? samples : [event]).map(e => ({ at: e.timeStamp, x: e.clientX, y: e.clientY })) });
  }, { capture: true, passive: true });
  return rows.map(({ id }) => id);
}

function forTrace(sent, reading, trace, url) {
  const { clock, renderer } = rendererAt(trace, 'bar-move-clock');
  const marks = new Map(renderer.filter(event => event.name.startsWith('bar-')).map(event => [event.name, event.ts]));
  const native = trace.filter(e => e.name === 'InputLatency::MouseMove' && e.ph === 'b').sort((a,b) => a.ts - b.ts);
  if (native.length !== sent.length) throw Error(`Chrome recorded ${native.length} of ${sent.length} dispatched mouse moves`);
  const shownFrames = rendererFrames(trace, renderer, reading.paintKeys);
  const refreshes = observedRefreshes(trace, renderer);
  const presentations = shownFrames.filter(frame => frame.shown !== undefined).length;
  if (!presentations) throw Error('missing presentation feedback');
  const tracked = new Map();
  const time = at => clock.ts + (at - reading.clock) * 1000;
  const deliveries = reading.pointer.map(({ target, samples }, index) => {
    for (const [i, sample] of samples.entries()) {
      const match = native.findIndex(({ ts }, raw) => {
        const { point } = sent[raw];
        return !tracked.has(raw) && Math.abs(ts - time(sample.at)) < 200 &&
          Math.round(point.x) === sample.x && Math.round(point.y) === sample.y;
      });
      if (match < 0) throw Error(`Cannot join trusted move sample at ${sample.at} ms to original input`);
      tracked.set(match, { index, coalesced: i < samples.length - 1 });
    }
    return { target, at: marks.get('bar-pointer-' + index) };
  });
  const changes = reading.updates.map((update, index) => ({ ...update, at: marks.get('bar-hover-state-' + index) }));
  if ([...deliveries, ...changes].some(row => !Number.isFinite(row.at))) throw Error('missing pointer or DOM trace mark');
  const outcomes = associateMoves(deliveries, changes, shownFrames, reading.initial, reading.final);
  const moves = native.map((sample, i) => {
    const joined = tracked.get(i), delivery = joined && deliveries[joined.index], result = joined && outcomes[joined.index];
    const components = sample.args?.chrome_latency_info?.component_info ?? [];
    const stamp = kind => components.find(row => row.component_type === 'COMPONENT_INPUT_EVENT_LATENCY_' + kind)?.time_us;
    const base = { move: i + 1, target: sent[i].target, hardware: sample.ts, browser_input: stamp('BEGIN_RWH'),
      renderer_input: stamp('RENDERER_MAIN'), delivered: delivery?.at };
    if (!joined) return { ...base, status: 'undelivered', ms: null };
    if (joined.coalesced) return { ...base, status: 'browser-coalesced', ms: null, delivery_frame: result.delivery_frame };
    const dispatch = renderer.find(e => e.name === 'EventHandler::handleMouseMoveEvent' && e.ph === 'X' &&
      e.ts <= delivery.at && delivery.at <= e.ts + e.dur);
    const listeners = dispatch && scriptWork(renderer, dispatch.ts, dispatch.ts + dispatch.dur, url);
    const end = shownFrames.find(frame => frame.sequence === result.delivery_frame)?.end;
    const settle = result.status !== 'superseded' && end && scriptWork(renderer, delivery.at, end, url);
    const task = renderer.find(e => e.name === 'RunTask' && e.ph === 'X' &&
      e.ts <= delivery.at && delivery.at < e.ts + e.dur);
    const taskEnd = task && task.ts + task.dur;
    const timing = frameTiming(sample.ts, taskEnd, result.frame,
      refreshes.get(result.frame?.source >>> 0), base.browser_input,
      result.frame?.sequence === result.delivery_frame && result.frame?.presented_sequence === result.frame?.sequence &&
      result.frame?.start <= delivery.at);
    return { ...base, ...result, observed_target: delivery.target, ...timing, task_end: taskEnd, listeners, settle,
      status: delivery.target !== base.target ? 'retargeted' : result.status };
  });
  return { moves, presentations };
}

async function sample(profile, server, tracePath) {
  const p = await pageFor(profile);
  let finish;
  try {
    const url = new URL('/stations', server.url).href;
    await navigate(p, url, 'stations-screen');
    const targets = await p.evaluate(`(${probe})(${taggedPaintKey})`);
    // Check that the published behaviour reacts to this input before arming the clock.
    const move = (point, epoch = Date.now()) => p.call('Input.dispatchMouseEvent', {
      type: 'mouseMoved', ...point, timestamp: epoch / 1000,
    });
    await move(await controlPoint(p, targets[1]));
    await until(p, `self.moveReading.hot === ${JSON.stringify(targets[1])}`);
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
    finish = await traceStart(p, [...frameCategories, 'blink', paintCategory]);
    await p.evaluate(`moveReading.pointer.length = moveReading.updates.length = 0;
      moveReading.initial = moveReading.hot;
      moveReading.clock = performance.mark('bar-move-clock').startTime`);
    const started = performance.now(), sent = [], pending = [];
    for (let i=0; i<count; i++) {
      const wait = started + (i+1) * period - performance.now();
      if (wait > 0) await Bun.sleep(wait);
      const target = targets[i % targets.length], point = await controlPoint(p, target);
      const epoch = performance.timeOrigin + performance.now();
      sent.push({ epoch, target, point });
      pending.push(move(point, epoch));
    }
    await Promise.all(pending);
    await frames(p);
    await frames(p);
    const reading = await p.evaluate('({ ...self.moveReading, final: barMoveFinal() })');
    const trace = await finish();
    finish = null;
    if (tracePath) writeFileSync(tracePath, JSON.stringify(trace));
    const { moves, presentations } = forTrace(sent, reading, trace, url);
    const duration = moves.map(m => m.ms).filter(Number.isFinite);
    return { period, surface: p.surface, browser: (await p.browser.cdp.send('Browser.getVersion')).product,
      input_count: moves.length, trusted_dom_pointer: reading.pointer.length,
      interval: summarize(sent.slice(1).map((event, i) => event.epoch - sent[i].epoch)),
      app_updates: reading.updates.length, presentations, moves,
      statuses: moves.reduce((counts, move) => ({ ...counts, [move.status]: (counts[move.status] ?? 0) + 1 }), {}),
      next: moves.filter(m => m.status === 'presented' && m.next && m.boundaries <= 1).length,
      browser_ingress: moves.filter(move => move.ingress).map(move => move.move),
      worst_ms: duration.length ? Math.max(...duration) : null };
  } finally {
    if (finish) await finish();
    await p.close();
  }
}

if (import.meta.main) {
  const [site, output, publication = 'release', only, trace] = process.argv.slice(2);
  if (!site || !output) throw Error('Pass the Caltrain publication directory and the output JSON path');
  if (trace && !only) throw Error('Select a single profile when saving a trace');
  const { server } = servePublication(site);
  const readings = [], findings = [];
  const load = () => execFileSync('uptime', { encoding: 'utf8' }).trim();
  try {
    for (const [name, profile] of Object.entries(profiles)) {
      if (only && only !== name) continue;
      try {
        const load_start = load();
        const row = { ...await sample(profile, server, trace), load_start, load_end: load() };
        const { failures, ...input_presentation } = moveVerdict(`${publication}/${name}`, row.moves);
        readings.push({ publication, profile: name, ...row, input_presentation });
        findings.push(...failures);
        console.info(JSON.stringify({ publication, profile: name, period: row.period, next: row.next,
          worst_ms: row.worst_ms, app_updates: row.app_updates, trusted_dom_pointer: row.trusted_dom_pointer,
          statuses: row.statuses, 'LATE WORK': input_presentation.late_work,
          'LATE PRESENTATION': input_presentation.late_presentation, allowance: input_presentation.allowance }));
      } catch (error) { findings.push(`pointer-move/${publication}/${name}: ${error.message}`); }
    }
    if (!readings.length && !findings.length) findings.push(`pointer-move: unknown profile ${only}`);
    writeFileSync(output, JSON.stringify({ readings, findings }, null, 2));
    for (const finding of findings) console.info(finding);
    process.exitCode = findings.length ? 1 : 0;
  } finally { server.stop(true); }
}
