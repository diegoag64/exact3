import { expect, test } from 'bun:test';
import { runInNewContext } from 'node:vm';
import {
  inputVerdict, outcomeActions, readOutcome, readVitals, repeat, validateCoverage, waitForEvidence,
} from './bar-driver.mjs';
import { frameTiming, observedRefreshes, refreshBoundaries } from './bar-frames.mjs';
import { labHostKey, readBar, readingsPath, recordLab, timingVerdict } from './bar-readings.mjs';
import { associateMoves, moveFailures } from './bar-moves.mjs';

const step = { op: 'tap', measure: 'inp', outcome: 'value', outcomes: ['value'] };
const counter = { name: 'counter', stateful_regions: ['region'], interaction: [step] };
const products = { name: 'products', interaction: [
  { ...step, outcome: 'product-list', outcomes: undefined, timing: 'browser-navigation' },
] };
const click = { type: 'click', hardware: 1000, at: 3000 };
const task = { start: 2800, end: 3500 };
const frame = { begin: 8000, start: 8100, paint: 8300, end: 8600, shown: 9000, period: 8000 };
const action = { event: click, task, frame, region: 'value', boundaries: 1, next: true };

const judge = (actions, input = {}, route = counter) =>
  inputVerdict(route, 'mac', [{ interactions: [{ kind: 'pointer-cold', duration: 16, event_count: 1,
    outcome: true, actions, presses: [{ event: { type: 'pointerdown', hardware: 800 }, changed: false }],
    ...input }] }]).failures.join('\n');

const navigationAction = { ...action, region: 'product-list' };

test('same-document navigation judges the tap frame and records a 24 ms duration', () => {
  expect(judge([navigationAction], { duration: 24, document_replaced: false }, products)).toBe('');
  expect(judge([], { document_replaced: false }, products)).toContain('product-list: traced 0 of 1 writes');
  expect(judge([navigationAction], { event_count: 0, document_replaced: false }, products))
    .toContain('missing Event Timing');
});

function replacementReading({ activation = 'click', keyboard = false, taskEnd = 3600,
  timingEnd = 3500, extraClick = false, deadline = 16000 } = {}) {
  const url = 'http://127.0.0.1/products', destination = url + '?category=storage';
  const event = (name, ts, ph = 'I', args = {}, dur = 0) => ({ name, ts, ph, args, dur, pid: 1, tid: 1 });
  const timing = (type, ts, start, end, duration) => event('EventTiming', ts, 'b', { data: {
    frame: 'root', interactionId: 1, type, timeStamp: ts / 1000,
    processingStart: start / 1000, processingEnd: end / 1000, duration,
  } });
  const slot = (ts, deadline_us) => event('Scheduler::BeginFrame', ts, 'X',
    { args: { source_id: 1, frame_time_us: ts, deadline_us } });
  const trace = [
    slot(100, 8000), event('bar-outcome-clock', 200),
    event('RunTask', 750, 'X', {}, 200), timing('pointerdown', 800, 850, 900, 0.1),
    event('RunTask', 2800, 'X', {}, taskEnd - 2800),
    ...(activation ? [timing(activation, 1000, 2900, timingEnd, (timingEnd - 1000) / 1000)] : []),
    event('navigationStart', 3400, 'R', { data: { documentLoaderURL: destination, isOutermostMainFrame: true } }),
    ...(extraClick ? [timing('click', 4300, 4400, 4500, 0.2)] : []),
    slot(8000, deadline),
  ];
  const reading = readOutcome(trace, 'root', { url, events: [], writes: [] }, undefined, { destination, keyboard });
  return { kind: keyboard ? 'keyboard-cold' : 'pointer-cold', duration: 2.5, event_count: activation ? 2 : 1,
    outcome: true, document_replaced: true, ...reading,
    presses: keyboard ? [] : [{ event: { type: 'pointerdown', hardware: 800 }, changed: false }] };
}

test('replacement navigation refuses a late activation task even beside a quick pointerdown', () => {
  const late = replacementReading({ taskEnd: 53000 });
  expect(judge(late.actions, late, products)).toContain('activation: LATE WORK');
});

