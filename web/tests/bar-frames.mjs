export const frameCategories = ['blink.user_timing', 'cc', 'viz', 'toplevel', 'input', 'latencyInfo'];

export function rendererAt(trace, marker) {
  const clock = trace.find(event => event.name === marker);
  if (!clock) throw Error(`Missing renderer trace mark ${marker}`);
  const renderer = trace.filter(event => event.pid === clock.pid && event.tid === clock.tid)
    .sort((a, b) => a.ts - b.ts);
  return { clock, renderer };
}

const sliceEnd = event => event.ts + event.dur;

function duration(slices, start, length) {
  const ordered = slices.filter(event => Number.isFinite(event[start])).sort((a, b) => a[start] - b[start]);
  let covered = 0, end = -Infinity;
  for (const event of ordered) {
    const from = event[start], to = from + (event[length] ?? 0);
    covered += Math.max(0, to - Math.max(from, end));
    end = Math.max(end, to);
  }
  return covered / 1000;
}

export function scriptWork(renderer, from, to, url) {
  const origin = new URL(url).origin;
  const calls = renderer.filter(event => event.name === 'FunctionCall' && event.ph === 'X' &&
    event.ts >= from && sliceEnd(event) <= to && event.args?.data?.url?.startsWith(origin + '/'));
  const clocked = calls.filter(event => Number.isFinite(event.tts));
  const wall_ms = duration(calls, 'ts', 'dur');
  return {
    wall_ms,
    cpu_ms: duration(clocked, 'tts', 'tdur'),
    unclocked_wall_ms: Math.round((wall_ms - duration(clocked, 'ts', 'dur')) * 1000) / 1000,
    calls: calls.map(event => ({ start: event.ts, end: sliceEnd(event),
      cpu_us: Number.isFinite(event.tts) ? event.tdur ?? 0 : null,
      name: event.args.data.functionName })),
  };
}

export const paintCategory = 'disabled-by-default-blink.invalidation';

export function taggedPaintKey(node, key) {
  if (!node || node.id || document.getElementById(key)) throw Error('Cannot identify the measured paint client');
  node.id = key;
  return key;
}

function frameSlots(trace, renderer) {
  const main = trace.filter(event => event.name === 'Scheduler::BeginFrame' &&
    event.pid === renderer[0]?.pid && event.args?.args);
  const sources = new Set(main.map(event => event.args.args.source_id));
  const display = trace.filter(event => event.name === 'DisplayScheduler::BeginFrame' &&
    sources.has(event.args?.args?.source_id));
  return [...main, ...display].map(event => ({ ...event.args.args, at: event.ts }));
}

export function rendererFrames(trace, renderer, paintKeys = []) {
  const reported = new Map(renderer.filter(event => event.name === 'AnimationFrame::Presentation' &&
    event.args?.begin_frame_id?.sequence_number > 0).map(event => [event.args.id, event]));
  const started = renderer.filter(event => event.name === 'AnimationFrame' && event.ph === 'b' &&
    event.args?.animation_frame_timing_info?.begin_frame_id?.sequence_number > 0);
  const scheduled = frameSlots(trace, renderer);
  const invalidations = trace.filter(event => event.name === 'InvalidateDisplayItemClient' &&
    ((event.pid === renderer[0]?.pid && event.tid === renderer[0]?.tid) ||
      (event.pid === 0 && event.tid === 0)));
  const invalidators = renderer.filter(slice => slice.name === 'PaintInvalidator::InvalidatePaint()');
  let precedingPaint = renderer[0]?.ts;
  return renderer.filter(event => event.name === 'ProxyMain::BeginMainFrame' && event.ph === 'X')
    .map(event => {
      const sequence = event.args.begin_frame_id, start = event.ts, end = sliceEnd(event);
      const candidates = started.filter(row => {
        const id = row.args.animation_frame_timing_info.begin_frame_id;
        return row.ts <= end && id.sequence_number === sequence &&
          scheduled.some(slot => slot.source_id === (id.source_id >>> 0) && slot.sequence_number === sequence);
      });
      const animation = candidates.length === 1 ? candidates[0] : undefined;
      const feedback = reported.get(animation?.args.id);
      const source = animation?.args.animation_frame_timing_info.begin_frame_id.source_id;
      const presented = feedback?.args.begin_frame_id;
      const slot = scheduled.find(row => row.source_id === (source >>> 0) && row.sequence_number === presented?.sequence_number);
      const render = renderer.filter(slice => slice.ts >= start && slice.ts < end);
      const slices = render.filter(slice => slice.ph === 'X' && sliceEnd(slice) <= end);
      const work = name => duration(slices.filter(slice => slice.name === name), 'ts', 'dur');
      const paints = slices.filter(slice => slice.name === 'Paint');
      const paint = paints[0]?.ts;
      const commit = slices.find(slice => slice.name === 'ProxyMain::BeginMainFrame::commit');
      // Blink's display-item record can omit thread IDs. Match its named client to
      // a renderer invalidator since the preceding paint. Style reads can flush
      // invalidations before BeginMainFrame.
      const clients = new Set(invalidators.filter(slice => slice.ts > precedingPaint && slice.ts < end)
        .map(slice => slice.args?.object));
      const invalidated = invalidations.filter(slice => slice.ts > precedingPaint && slice.ts < end &&
        clients.has(slice.args?.client) && paints.some(record => slice.ts <= sliceEnd(record)));
      const paintEnd = paints.length ? Math.max(...paints.map(sliceEnd)) : start;
      if (paints.length) precedingPaint = paintEnd;
      const shown = presented?.source_id === source && feedback?.ts >= paintEnd ? feedback.ts : undefined;
      const paintClients = paintKeys.flatMap(key => {
        const paint = paints.find(slice => slice.args?.data?.nodeId === key);
        const invalidate = invalidated.find(slice => slice.args?.client?.endsWith(` id='${key}'`));
        return paint ? [{ key, at: paint.ts, reason: 'paint' }] :
          (invalidate ? [{ key, at: invalidate.ts, reason: invalidate.args.reason }] : []);
      });
      const paintNodes = paintClients.map(client => client.key);
      return { start, end, sequence, source, presented_sequence: presented?.sequence_number, begin: slot?.frame_time_us, period: slot?.interval_us,
        paint, commit: commit && sliceEnd(commit), paintNodes, paintClients, shown, style_ms: work('UpdateLayoutTree'),
        layout_ms: work('Layout'), paint_ms: work('Paint') };
    });
}

