import { expect, test } from 'bun:test';
import { activationWindow, lostPresses, pressOutcome } from './bar-activation.mjs';

test('cold activation reports signed paint gaps and refuses missing listeners', () => {
  const observed = { paint: 30, contentful: 34, listeners: { click: 28, submit: 32 } };
  expect(activationWindow(observed, ['click', 'submit'])).toEqual({ ready: 32, paint: 2, contentful: -2 });
  delete observed.listeners.submit;
  expect(() => activationWindow(observed, ['click', 'submit'])).toThrow('missing submit attachment');
});

test('an early trusted press with no visible outcome is lost only if it hit the control', () => {
  const hit = { target: 'mark', time: 30, trusted: true };
  expect(pressOutcome(hit, 'mark', true)).toBe('presented');
  expect(pressOutcome(hit, 'mark', false)).toBe('lost');
  expect(pressOutcome({ ...hit, target: 'other' }, 'mark', false)).toBe('unexposed');
  expect(pressOutcome({ ...hit, trusted: false }, 'mark', true)).toBe('unverified');
  expect(lostPresses([{ route: 'live', profile: 'mobile_lab', presses: [
    { status: 'presented' }, { status: pressOutcome(hit, 'mark', false) }, { status: 'unexposed' },
  ] }])).toEqual(['cold-activation/live/mobile_lab: 1/3 trusted presses lost']);
  console.info('activation seeds refused: missing listener, lost outcome, wrong target and untrusted input');
});