test('replacement navigation needs activation Event Timing and its task deadline', () => {
  const missing = replacementReading({ activation: null });
  expect(judge(missing.actions, missing, products)).toContain('missing activation Event Timing');
  const missingDeadline = replacementReading({ deadline: NaN });
  expect(judge(missingDeadline.actions, missingDeadline, products)).toContain('missing activation frame deadline');
  const missingTask = replacementReading({ taskEnd: 3300 });
  expect(judge(missingTask.actions, missingTask, products)).toContain('missing activation RunTask');
});

test('replacement navigation keeps the release activation and independently judges pressed feedback', () => {
  const input = replacementReading();
  expect(judge(input.actions, input, products)).toBe('');
  expect(input.actions).toMatchObject([{ event: { type: 'click', duration: 2.5 },
    task: { start: 2800, end: 3600 }, deadline: 16000, boundaries: null }]);
  expect(input.actions[0].frame).toBeUndefined();
  expect(judge(input.actions, { ...input, presses: [{
    event: { ...click, type: 'pointerdown' }, changed: true, boundaries: 2, next: false,
  }] }, products)).toContain('pointerdown: missed the first presentation opportunity');
});

test('replacement keyboard navigation uses the keydown that started navigation', () => {
  const input = replacementReading({ keyboard: true, activation: 'keydown', extraClick: true });
  expect(judge(input.actions, input, products)).toBe('');
  expect(input.actions.map(action => action.event.type)).toEqual(['keydown']);
  const pointer = replacementReading({ activation: 'keydown', extraClick: true });
  expect(judge(pointer.actions, pointer, products)).toContain('missing activation Event Timing');
});

test('mixed navigation kinds fail within one leg and replacements never satisfy a presentation repetition', () => {
  const same = { kind: 'keyboard-cold', duration: 20, event_count: 1, outcome: true, document_replaced: false,
    actions: [{ ...navigationAction, next: false, classification: 'LATE PRESENTATION', evidence: { event: 'Draw skipped.' } }] };
  const replacement = replacementReading({ keyboard: true });
  const verdict = inputVerdict(products, 'mac', [same, replacement].map(input => ({ interactions: [input] })));
  expect(verdict.failures.join('\n')).toContain('mixed navigation kinds in one leg');
  expect(verdict.allowance.repeated).toEqual(['keyboard-cold/product-list']);
  expect(verdict.checked).toBe(1);
  const distinct = inputVerdict(products, 'mac', [{ interactions: [
    { ...same, actions: [navigationAction] }, { ...replacement, kind: 'keyboard-warm' },
  ] }]);
  expect(distinct.failures).toEqual([]);
  expect(distinct.checked).toBe(1);
});

function navigationTimingVerdict(document_replaced, mode) {
  const { measures } = readBar();
  const { record, reading } = Object.values(readBar(readingsPath).lab)
    .find(host => host.reading.some(row => row.route === 'products' && row.profile === 'mac'));
  const previous = reading.find(row => row.route === 'products' && row.profile === 'mac');
  const input = { kind: 'pointer-cold', duration: 20, document_replaced };
  const row = { route: 'products', profile: 'mac', 'pointer-cold': { median: 20 },
    samples: [{ interactions: [input] }] };
  return timingVerdict(row, previous, measures, record, mode);
}

test('same-document navigation keeps a 20 ms reading without applying the retained duration ceiling', () => {
  expect(judge([navigationAction], { duration: 20, document_replaced: false }, products)).toBe('');
  expect(navigationTimingVerdict(false, { lab: true })).toEqual({ failures: [], findings: [] });
});

test('replacement navigation duration is judged in lab mode and reported otherwise', () => {
  const line = 'products/mac/pointer-cold: 20 > 17.083';
  expect(navigationTimingVerdict(true)).toEqual({ failures: [], findings: [`lab timing not judged: ${line}`] });
  expect(navigationTimingVerdict(true, { lab: true })).toEqual({ failures: [line], findings: [] });
});

const formHost = { hardware: 'test hardware', os: 'test OS' };

function formTimingVerdict(reading, previous, mode, measures = readBar().measures) {
  return timingVerdict({ route: 'form', profile: 'mobile_lab', ...reading }, previous, measures, formHost, mode);
}

