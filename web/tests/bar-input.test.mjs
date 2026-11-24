import { expect, test } from 'bun:test';
import { input, inputTimings, navigate, outcomeActions, pageFor, traceStart } from './bar-driver.mjs';
import { frameIntervals, readCadence } from './bar-input-phases.mjs';
import { rendererFrames, scriptWork } from './bar-frames.mjs';

test('a tap starts at its writing event and needs the matching paint feedback', () => {
  const press = { type: 'pointerdown', hardware: 9900, at: 10000 };
  const click = { type: 'click', hardware: 25500, at: 25700 };
  const tasks = [{ start: 10000, end: 10300 }, { start: 25600, end: 26000 }];
  const frames = [
    { start: 16100, end: 16800, begin: 16000, period: 16666, paint: 16500, shown: 17200 },
    { start: 32600, end: 33300, begin: 32666, period: 16666, paint: 33000, shown: 44000 },
  ];
  const ticks = [16000, 32666, 49332];
  const cadence = new Map([[0, { ticks, starts: new Map(ticks.map(tick => [tick, tick])) }]]);
  const [action] = outcomeActions([press, click], [25800], tasks, frames, cadence);
  expect(action.event).toBe(click);
  expect(action.boundaries).toBe(1);
  expect(action.ms).toBe(18.5);
  expect(outcomeActions([press], [25800], tasks, frames)[0].event).toBeUndefined();
  const [late] = outcomeActions([press, click], [25800], tasks, [frames[0], { ...frames[1], shown: 50000 }], cadence);
  expect(late.boundaries).toBe(2);
  const [missing] = outcomeActions([press, click], [25800], tasks, [frames[0], { ...frames[1], shown: undefined }]);
  expect(missing.boundaries).toBeNull();
});

test('renderer evidence requires the painted frame id and measures nested script once', () => {
  const event = (name, ts, args, dur = 0) => ({ pid: 1, tid: 2, name, ts, ph: 'X', args, dur });
  const frame = event('ProxyMain::BeginMainFrame', 10000, { begin_frame_id: 10 }, 1200);
  const paint = event('Paint', 10600, {}, 100);
  const commit = event('ProxyMain::BeginMainFrame::commit', 10900, {}, 150);
  const feedback = event('AnimationFrame::Presentation', 13000, { begin_frame_id: { source_id: 4294967301, sequence_number: 10 } });
  const schedule = event('Scheduler::BeginFrame', 10000, { args: {
    source_id: 5, sequence_number: 10, frame_time_us: 9900, interval_us: 16666,
  } });
  const animation = { ...event('AnimationFrame', 10000, { id: 'measured',
    animation_frame_timing_info: { begin_frame_id: { source_id: 4294967301, sequence_number: 10 } } }), ph: 'b' };
  feedback.args.id = 'measured';
  const [shown] = rendererFrames([frame, paint, commit, feedback, schedule, animation],
    [frame, paint, commit, feedback, animation]);
  expect(shown).toMatchObject({ paint: 10600, commit: 11050, shown: 13000, begin: 9900, period: 16666, paint_ms: 0.1 });
  const row = "LayoutFlexibleBox DIV id='row-b'";
  const invalidator = event('PaintInvalidator::InvalidatePaint()', 10500, { object: row });
  const client = (name, ts) => ({ ...event('InvalidateDisplayItemClient', ts, {
    client: name, reason: 'background',
  }), pid: 0, tid: 0 });
  const paintTrace = [frame, invalidator, paint, feedback, animation];
  const [identified] = rendererFrames([...paintTrace, schedule, client(row, 10501),
    client("LayoutFlexibleBox DIV id='other-row'", 10502)], paintTrace, ['row-b', 'other-row']);
  expect(identified.paintClients).toEqual([{ key: 'row-b', at: 10501, reason: 'background' }]);

  const wrong = { ...feedback, args: { ...feedback.args, id: 'other' } };
  expect(rendererFrames([frame, paint, wrong, schedule, animation], [frame, paint, wrong, animation])[0].shown).toBeUndefined();
  const beforeTaskEnd = { ...feedback, ts: 10800 };
  expect(rendererFrames([frame, paint, beforeTaskEnd, schedule, animation],
    [frame, paint, beforeTaskEnd, animation])[0].shown).toBe(10800);
  const beforePaintEnd = { ...feedback, ts: 10650 };
  expect(rendererFrames([frame, paint, beforePaintEnd, schedule, animation],
    [frame, paint, beforePaintEnd, animation])[0].shown).toBeUndefined();
  const later = { ...feedback, args: { ...feedback.args,
    begin_frame_id: { source_id: 4294967301, sequence_number: 11 } } };
  expect(rendererFrames([frame, paint, later, schedule, animation], [frame, paint, later, animation])[0])
    .toMatchObject({ sequence: 10, presented_sequence: 11, shown: 13000, begin: undefined });

  const call = (ts, dur, tts, tdur, url = 'http://fixture/') => ({
    ...event('FunctionCall', ts, { data: { url } }, dur), tts, tdur,
  });
  const calls = [call(10000, 900, 100, 700), call(10100, 350, 200, 300), call(10400, 200, 500, 200, 'http://observer/')];
  expect(scriptWork(calls, 9900, 11000, 'http://fixture/')).toMatchObject({ wall_ms: 0.9, cpu_ms: 0.7 });
  const withoutThreadClock = call(10900, 100, undefined, undefined);
  expect(scriptWork([...calls, withoutThreadClock], 9900, 11000, 'http://fixture/'))
    .toMatchObject({ wall_ms: 1, cpu_ms: 0.7, unclocked_wall_ms: 0.1 });
});

