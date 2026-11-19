// The world and the event menus of the seeded walks (LLP 1172.011.000 §8). `check.mjs` walks the
// model alone with `step`; `emitted.mjs` drives `pageWalk` through the published page beside it.
import { world, apply } from './session.mjs';

export const WALK = {
  slots: { t1: 'A', t2: 'A', t3: 'A', t4: 'A', c1: false, c2: true, c3: false, r1: 2, r2: 2, r3: 4, s1: 'b', s2: 'b', sh: 'A', lit: 0, n: 7 },
  controls: {
    t1: { on: { input: 'accept' } }, t2: { on: { change: 'accept' } }, t3: { on: { input: 'refuse', change: 'keep', key: 'keep' } }, t4: {},
    t5: { literal: 'L', on: { input: 'keep', blur: ['also', 'lit', 1] } }, t6: { derive: ['cap', 'n', 5], on: { change: ['also', 'n', 9] } },
    c1: { kind: 'checkbox', on: { input: 'accept' } }, c2: { kind: 'checkbox' }, c3: { kind: 'checkbox', on: { press: 'keep', change: 'refuse' } },
    r1: { kind: 'range', min: 0, max: 10, step: 1, on: { change: 'accept' } }, r2: { kind: 'range', min: 0, max: 10, step: 1, on: { input: ['cap', 6], change: 'keep' } },
    r3: { kind: 'range', min: 0, max: 10, step: 2 },
    s1: { kind: 'select', on: { change: 'accept' } }, s2: { kind: 'select' },
    a1: { bind: 'sh', on: { input: 'accept' }, form: 'f' }, a2: { bind: 'sh', on: { change: 'accept' }, form: 'f' },
  },
};
const names = Object.keys(WALK.controls), texts = names.filter((n) => !WALK.controls[n].kind);
const of = (kind) => names.filter((n) => WALK.controls[n].kind === kind);
const VALUES = { text: ['A', 'B', 'C', ''], checkbox: [true, false], range: [0, 3, 8, 11], select: ['a', 'b', 'c', 'z'] };
const WRITES = [{ n: 1 }, { n: 9 }, { t1: 'B' }, { t2: 'C' }, { t2: 'A' }, { sh: 'S' }, { sh: 'A' }, { c1: true }, { c2: false }, { r1: 5 }, { r2: 9 }, { s1: 'c' }, { s2: 'z' }, { t4: 'Q' }, {}, 'refuse'];
export function random(seed) {
  let x = (0x9e3779b9 ^ Math.imul(seed + 1, 0x85ebca6b)) >>> 0;
  return (n) => { x ^= x << 13; x >>>= 0; x ^= x >>> 17; x ^= x << 5; x >>>= 0; return x % n; };
}
export function step(next, cold) {
  const pick = (list) => list[next(list.length)];
  const t = pick(texts), any = pick(names);
  const menu = [
    ['focus', any], ['blur', any], ['key', any], ['type', t, pick(VALUES.text)], ['paste', t, pick(VALUES.text)], ['drop', t, pick(VALUES.text)],
    ['fill', t, pick(VALUES.text)], ['autofill', t, pick(VALUES.text)], ['compose', t, 'か'], ['compose', t, 'x', 'A'], ['commit', t], ['abandon', t],
    ['click', pick(of('checkbox'))], ['pick', pick(of('range')), pick(VALUES.range)], ['pick', pick(of('select')), pick(VALUES.select)],
    ['offer', pick(of('select')), pick(VALUES.select)], ['escape', pick(of('select'))], ['down', pick(of('range')), pick(VALUES.range)],
    ['move', pick(of('range')), pick(VALUES.range)], ['up', pick(of('range'))], ['cancel', pick(of('range'))], ['change', pick([...of('range'), ...of('select')])],
    ['silent', any, pick(VALUES[WALK.controls[any].kind ?? 'text'])], ['synthetic', t, pick(VALUES.text)],
    ['reset', 'f'], ['windowblur'], ['bounds', pick(of('range')), pick([{ max: 5 }, { max: 10 }, { step: 2 }])],
    ...(cold ? [['restore', any, pick(VALUES[WALK.controls[any].kind ?? 'text'])]] : [
      ['turn', pick(WRITES)], ['timer', pick(WRITES)], ['reply', pick(WRITES)], ['task'], ['remove', any], ['mount', any], ['cover', any], ['uncover', any],
      ['disable', any], ['enable', any], ['freeze'], ['thaw'], ['return'],
    ]),
  ];
  return pick(menu);
}

// A walk the driver can perform with the browser's own input, or with a dispatched notification
// whose shape platform.json holds. The model runs beside the generator so that a walk holds one
// pointer: a drag starts only when none is in progress, on a control that has focus.
export function pageWalk(seed) {
  const next = random(seed * 7919 + 13), pick = (list) => list[next(list.length)];
  const w = world(WALK), events = [['activate']];
  apply(w, events[0]);
  for (let length = 10 + next(11); events.length < length;) {
    const state = (fact) => names.find((n) => w.controls[n].mounted && w.controls[n][fact]);
    const t = pick(texts), any = pick(names), r = pick(of('range')), dragging = state('gesture'), composing = state('composing');
    const focused = texts.find((n) => w.controls[n].focus), value = pick(VALUES.text);
    // A thumb position every range of the world can hold: even, and within its maximum.
    const at = () => pick([0, 4, 8].filter((v) => v <= w.controls[dragging ?? r].max));
    // What a person could do next is weighted over what does nothing.
    const menu = [
      ['focus', t], ['focus', any], ['click', pick(of('checkbox'))], ['pick', r, at()], ['pick', pick(of('select')), pick(['a', 'b', 'c'])],
      ...(focused ? [['type', focused, value], ['type', focused, value], ['type', focused, value], ['compose', focused, 'か'], ['key', focused], ['blur', focused]] : [['focus', t], ['focus', t]]),
      ...(composing ? [['commit', composing], ['commit', composing], ['abandon', composing], ['compose', composing, 'かな']] : []),
      dragging ? ['move', dragging, at()] : ['down', r, at()], dragging ? ['up', dragging] : ['down', r, at()],
      ['turn', pick(WRITES)], ['timer', pick(WRITES)], ['reply', pick(WRITES)], ['reply', pick(WRITES)], ['remove', any], ['mount', any], ['disable', any], ['enable', any],
      ['reset', 'f'], ['windowblur'], ['bounds', r, pick([{ max: 5 }, { max: 10 }])],
    ];
    const event = pick(menu);
    for (const each of event[0] === 'down' ? [['focus', event[1]], event] : [event]) { events.push(each); apply(w, each); }
  }
  return { id: 'walk-' + seed, name: 'a seeded walk', world: WALK, events, model: {}, main: 'same' };
}