test.each([['evaluation_ms', 22, 19.4], ['lcp', 124, 120], ['parse_ms', 4, 3]])(
  'a retained %s exceedance is judged in lab mode and reported otherwise', (metric, median, ceiling) => {
    const reading = { [metric]: { median } };
    const previous = { [metric]: { ceiling } };
    const line = `form/mobile_lab/${metric}: ${median} > ${ceiling}`;
    expect(formTimingVerdict(reading, previous)).toEqual({ failures: [], findings: [`lab timing not judged: ${line}`] });
    expect(formTimingVerdict(reading, previous, { lab: true })).toEqual({ failures: [line], findings: [] });
  },
);

test.each(['parse_ms', 'evaluation_ms'])('a positive %s fails against zero in every mode', metric => {
  const previous = { [metric]: { ceiling: 0 } };
  for (const mode of [{}, { lab: true }, { record: true }]) {
    expect(formTimingVerdict({ [metric]: { median: 0 } }, previous, mode)).toEqual({ failures: [], findings: [] });
    expect(formTimingVerdict({ [metric]: { median: 0.1 } }, previous, mode)).toEqual({
      failures: [`form/mobile_lab/${metric}: 0.1 > 0`], findings: [],
    });
  }
});

test('a paired evaluation ceiling preserves a retained zero', () => {
  const measures = { evaluation: { [labHostKey(formHost)]: { mobile_lab_median_ms: { form: 19.4 } } } };
  expect(formTimingVerdict({ evaluation_ms: { median: 0.1 } }, { evaluation_ms: { ceiling: 0 } }, {}, measures))
    .toEqual({ failures: ['form/mobile_lab/evaluation_ms: 0.1 > 0'], findings: [] });
});

test.each([
  ['default', {}, { lcp: { ceiling: 120 } }],
  ['lab', { lab: true }, { lcp: { ceiling: 120 } }],
  ['recording', { record: true }, { lcp: { ceiling: 120 } }],
  ['first recording', { record: true, firstRecord: true }, undefined],
])('the mobile lab absolute LCP bar fails in %s mode', (_name, mode, previous) => {
  const { measures } = readBar();
  const max = measures.lcp.max_ms;
  const verdict = formTimingVerdict({ lcp: { median: max + 1 } }, previous, mode, measures);
  expect(verdict.failures).toContain(`form/mobile_lab: LCP ${max + 1} > ${max}`);
});

test('recording judges retained timing exceedances without lab mode', () => {
  const reading = { evaluation_ms: { median: 22 } };
  const previous = { evaluation_ms: { ceiling: 19.4 } };
  const verdict = { failures: ['form/mobile_lab/evaluation_ms: 22 > 19.4'], findings: [] };
  expect(formTimingVerdict(reading, previous, { record: true })).toEqual(verdict);
});

test.each([
  ['CLS exceedance', { cls: { median: 0.1 } }, { cls: { ceiling: 0 } }, 'form/mobile_lab/cls: 0.1 > 0'],
  ['missing ceiling', { evaluation_ms: { median: 22 } }, {}, 'form/mobile_lab/evaluation_ms: missing ceiling'],
  ['missing reading', { evaluation_ms: { median: 22 } }, undefined, 'form/mobile_lab: no recorded reading'],
])('a %s fails in every mode', (_name, reading, previous, line) => {
  for (const mode of [{}, { lab: true }, { record: true }]) {
    expect(formTimingVerdict(reading, previous, mode)).toEqual({ failures: [line], findings: [] });
  }
});

