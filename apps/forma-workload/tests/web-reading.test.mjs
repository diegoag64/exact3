import { expect, test } from 'bun:test';
import { editedFrame } from './web-reading.mjs';

test('a late presentation for the previous frame cannot settle the edit', () => {
  const on = (name, ts, fields = {}) => ({ name, ts, pid: 7, tid: 9, ...fields });
  const frameId = sequence_number => ({ source_id: 3, sequence_number });
  const schedule = (sequence, ts) => on('Scheduler::BeginFrame', ts, { tid: 10,
    args: { args: frameId(sequence) } });
  const animation = (sequence, ts) => on('AnimationFrame', ts, { ph: 'b',
    args: { id: sequence, animation_frame_timing_info: { begin_frame_id: frameId(sequence) } } });
  const presentation = (sequence, ts) => on('AnimationFrame::Presentation', ts,
    { args: { id: sequence, begin_frame_id: frameId(sequence) } });
  const edited = presentation(12, 80);
  const trace = [
    schedule(11, 10), animation(11, 11),
    on('forma-apply-start', 20), on('forma-apply-end', 25),
    schedule(12, 30), animation(12, 33),
    on('ProxyMain::BeginMainFrame', 32, { ph: 'X', dur: 21, args: { begin_frame_id: 12 } }),
    on('Paint', 40, { ph: 'X', dur: 4, args: { data: { frame: 'page' } } }),
    on('ProxyMain::BeginMainFrame::commit', 45, { ph: 'X', dur: 5 }),
    presentation(11, 60), edited, on('forma-presented', 90),
  ];
  const { frame } = editedFrame(trace);
  expect(frame).toMatchObject({ paint: 40, commit: 50, shown: edited.ts, presented_sequence: 12 });

  const earlyAck = trace.slice(0, -1).concat(on('forma-presented', 70));
  expect(() => editedFrame(earlyAck)).toThrow('before acknowledging');
  expect(editedFrame(earlyAck, true).frame).toEqual(frame);
  const missingFeedback = earlyAck.filter(event => event !== edited);
  expect(() => editedFrame(missingFeedback, true)).toThrow('no Chromium presentation feedback');
});
