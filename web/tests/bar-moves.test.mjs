import { test, expect } from 'bun:test';
import { moveFailures, nextFrame, presentedFrames, scriptMillis } from './bar-moves.mjs';

test('pointer-move names a skipped or late move and refuses an undersized run', () => {
  const moves = Array.from({ length: 120 }, () => ({ next: true, ms: 12 }));
  expect(moveFailures('release/mobile_lab', moves)).toEqual([]);
  moves[12] = { next: false, ms: 34.5 };
  moves[14] = { next: false, ms: null };
  expect(moveFailures('release/mobile_lab', moves)).toEqual([
    'pointer-move/release/mobile_lab: 118/120 next frame; worst 34.5 ms; 1 without an observed outcome',
  ]);
  expect(moveFailures('release/mobile_lab', moves.slice(1))).toContain('pointer-move/release/mobile_lab: measured 119 of 120 moves');
  console.info('pointer-move seeds refused: late, missing and omitted outcomes');
});

test('pointer-move joins paint to presentation feedback and charges nested script once', () => {
  const phase = (name, ph, ts, args = {}, dur) => ({ name, ph, ts, args, dur, pid: 1, tid: 1 });
  const trace = [
    phase('AnimationFrame', 'b', 12, { id: 'local' }), phase('AnimationFrame', 'e', 18),
    phase('AnimationFrame::Presentation', 'n', 20, { id: 'other', begin_frame_id: { sequence_number: 10 } }),
    phase('AnimationFrame::Presentation', 'n', 25, { id: 'local', begin_frame_id: { sequence_number: 11, source_id: 2 } }),
  ];
  const [shown] = presentedFrames(trace);
  expect(shown).toEqual({ start: 12, end: 18, shown: 25, sequence: 11, source: 2 });
  const scheduled = [{ frame_time_us: 10, sequence_number: 10, source_id: 2 },
    { frame_time_us: 20, sequence_number: 11, source_id: 2 }];
  expect(nextFrame(scheduled, 9, shown)).toBe(false);
  expect(nextFrame(scheduled, 11, shown)).toBe(true);
  const call = (ts, dur, url = 'http://fixture/') =>
    phase('FunctionCall', 'X', ts, { data: { url } }, dur);
  expect(scriptMillis([call(2000, 5000), call(3000, 1000), call(6000, 4000), call(2000, 8000, 'monitor')], 1000, 9000, 'http://fixture/')).toBe(7);
});
