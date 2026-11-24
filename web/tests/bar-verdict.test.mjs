import { expect, test } from 'bun:test';
import { inputVerdict, outcomeActions } from './bar-driver.mjs';
import { frameTiming, observedRefreshes, refreshBoundaries } from './bar-frames.mjs';
import { recordLab } from './bar-readings.mjs';
import { associateMoves, moveFailures } from './bar-moves.mjs';

const step = { op: 'tap', measure: 'inp', outcome: 'value', outcomes: ['value'] };
const counter = { name: 'counter', stateful_regions: ['region'], interaction: [step] };
const measures = { mac_target_ms: 16 };
const click = { type: 'click', hardware: 1000, at: 3000 };
const task = { start: 2800, end: 3500 };
const frame = { begin: 8000, start: 8100, paint: 8300, end: 8600, shown: 9000, period: 8000 };
const action = { event: click, task, frame, region: 'value', boundaries: 1, next: true };

const judge = (actions, input = {}, route = counter) =>
  inputVerdict(route, 'mac', [{ interactions: [{ kind: 'pointer-cold', duration: 16, event_count: 1,
    outcome: true, actions, presses: [{ event: { type: 'pointerdown', hardware: 800 }, changed: false }],
    ...input }] }], measures).failures.join('\n');

test('t2 browser-owned navigation has a Mac verdict', () => {
  const route = { name: 'products', stateful_regions: [], interaction: [{ ...step, outcomes: undefined, timing: 'browser-navigation' }] };
  expect(judge(undefined, { duration: 16 }, route)).toBe('');
  expect(judge(undefined, { duration: 17 }, route)).toContain('17 > 16');
});

test('t3/t8 a two-boundary tap and a write outside the task fail acceptance', () => {
  expect(judge([action])).toBe('');
  const outside = outcomeActions([click], [{ at: 4000, region: 'value' }], [task], [frame])[0];
  expect(judge([outside])).toContain('missing trace');
  const failures = judge([{ ...action, boundaries: 2 }]);
  expect(failures).toContain('2 frame boundaries');
  expect(() => recordLab('unused.toml', { failures: [failures] }, 'unused'))
    .toThrow('Cannot record a lab run with failures');
});

test('t4 refreshes come from the observed cadence, including cadence changes', () => {
  const start = 1;
  const changing = { ...frame, begin: 16000, shown: 17000, period: 16000 };
  const nearTwo = { ...frame, begin: 16667, shown: 33332, period: 16666 };
  expect(refreshBoundaries(start, changing, [8000, 16000])).toBe(2);
  expect(refreshBoundaries(start, nearTwo, [16667, 33332])).toBe(2);
});

test('t4 a presentation one opportunity late fails even within one boundary', () => {
  const ticks = [8000, 16000, 24000];
  const cadence = { ticks, starts: new Map(ticks.map(tick => [tick, tick])) };
  const late = { ...frame, begin: 16000, start: 16010, shown: 17000 };
  const metrics = frameTiming(8100, 8200, late, cadence);
  expect(metrics).toMatchObject({ boundaries: 1, next: true });
  const stale = { ...frame, start: 8000, shown: 15999 };
  const afterStart = frameTiming(8001, 8200, stale, cadence);
  expect(afterStart).toMatchObject({ boundaries: 0, next: false });
  expect(judge([{ ...action, ...afterStart }])).toContain('first presentation opportunity');
  const skipped = frameTiming(1000, 3500, late, cadence);
  expect(skipped).toMatchObject({ boundaries: 2, next: false, first_opportunity: 8000 });
  expect(judge([{ ...action, ...skipped }])).toContain('first presentation opportunity');
});

test('a trusted edit inside the rendering task can already be painted in that frame', () => {
  const ticks = [8000, 16000];
  const cadence = { ticks, starts: new Map(ticks.map(tick => [tick, tick])) };
  const edit = { ...click, hardware: 8001, at: 8120 };
  const actions = outcomeActions([edit], [{ at: 8200, region: 'value' }],
    [{ start: 8098, end: 8602 }], [frame], new Map([[0, cadence]]));
  expect(actions[0]).toMatchObject({ boundaries: 0, next: true });
  expect(judge(actions)).toBe('');
});

