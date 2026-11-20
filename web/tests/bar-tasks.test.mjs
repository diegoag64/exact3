import { test, expect } from 'bun:test';
import { coldTasks, taskFailures } from './bar-tasks.mjs';

test('startup-task refuses each long task on the measured renderer that overlaps activation', () => {
  const span = (name, ts, dur, tid = 1) => ({ name, ph: 'X', ts: ts * 1000, dur: dur * 1000, pid: 1, tid });
  const trace = [span('RunTask', 0, 52), span('RunTask', 52, 50), span('RunTask', 110, 61),
    span('RunTask', 31, 70, 2), span('RunTask', 190, 90), span('ParseHTML', 3, 40),
    span('EvaluateScript', 5, 30), span('v8.compile', 6, 3), span('Layout', 120, 6)];
  const tasks = coldTasks(trace, { start: 1000, end: 125000, pid: 1, tid: 1 });
  expect(tasks).toEqual([
    { start_ms: -1, duration_ms: 52, phases_ms: { parse: 10, evaluation: 27, compile: 3, other: 12 } },
    { start_ms: 109, duration_ms: 61, phases_ms: { layout: 6, other: 55 } },
  ]);
  expect(taskFailures('form/restart', [{ tasks }])).toEqual([
    'cold-task/form/restart sample 1: 52 ms > 50 ms (other, parse, evaluation, compile)',
    'cold-task/form/restart sample 1: 61 ms > 50 ms (other, layout)',
  ]);
  console.info('cold-task seed refused: two overlapping tasks over 50 ms; other renderer, after activation and exactly 50 ms pass');
});