export function observedRefreshes(trace, renderer) {
  const bySource = new Map();
  for (const slot of frameSlots(trace, renderer)) {
    if (!Number.isFinite(slot.frame_time_us)) continue;
    if (!bySource.has(slot.source_id)) bySource.set(slot.source_id, {
      starts: new Map(), deadlines: new Map(), display: [],
    });
    const { starts, deadlines } = bySource.get(slot.source_id);
    starts.set(slot.frame_time_us, Math.min(slot.at, starts.get(slot.frame_time_us) ?? Infinity));
    if (Number.isFinite(slot.deadline_us)) {
      deadlines.set(slot.frame_time_us, Math.min(slot.deadline_us, deadlines.get(slot.frame_time_us) ?? Infinity));
    }
  }
  for (const cadence of bySource.values()) cadence.ticks = [...cadence.starts.keys()].sort((a, b) => a - b);
  const display = new Map();
  const diagnostics = new Set(['DisplayScheduler::BeginFrame', 'Display::DrawAndSwap', 'Draw skipped.',
    'Size mismatch.', 'Graphics.Pipeline.DrawAndSwap', 'Waiting for next BeginFrame']);
  const waiting = new Map();
  for (const event of trace.filter(row => diagnostics.has(row.name)).sort((a, b) => a.ts - b.ts)) {
    const thread = `${event.pid}/${event.tid}`;
    if (event.name === 'DisplayScheduler::BeginFrame' && event.ph === 'X') {
      const args = event.args?.args;
      const cadence = bySource.get(args?.source_id);
      display.set(thread, { cadence, args, draw: undefined });
      const wait = waiting.get(thread);
      if (wait) cadence?.display.push({ at: wait.ts, event: wait.name, args: { resumed_at: event.ts, begin_frame: args } });
      waiting.delete(thread);
      cadence?.display.push({ at: event.ts, event: event.name, args });
    } else if (event.name === 'Waiting for next BeginFrame') {
      waiting.set(thread, event);
    } else if (event.name === 'Display::DrawAndSwap' && event.ph === 'X') {
      const current = display.get(thread);
      if (current?.cadence) {
        current.draw = { at: event.ts, until: sliceEnd(event), event: event.name, args: current.args };
        current.cadence.display.push(current.draw);
      }
    } else if (event.name === 'Draw skipped.' || event.name === 'Size mismatch.' ||
        (event.name === 'Graphics.Pipeline.DrawAndSwap' && event.args?.status === 'canceled')) {
      const current = display.get(thread);
      if (event.ts <= current?.draw?.until) {
        const { draw } = current;
        if (event.args?.status === 'canceled') draw.status = event.args.status;
        else if (!draw.reason || event.name === 'Size mismatch.') draw.reason = { at: event.ts, event: event.name };
      }
    }
  }
  return bySource;
}