test('an open display slot can present a separately numbered renderer commit in its first refresh', () => {
  const ticks = [8000, 16000, 24000];
  const cadence = { ticks, starts: new Map(ticks.map(tick => [tick, tick])),
    deadlines: new Map([[8000, 16000], [16000, 24000]]) };
  const painted = { ...frame, start: 8100, paint: 8300, commit: 8500, sequence: 10, presented_sequence: 11 };
  const timing = candidate => frameTiming(7900, 8050, candidate, cadence, 7950);
  expect(timing(painted)).toMatchObject({ boundaries: 1, next: true });
  expect(judge([{ ...action, ...timing(painted) }])).toBe('');
  for (const candidate of [{ ...painted, commit: undefined }, { ...painted, commit: 9100 },
    { ...painted, start: 8000 }]) {
    expect(judge([{ ...action, ...timing(candidate) }])).toContain('presentation opportunity');
  }
  const secondRefresh = timing({ ...painted, begin: 16000, shown: 17000 });
  expect(judge([{ ...action, ...secondRefresh }])).toContain('LATE PRESENTATION: presented after 2 frame boundaries');
});

test('t5 all declared outcomes must be written by the event and share a frame', () => {
  const route = { ...counter, name: 'product', interaction: [{ ...step, outcomes: ['value', 'badge'] }] };
  const missing = judge([action], {}, route);
  expect(missing).toContain('badge');
  expect(judge([action, { ...action, region: 'badge' }], {}, route)).toBe('');
  const late = { ...action, region: 'badge', frame: { ...frame, begin: 16000 }, task: { start: 17000, end: 17400 } };
  expect(judge([action, late], {}, route)).toContain('badge');
});

test('t6 pressed feedback has an independent verdict', () => {
  const press = { ...click, type: 'pointerdown' };
  expect(judge([action], { presses: [{ event: press, changed: true, boundaries: 2, next: false }] }))
    .toContain('pointerdown');
});

const deliveries = [{ at: 2000, target: 'B' }, { at: 11000, target: 'A' }];
const moveFrames = [
  { sequence: 1, start: 1000, end: 5000, paint: 4000, shown: 20000, paintNodes: [12] },
  { sequence: 2, start: 10000, end: 15000, paint: 14000, shown: 21000, paintNodes: [12] },
];
const movesVerdict = outcomes => moveFailures('seed', [
  ...outcomes.map(outcome => ({ ...outcome, boundaries: 1, next: true })),
  ...Array.from({ length: 120 - outcomes.length }, () => ({ status: 'presented', boundaries: 1, next: true })),
]).join('\n');

test('t1 the last delivered return cannot leave the prior row painted', () => {
  const writes = [{ at: 3000, target: 'B', node: 12 }];
  const outcomes = associateMoves(deliveries, writes, moveFrames, 'A');
  expect(movesVerdict(outcomes)).toContain('missing change');
  expect(outcomes.at(-1).status).toBe('missing change');
});

test('t3 the final move to a new row needs a write', () => {
  const outcomes = associateMoves(deliveries.slice(0, 1), [], moveFrames, 'A');
  expect(movesVerdict(outcomes)).toContain('missing change');
});

test('t7 a write to the intended row cannot borrow another element’s paint', () => {
  const outcomes = associateMoves(deliveries.slice(0, 1), [{ at: 3000, target: 'B', node: 13 }], moveFrames, 'A');
  expect(movesVerdict(outcomes)).toContain('unpresented');
});

