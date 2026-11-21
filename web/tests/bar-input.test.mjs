import { expect, test } from 'bun:test';
import { input, inputTimings, navigate, pageFor, traceStart } from './bar-driver.mjs';
import { frameIntervals, readCadence } from './bar-input-phases.mjs';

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