async function checkReplacement(p, keyboard) {
  await p.evaluate(`(() => {
    const field = document.querySelector('input');
    field.value = 'first@example.invalid';
    self.edits = [];
    field.oninput = e => edits.push(e.isTrusted);
  })()`);
  const finish = await traceStart(p);
  let trace;
  try {
    const frame = (await p.call('Page.getFrameTree')).frameTree.frame.id;
    const before = await p.evaluate('performance.now()');
    await input(p, 'address', keyboard, 'next');
    await Bun.sleep(160);
    trace = await finish();
    const { value, edits } = await p.evaluate('({ value: document.querySelector("input").value, edits })');
    if (value !== 'next') throw Error(`Typing did not replace existing field text: ${value}`);
    expect(edits).toEqual([true, true, true, true]);
    expect(inputTimings(trace, frame, before).length).toBeGreaterThan(0);
  } finally { if (!trace) await finish(); }
}

test('trusted keyboard and pointer typing replace a field that holds text', async () => {
  const p = await pageFor({ cpu_slowdown: 1 });
  try {
    await navigate(p, 'data:text/html,<input data-testid="address">', 'address');
    for (const keyboard of [true, false]) await checkReplacement(p, keyboard);
    expect((await readCadence(p)).length).toBeGreaterThanOrEqual(5);
    const withoutCommand = { ...p, call(method, args) {
      if (method === 'Input.dispatchKeyEvent' && args.code === 'KeyA') {
        const { commands, ...key } = args;
        args = { ...key, modifiers: process.platform === 'darwin' ? 2 : 0 };
      }
      return p.call(method, args);
    } };
    await expect(checkReplacement(withoutCommand, true)).rejects.toThrow('Typing did not replace existing field text');
  } finally { await p.close(); }
}, 10000);

test('the Mac and mobile lab windows cover their emulated viewport', async () => {
  for (const [profile, width, height] of [
    [{ cpu_slowdown: 1 }, 1280, 900],
    [{ cpu_slowdown: 4, rtt_ms: 150, down_kbps: 1600, up_kbps: 750, viewport: [390, 844] }, 390, 844],
  ]) {
    const p = await pageFor(profile);
    try {
      expect(p.surface.viewport).toEqual({ width, height });
      expect(p.surface.content.width).toBeGreaterThanOrEqual(width);
      expect(p.surface.content.height).toBeGreaterThanOrEqual(height);
    } finally { await p.close(); }
  }
}, 10000);

test('a small browser content area refuses measurement before any input', async () => {
  const opening = pageFor({ cpu_slowdown: 1 }, { windowSize: [1280, 500] });
  try {
    await expect(opening).rejects.toThrow(/Cannot measure: browser content \d+ × \d+ does not cover emulated viewport 1280 × 900/);
  } finally { await (await opening.catch(() => null))?.close(); }
}, 10000);

test('an input to a control clipped by the displayed surface is refused', async () => {
  const p = await pageFor({ cpu_slowdown: 1 });
  try {
    const html = '<button style="position:fixed;left:-10px;top:40px" data-testid="clipped">Click</button>';
    await navigate(p, 'data:text/html,' + encodeURIComponent(html), 'clipped');
    await p.evaluate('self.clicks = 0; document.querySelector("button").onclick = () => clicks++');
    for (const keyboard of [false, true]) {
      await expect(input(p, 'clipped', keyboard)).rejects.toThrow(/Cannot measure: control clipped .*outside displayed surface/);
    }
    expect(await p.evaluate('clicks')).toBe(0);
    await p.evaluate('document.querySelector("button").style.left = "10px"');
    await input(p, 'clipped', false);
    expect(await p.evaluate('clicks')).toBe(1);
    await expect(input(p, 'clipped', false, undefined, { async readPress(phase) {
      if (phase === 'after') await p.evaluate('document.querySelector("button").style.left = "-10px"');
    } })).rejects.toThrow(/Cannot measure: control clipped .*outside displayed surface/);
    expect(await p.evaluate('clicks')).toBe(1);
  } finally { await p.close(); }
}, 10000);

test('frame cadence requires consecutive presentation feedback from the measured renderer', () => {
  const renderer = { pid: 1, tid: 1 };
  const frame = (id, sequence, shown, source = 1) => [
    { ...renderer, ts: shown - 200, name: 'AnimationFrame', ph: 'b', args: { id } },
    { ...renderer, ts: shown - 100, name: 'AnimationFrame', ph: 'e' },
    { ...renderer, ts: shown, name: 'AnimationFrame::Presentation', args: { id,
      begin_frame_id: { source_id: source, sequence_number: sequence } } },
  ];
  const clock = { ...renderer, ts: 1000, name: 'bar-frame-cadence' };
  const trace = [clock, ...frame(1, 1, 20000), ...frame(2, 2, 36667),
    ...frame(3, 4, 70000), ...frame(4, 5, 86667, 2), ...frame(5, 6, 103334, 2)];
  expect(frameIntervals(trace)).toEqual([16.667, 16.667]);
  const withoutFeedback = trace.filter(event => event.name !== 'AnimationFrame::Presentation');
  expect(() => frameIntervals(withoutFeedback)).toThrow('missing consecutive presentation feedback');
});