test('t7 two paints submitted for the same presentation do not show both rows', () => {
  const combined = [moveFrames[0], { ...moveFrames[1], shown: moveFrames[0].shown }];
  const outcomes = associateMoves(deliveries, [
    { at: 3000, target: 'B', node: 12 }, { at: 12000, target: 'A', node: 12 },
  ], combined, 'A');
  expect(movesVerdict(outcomes)).toContain('1 unpresented');
  expect(outcomes.map(outcome => outcome.status)).toEqual(['unpresented', 'presented']);
});

test('t8 browser ingress must demonstrably miss the first frame and stays within one in 100', () => {
  const ticks = [8000, 16000, 24000];
  const cadence = { ticks, starts: new Map(ticks.map(tick => [tick, tick + 100])),
    deadlines: new Map([[8000, 16000], [16000, 24000]]) };
  const late = { ...frame, begin: 16000, start: 16120, commit: 16500, shown: 17000 };
  const delayed = frameTiming(1100, 10000, late, cadence, 8300);
  expect(delayed).toMatchObject({ boundaries: 2, next: true, ingress: true });
  expect(presentationSeed([delayed, ...Array(99).fill(null)]).allowance.accepted).toBe(1);
  const withinBrowser = frameTiming(1100, 10000, late, cadence, 8050);
  expect(judge([{ ...action, ...withinBrowser }])).toContain('LATE WORK');
  expect(presentationSeed([delayed, ...Array(98).fill(null)]).failures.join('\n')).toContain('exceeds 1 in 100');
  expect(presentationSeed([delayed, delayed], 99).failures.join('\n')).toContain('every repetition');
});

test('t7 successive values that share a presentation cannot both count', () => {
  const ticks = [8000, 16000];
  const cadence = { ticks, starts: new Map(ticks.map(tick => [tick, tick])) };
  const actions = outcomeActions([click, { ...click, at: 7100 }], [
    { at: 3100, region: 'value' }, { at: 7200, region: 'value' },
  ], [task, { start: 7000, end: 7600 }], [frame], new Map([[0, cadence]]));
  expect(judge(actions, { expected_writes: 2 })).toContain('write overwritten before paint');
});

test('the route verdict refuses late task and commit work even inside the presentation allowance', () => {
  const ticks = [8000, 16000, 24000];
  const cadence = { ticks, starts: new Map(ticks.map(tick => [tick, tick])),
    deadlines: new Map([[8000, 16000], [16000, 24000]]) };
  const later = { ...frame, begin: 16000, start: 16000, paint: 16020, commit: 16030, shown: 17000 };
  for (const [taskEnd, commit] of [[16001, 15999], [3500, 16030]]) {
    const metrics = frameTiming(click.hardware, taskEnd, { ...later, commit }, cadence, 2000);
    const verdict = presentationSeed([metrics, ...Array(99).fill(null)]);
    expect(verdict.failures.join('\n')).toContain('LATE WORK');
    expect(verdict.late_work).toBe(1);
    expect(verdict.allowance.accepted).toBe(0);
  }
  const earlyDeadline = { ...cadence, deadlines: new Map([[8000, 8500]]) };
  const apparentOneFrame = frameTiming(click.hardware, 3500, { ...frame, commit: 8600 }, earlyDeadline, 2000);
  expect(apparentOneFrame).toMatchObject({ boundaries: 1, next: true });
  expect(presentationSeed([apparentOneFrame]).failures.join('\n')).toContain('LATE WORK');
});