test('the INP method describes the verdict for each navigation kind', () => {
  const method = readBar().measures.inp.method;
  expect(method).toMatch(/presents it.*same-document products list update/);
  expect(method).toMatch(/replaces the document.*activation Event Timing.*first frame deadline.*retained duration ceiling/);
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
    expect(presentationSeed([metrics, ...Array(99).fill(null)], 0, products).failures.join('\n'))
      .toContain('product-list: LATE WORK');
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
  const navSingle = presentationSeed([late, ...Array(99).fill(null)], 0, products);
  expect(navSingle.failures).toEqual([]);
  expect(navSingle.late_presentation).toBe(1);
  expect(navSingle.allowance).toEqual(single.allowance);

  const excessive = presentationSeed([late, ...Array(98).fill(null)]);
  expect(excessive.failures.join('\n')).toContain('LATE PRESENTATION');
  expect(excessive.allowance.accepted).toBe(0);
  expect(presentationSeed([late, ...Array(98).fill(null)], 0, products).failures.join('\n'))
    .toContain('product-list: LATE PRESENTATION');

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

function presentationSeed(readings, timelySiblings = 0, route = counter) {
  return inputVerdict(route, 'mac', readings.map((metrics, i) => {
    const sample = (kind, actions) => ({ kind, duration: 16, event_count: 1, outcome: true,
      expected_writes: actions.length, actions, document_replaced: false });
    const writing = { ...(route === products ? navigationAction : action),
      event: { ...click, hardware: click.hardware + i } };
    return { interactions: [
      sample('keyboard-cold', [{ ...writing, ...metrics }]),
      ...(timelySiblings ? [sample('keyboard-warm', Array.from({ length: timelySiblings },
        (_, n) => ({ ...writing, event: { ...click, hardware: click.hardware + i + n + 1 } })))] : []),
    ] };
  }));
}


const coldRoute = { name: 'vitals-fixture', measures: [] };
const missingVitals = sample => validateCoverage(
  { route: [coldRoute], measures: { lcp: { samples: 1 } } },
  ['local'], [{ route: coldRoute.name, profile: 'local', samples: [sample] }],
);

function vitalsPage(initialPaint, latePaint = 0) {
  const reads = [];
  const values = { lcp: initialPaint, cls: 0, shifts: [], errors: [] };
  const navigation = { responseStart: 10 };
  let started;
  const page = { async evaluate(expression) {
    if (expression === 'bar.lcp > 0') {
      if (started === undefined) {
        reads.push('wait');
        started = performance.now();
      }
      return values.lcp > 0;
    }
    reads.push('read');
    const sample = runInNewContext(expression, {
      bar: values,
      performance: { getEntriesByType: () => [{ toJSON: () => navigation }] },
    });
    values.lcp = latePaint;
    values.cls = 0.01;
    return sample;
  } };
  return { page, reads, navigation, waitStarted: () => started };
}

test('a late largest paint is read after the first snapshot and trace end', async () => {
  const { page, reads, navigation } = vitalsPage(0, 48);
  const sample = await readVitals(page, {
    navigation: true,
    afterRead: () => reads.push('trace end'),
  });
  expect(sample.lcp).toBe(48);
  expect(sample).toEqual({ lcp: 48, cls: 0.01, shifts: [], errors: [], navigation });
  expect(reads).toEqual(['read', 'trace end', 'wait', 'read']);
  expect(missingVitals(sample)).toEqual([]);
});

test('a complete first vitals snapshot is returned with one evaluation and no wait', async () => {
  const { page, reads, navigation } = vitalsPage(32, 48);
  const sample = await readVitals(page, {
    navigation: true,
    afterRead: () => reads.push('trace end'),
  });
  expect(reads).toEqual(['read', 'trace end']);
  expect(JSON.stringify(sample)).toBe(JSON.stringify({ lcp: 32, cls: 0, shifts: [], errors: [], navigation }));
});

test('an absent largest paint is reported as missing vitals after the wait bound', async () => {
  const { page, reads, waitStarted } = vitalsPage(0);
  const sample = await readVitals(page);
  expect(reads).toEqual(['read', 'wait', 'read']);
  expect(performance.now() - waitStarted()).toBeGreaterThanOrEqual(1990);
  expect(sample.lcp).toBe(0);
  expect(missingVitals(sample)).toEqual(['vitals-fixture/local: missing vitals']);
});

test.each(['Execution context was destroyed.', 'Page is navigating'])(
  'an evidence probe retries after "%s"', async message => {
    let attempts = 0;
    expect(await waitForEvidence(async () => {
      if (++attempts === 1) throw Error(message);
      return true;
    }, 300)).toBe(true);
    expect(attempts).toBe(2);
  },
);

test('an evidence probe throws an unrelated error', async () => {
  const error = Error('navigation timing is malformed');
  await expect(waitForEvidence(async () => { throw error; }, 300)).rejects.toBe(error);
});

test('the evidence timer can win before a probe rejects', async () => {
  const probe = Promise.withResolvers();
  const started = Promise.withResolvers();
  const errors = [];
  const onUnhandled = error => errors.push(error);
  process.on('unhandledRejection', onUnhandled);
  try {
    const waited = waitForEvidence(() => { started.resolve(); return probe.promise; }, 20);
    await started.promise;
    expect(await waited).toBe(false);
    probe.reject(Error('late probe failure'));
    await Bun.sleep(0);
    expect(errors).toEqual([]);
  } finally {
    process.off('unhandledRejection', onUnhandled);
  }
});

test.each([
  ['replaced Back uses the last refusal even before history.back()', 'early refusal', false],
  ['replaced Back waits for a missing refusal', 'late refusal', false],
  ['restored Back takes a complete reading once', 'restored', true],
  ['restored Back and repeat revisit wait only for late reports', 'late paints', true],
])('%s', async (_label, back, restored) => {
  const refusal = reason => ({
    method: 'Page.backForwardCacheNotUsed',
    params: { notRestoredExplanations: [{ reason }] },
  });
  const reads = [];
  const events = [];
  if (back === 'late refusal') events.findLast = predicate => {
    const found = Array.prototype.findLast.call(events, predicate);
    reads.push(found ? 'refusal found' : 'refusal absent');
    if (!found) events.push(refusal('HTTPStatusNotOK'));
    return found;
  };
  const page = {
    events, async call(method, { url }) {
      expect(method).toBe('Page.navigate');
      location.pathname = new URL(url).pathname;
      context.bar.id++;
      if (location.pathname === '/away' && back === 'early refusal') {
        page.events.push(refusal('BrowsingInstanceNotSwapped'), refusal('HTTPStatusNotOK'));
      }
    },
    async evaluate(expression) {
      const value = runInNewContext(expression, context);
      if (value?.back) {
        reads.push('back');
        if (back === 'late paints' && context.bar.pageshows.length === 1) context.bar.pageshows.push({ persisted: true });
      } else if (value?.paint) {
        reads.push('timing');
        if (back === 'late paints' && !paints.length) paints.push(paint);
      } else if (expression.startsWith('bar.pageshows.length')) {
        reads.push('pageshow probe');
      }
      return value;
    },
  };
  const location = { pathname: '/blank' };
  const paint = { name: 'first-contentful-paint', startTime: 3 };
  const paints = back === 'late paints' ? [] : [paint];
  const context = {
    location, crypto, bar: { id: 0, pageshows: [{ persisted: false }] },
    document: { readyState: 'complete', images: [], querySelector: () => ({}) },
    performance: {
      getEntriesByType: type => type === 'navigation'
        ? [{ transferSize: 0, encodedBodySize: 40, requestStart: 0, responseStart: 1, loadEventEnd: 2 }]
        : paints.map(entry => ({ toJSON: () => entry })),
      getEntriesByName: () => { reads.push('paint probe'); return paints; },
    },
    history: { back() {
      if (!restored) delete context.barDocument;
      if (back === 'restored') context.bar.pageshows.push({ persisted: true });
      location.pathname = '/entry';
    } },
    requestAnimationFrame: callback => queueMicrotask(callback),
  };
  context.self = context;
  const reading = await repeat(page,
    { entry_url: '/entry', away_url: '/away', ready: 'ready', away_ready: 'away' },
    'http://127.0.0.1', () => 0);
  expect(reading.back).toEqual({
    restored, persisted: restored, reasons: null, exact_owned_reasons: [],
    ...(!restored && { cdp_reasons: [{ reason: 'HTTPStatusNotOK' }] }),
  });
  expect(reading.second.cache).toBe(true);
  expect(reading.second.paint).toEqual([paint]);
  const expected = ['back', 'timing'];
  if (back === 'late refusal') expected.splice(1, 0, 'refusal absent', 'refusal found', 'refusal found');
  if (back === 'late paints') expected.splice(1, 1, 'pageshow probe', 'back', 'timing', 'paint probe', 'timing');
  expect(reads).toEqual(expected);
});