export function refreshBoundaries(input, frame, refreshes) {
  if (!Number.isFinite(input) || !Number.isFinite(frame?.shown) || !refreshes?.includes(frame.begin) ||
      frame.shown < frame.begin || frame.shown < input) return null;
  return refreshes.filter(tick => input < tick && tick <= frame.shown).length;
}

export function frameTiming(hardware, taskEnd, frame, cadence, browserInput, duringFrame = false) {
  const { ticks, starts } = cadence ?? {};
  const boundaries = refreshBoundaries(hardware, frame, ticks);
  const first = ticks?.find(tick => taskEnd < starts.get(tick));
  const commit = frame?.commit;
  const matchedCommit = frame?.paint <= commit && commit <= frame?.shown;
  // A display slot can already be open when a differently numbered main frame
  // commits. The matched feedback still has to belong to the first opportunity.
  const renderStart = matchedCommit || frame?.presented_sequence === frame?.sequence ?
    frame?.start : starts?.get(frame?.begin);
  const next = boundaries === null || !Number.isFinite(taskEnd) ? null :
    duringFrame || (renderStart >= taskEnd && frame.begin <= (first ?? Infinity));
  const crossed = ticks?.filter(tick => hardware < tick && tick <= frame?.shown) ?? [];
  const ingress = next === true && crossed.length === 2 && starts.get(crossed[0]) < browserInput &&
    browserInput <= starts.get(crossed[1]) && frame.begin === crossed[1];
  const firstInputTick = ticks?.find(tick => hardware < tick);
  const deadline = cadence?.deadlines?.get(ingress ? crossed[1] : firstInputTick);
  const missed = next === false || boundaries > 1;
  let classification, evidence;
  if (Number.isFinite(deadline) && (taskEnd > deadline || commit > deadline)) {
    classification = 'LATE WORK';
  } else if (missed && [deadline, taskEnd, commit].every(Number.isFinite)) {
    classification = 'LATE PRESENTATION';
    if (ingress) evidence = { event: 'browser ingress', at: browserInput,
      args: { first_begin_at: starts.get(crossed[0]) } };
    else {
      const display = cadence.display?.filter(row => commit <= row.at && row.at <= frame.shown) ?? [];
      const skipped = display.find(row => row.reason || row.status);
      if (skipped) evidence = {
        at: skipped.reason?.at ?? skipped.at,
        event: skipped.reason?.event ?? 'Graphics.Pipeline.DrawAndSwap',
        args: { status: skipped.status, begin_frame: skipped.args },
      };
      else evidence = display.find(row => row.event === 'Waiting for next BeginFrame' && row.args.resumed_at > deadline) ??
        display.find(row => row.at > deadline);
    }
  }
  return { boundaries, next, first_opportunity: first, refreshes: crossed,
    browser_input: browserInput, ingress, deadline, commit, classification, evidence,
    ms: boundaries === null ? null : (frame.shown - hardware) / 1000 };
}

export function firstPaintAfter(frames, write) {
  return frames.find(frame => frame.paint >= write);
}

export function firstPresentationAfter(renderer, painted) {
  const frames = new Map(renderer.filter(event => event.name === 'AnimationFrame' && event.ph === 'b')
    .map(event => [event.args?.id, event.args?.animation_frame_timing_info?.begin_frame_id]));
  const source = painted.source ?? [...frames.values()].find(frame => frame?.sequence_number === painted.sequence)?.source_id;
  const receipt = renderer.find(event => {
    const presented = event.args?.begin_frame_id;
    if (event.name !== 'AnimationFrame::Presentation' || event.ts < (painted.commit ?? painted.paint) ||
        !presented?.source_id || !(presented.sequence_number >= painted.sequence) ||
        (source !== undefined && presented.source_id !== source)) return false;
    const requested = frames.get(event.args.id);
    // The request must carry the painted main frame or one that retains it.
    return requested?.source_id === presented.source_id && requested.sequence_number >= painted.sequence;
  });
  return receipt && (painted.shown === undefined || receipt.ts < painted.shown) ? receipt.ts : painted.shown;
}

export function browserInputTime(trace, hardware) {
  const kind = 'COMPONENT_INPUT_EVENT_LATENCY_BEGIN_RWH';
  const inputs = trace.filter(event => event.ph === 'b' && event.name.startsWith('InputLatency::') &&
    Math.abs(event.ts - hardware) <= 3);
  if (inputs.length !== 1) return undefined;
  return inputs[0].args?.chrome_latency_info?.component_info?.find(row => row.component_type === kind)?.time_us;
}