test('the route verdict budgets late presentation per input and refuses a pattern across repetitions', () => {
  const ticks = [8000, 16000, 24000];
  const cadence = { ticks, starts: new Map(ticks.map(tick => [tick, tick])),
    deadlines: new Map([[8000, 16000], [16000, 24000]]),
    display: [{ at: 16500, event: 'DisplayScheduler::BeginFrame', args: { sequence_number: 2 } }] };
  const delayed = { ...frame, commit: 8500, shown: 17000 };
  const late = frameTiming(click.hardware, task.end, delayed, cadence, 2000);
  const single = presentationSeed([late, ...Array(99).fill(null)]);
  expect(single.failures).toEqual([]);
  expect(single.late_presentation).toBe(1);
  expect(single.allowance.accepted).toBe(1);
  expect(single.misses[0].evidence.event).toBe('DisplayScheduler::BeginFrame');

  const excessive = presentationSeed([late, ...Array(98).fill(null)]);
  expect(excessive.failures.join('\n')).toContain('LATE PRESENTATION');
  expect(excessive.allowance.accepted).toBe(0);

  // Only one of the 100 inputs in each repetition is late. The cold leg still always misses.
  const repeated = presentationSeed([late, late], 99);
  expect(repeated.failures.join('\n')).toContain('every repetition');
  expect(repeated.late_presentation).toBe(2);
  expect(repeated.allowance.accepted).toBe(0);
  const mixed = presentationSeed([late, { ...late, classification: 'LATE WORK' }], 99);
  expect(mixed.failures.join('\n')).toContain('every repetition');
  expect(mixed.allowance.accepted).toBe(0);
  expect(presentationSeed([{ ...late, evidence: undefined }, ...Array(99).fill(null)])
    .failures.join('\n')).toContain('no compositor reason in trace');
});

test('presentation evidence follows the renderer source and the display draw scope', () => {
  const slice = (name, ts, pid, args = {}, dur = 0) => ({ name, ts, pid, tid: 1, args, dur, ph: 'X' });
  const slot = (name, at, pid, source, tick, sequence) =>
    slice(name, at, pid, { args: { source_id: source, frame_time_us: tick,
      deadline_us: tick + 8000, sequence_number: sequence } });
  const render = [slot('Scheduler::BeginFrame', 8000, 1, 7, 8000, 10),
    slot('Scheduler::BeginFrame', 16000, 1, 7, 16000, 11)];
  const display = [slot('DisplayScheduler::BeginFrame', 9000, 2, 7, 8000, 10),
    slice('Display::DrawAndSwap', 9100, 2, {}, 200),
    slice('Draw skipped.', 9200, 2),
    slice('Graphics.Pipeline.DrawAndSwap', 9250, 2, { status: 'canceled' }),
    slot('DisplayScheduler::BeginFrame', 9400, 2, 9, 8000, 10),
    slice('Display::DrawAndSwap', 9500, 2, {}, 200),
    slice('Size mismatch.', 9600, 2),
    slot('DisplayScheduler::BeginFrame', 16500, 2, 7, 16000, 11)];
  const lateFrame = { ...frame, commit: 8600, shown: 17000 };
  const metrics = trace => frameTiming(click.hardware, task.end, lateFrame,
    observedRefreshes([...render, ...trace], render).get(7), 2000);
  expect(metrics(display).evidence).toMatchObject({ event: 'Draw skipped.', at: 9200,
    args: { status: 'canceled', begin_frame: { source_id: 7, sequence_number: 10 } } });
  const wait = slice('Waiting for next BeginFrame', 9800, 2);
  const withoutSkip = display.filter(row => !['Draw skipped.', 'Graphics.Pipeline.DrawAndSwap'].includes(row.name));
  const duringWait = metrics([...withoutSkip, wait]);
  expect(duringWait.evidence).toMatchObject({ event: wait.name, at: wait.ts,
    args: { resumed_at: 16500, begin_frame: { source_id: 7, sequence_number: 11 } } });
});

function presentationSeed(readings, timelySiblings = 0) {
  return inputVerdict(counter, 'mac', readings.map((metrics, i) => {
    const sample = (kind, actions) => ({ kind, duration: 16, event_count: 1, outcome: true,
      expected_writes: actions.length, actions });
    const writing = { ...action, event: { ...click, hardware: click.hardware + i } };
    return { interactions: [
      sample('keyboard-cold', [{ ...writing, ...metrics }]),
      ...(timelySiblings ? [sample('keyboard-warm', Array.from({ length: timelySiblings },
        (_, n) => ({ ...writing, event: { ...click, hardware: click.hardware + i + n + 1 } })))] : []),
    ] };
  }), measures);
}
