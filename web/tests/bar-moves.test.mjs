import { test, expect } from 'bun:test';
import { associateMoves, moveFailures } from './bar-moves.mjs';

test('pointer-move accepts traced coalescing and refuses late or lost changes', () => {
  const moves = Array.from({ length: 120 }, () => ({ status: 'presented', boundaries: 1, next: true, ms: 12 }));
  moves[12] = { status: 'browser-coalesced' };
  moves[13] = { status: 'superseded' };
  moves[14] = { status: 'unchanged' };
  expect(moveFailures('release/mobile_lab', moves)).toEqual([]);
  moves[12] = { status: 'presented', boundaries: 2, next: true, ms: 34.5 };
  moves[14] = { status: 'unpresented' };
  expect(moveFailures('release/mobile_lab', moves)).toEqual([
    'pointer-move/release/mobile_lab: 1 late, 1 unpresented',
  ]);
  expect(moveFailures('release/mobile_lab', moves.slice(1))).toContain('pointer-move/release/mobile_lab: measured 119 of 120 moves');
});

test('a same-frame pair without a write is distinct from a write overwritten before paint', () => {
  const deliveries = [
    { at: 2100, target: 'second' }, { at: 2500, target: 'first' },
    { at: 4100, target: 'second' }, { at: 4500, target: 'first' },
  ];
  const frames = [
    { sequence: 1, start: 2000, end: 3000 },
    { sequence: 2, start: 4000, end: 5000, paint: 4800, shown: 5100, paintNodes: [1, 2] },
  ];
  const changes = [{ at: 4200, target: 'second', node: 2 }, { at: 4600, target: 'first', node: 1 }];
  expect(associateMoves(deliveries, changes, frames, 'first').map(move => move.status))
    .toEqual(['superseded', 'unchanged', 'unpresented', 'presented']);
  expect(associateMoves(deliveries, [], frames, 'first').map(move => move.status))
    .toEqual(['superseded', 'unchanged', 'superseded', 'unchanged']);
});
