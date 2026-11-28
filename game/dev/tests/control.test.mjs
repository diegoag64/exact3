// Two controls of the tuning panel walked whole (LLP 1183.012 V5, law 7): a colour, and a number box
// whose change waits behind the colour's. The panel runs on a stand-in of the few elements it uses,
// against a session of those two fields and a model of the controls: what each shows, what it holds
// as typed, the revision its author has seen, what is queued and what is in flight, and whether its
// author is typing in the colour. Over every sequence of up to six events the panel is compared with
// the model after each, and two invariants hold: (a) what is sent is what its control showed when it
// was sent, at a revision whose value its author had been shown; and (b) no other caller's change is
// overwritten before the panel has shown it.
import { expect, test } from 'bun:test';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { loader, page, under } from './standin.mjs';

const PANEL = readFileSync(join(import.meta.dir, '..', 'panel.mjs'), 'utf8');
const PATH = 'Paint/wall/tint', START = '#11223344', BOX = 'f-Paint_2f_wall_2f_tint';
const COUNT = 'Paint/wall/count', COUNTED = '5', NUMBER = 'f-Paint_2f_wall_2f_count';
const EVENTS = ['valid', 'invalid', 'accept', 'stale', 'refuse', 'other', 'describe', 'held', 'back', 'focus', 'four', 'four-e'];

/** A colour's channels as its boxes show them, and its text as the panel sends it. */
const channels = hex => [1, 3, 5, 7].map(i => String(parseInt(hex.slice(i, i + 2), 16)));
const hexOf = shows => `#${shows.map(s => Number(s).toString(16).padStart(2, '0')).join('')}`;
const key = shows => shows.map(Number).join(',');

/** The session of two fields: their values, saved texts and revision, each path's last change, and who made the colour's. */
class Two {
  constructor() {
    Object.assign(this, { values: { [PATH]: START, [COUNT]: COUNTED }, saved: { [PATH]: START, [COUNT]: COUNTED }, revision: 0, touched: {}, other: null });
    this.history = [{ ...this.values }];
  }
  get value() {
    return this.values[PATH];
  }
  change(path, value, other = null) {
    this.revision += 1;
    this.values[path] = value;
    this.touched[path] = this.revision;
    if (path === PATH) this.other = other;
    this.history.push({ ...this.values });
  }
  describe() {
    const at = (name, type, unit, shape, path) => ({ name, type, unit, variants: [], path, value: this.values[path], written: this.values[path], saved: this.saved[path], shape, fields: [] });
    const fields = [at('tint', '[u8; 4]', 'srgb8', { kind: 'array', length: 4, item: { kind: 'u8' } }, PATH), at('count', 'u32', '', { kind: 'u32' }, COUNT)];
    return { ok: true, revision: this.revision, types: { Paint: [{ key: 'wall', file: 'looks.scene', fields }] }, conflicts: [], diagnostics: [] };
  }
}

/** The controls as they are meant to be, request by request. */
class Model {
  constructor(answer) {
    Object.assign(this, { shows: channels(START), typed: null, value: START, saved: START, seen: -1, known: -1, pending: null, queue: [], inflight: null, focused: false });
    this.count = { shows: COUNTED, typed: null, value: COUNTED, seen: -1, pending: null };
    this.inflight = { op: 'describe', body: {} };
    this.answer(answer);
  }
  valid(red) {
    this.shows = [red, ...this.shows.slice(1)];
    this.typed = null;
    this.pending = hexOf(this.shows);
    this.enqueue('set');
  }
  invalid(text) {
    this.shows = [text, ...this.shows.slice(1)];
    this.typed = text;
    this.pending = null;
  }
  four() {
    Object.assign(this.count, { shows: '4', typed: null, pending: '4' });
    this.enqueue('count');
  }
  fourE() {
    Object.assign(this.count, { shows: '(no number)', typed: '4e', pending: null });
  }
  enqueue(op) {
    if (op === 'revert' || !this.queue.includes(op)) this.queue.push(op === 'revert' ? { op, revision: this.seen } : op);
    this.pump();
  }
  pump() {
    if (this.inflight || !this.queue.length) return;
    const next = this.queue.shift(), op = typeof next === 'string' ? next : next.op;
    if (op === 'set' && this.pending === null) return this.pump();
    if (op === 'count' && this.count.pending === null) return this.pump();
    if (op === 'count') {
      this.inflight = { op: 'set', body: { path: COUNT, value: this.count.pending, revision: this.count.seen } };
      this.count.pending = null;
      return;
    }
    const body = op === 'set' ? { path: PATH, value: this.pending, revision: this.seen } : op === 'revert' ? { path: PATH, revision: next.revision } : {};
    if (op === 'set') this.pending = null;
    this.inflight = { op, body };
  }
  /** Shows the session's value, setting aside a refused text, and records it as seen. */
  shown(seen) {
    Object.assign(this, { shows: channels(this.value), typed: null, seen });
  }
  shownCount(seen) {
    Object.assign(this.count, { shows: this.count.value, typed: null, seen });
  }
  answer(a) {
    const { op, body } = this.inflight, stale = a.refused === 'stale';
    this.inflight = null;
    if (a.ok && body.path === PATH && ['set', 'revert'].includes(op)) {
      for (const queued of this.queue) if (queued.op === 'revert' && queued.revision === body.revision) queued.revision = a.revision;
    }
    const jumped = a.revision > this.known + (op === 'set' && a.ok ? 1 : 0);
    if (op === 'revert' && a.ok && a.revision === this.known + 1) {
      this.value = this.saved;
      if (this.pending === null) this.shown(a.revision);
      else this.seen = a.revision;
    }
    this.known = a.revision;
    if (op === 'describe') {
      const [f, c] = a.types.Paint[0].fields;
      // A focused control keeps what its author is typing while its value is unchanged.
      const typing = this.focused && f.value === this.value;
      Object.assign(this, { value: f.value, saved: f.saved });
      if (this.pending === null && !typing) this.shown(a.revision);
      this.count.value = c.value;
      if (this.count.pending === null) this.shownCount(a.revision);
    } else if (op === 'set' && body.path === COUNT) {
      if (a.ok) Object.assign(this.count, { value: body.value, seen: a.revision });
      else if (this.count.pending === null) this.shownCount(this.count.seen);
      if (jumped) this.enqueue('describe');
    } else if (op === 'set') {
      if (a.ok) Object.assign(this, { value: body.value, seen: a.revision });
      else if (stale) {
        Object.assign(this, { value: a.value, pending: null, queue: this.queue.filter(q => q !== 'set') });
        this.shown(a.revision);
      } else if (this.pending === null) this.shown(this.seen);
      if (jumped || stale) this.enqueue('describe');
    } else this.enqueue('describe');
    this.pump();
  }
}

/** Lets every answer delivered run its course through the panel's promises. */
async function settle() {
  for (let i = 0; i < 40; i += 1) await null;
}

/** The panel of `make`, its session and its model, driven by `run(events)`. A broken invariant is
 * recorded in `w.faults` as `(a)` or `(b)` with its step, and ends the run unless `collect` is set. */
async function world(make, { collect = false } = {}) {
  const { roots, byId, document } = page();
  const session = new Two(), displays = [], w = { open: null, step: 0, sends: 0, faults: [], differs: null };
  const boxes = () => [1, 2, 3, 4].map(i => byId(`${BOX}-${i}`));
  const number = () => byId(NUMBER);
  const display = () => boxes().map(b => b.value);
  const shows = () => (number().validity.badInput ? '(no number)' : number().value);
  const fault = (invariant, why) => w.faults.push({ step: w.step, invariant, why });
  const fail = why => {
    throw new Error(why);
  };
  const fetch = (url, { body }) =>
    new Promise(resolve => {
      const op = url.slice('/tune/'.length), parsed = JSON.parse(body);
      // Recorded, not thrown: the panel catches what its request throws.
      if (op === 'set') {
        w.sends += 1;
        const colour = parsed.path === PATH, now = colour ? key(display()) : shows(), sent = colour ? key(channels(parsed.value)) : parsed.value;
        const was = session.history[parsed.revision]?.[parsed.path];
        if (sent !== now) fault('(a)', `sent ${parsed.value} while the control showed ${now}`);
        if (!displays.some(([, path, k]) => path === parsed.path && k === (colour ? key(channels(was)) : was))) fault('(a)', `sent at revision ${parsed.revision}, whose value ${was} its author was never shown`);
      }
      w.open = { op, body: parsed, resolve, then: session.describe() };
    });
  const window = { addEventListener: (type, listener) => type === 'focus' && (w.focus = listener) };
  const view = make(document, { hash: '#token' }, window, fetch, { timeout: () => undefined }, () => 0, () => {});
  const answer = a => {
    const open = w.open;
    w.open = null;
    open.resolve({ json: async () => a });
    return a;
  };
  const shown = () => displays.push([w.step, PATH, key(display())], [w.step, COUNT, shows()]);
  const first = session.describe();
  answer(first);
  await settle();
  const model = new Model(first);
  shown();
  const back = () => under(roots, n => n.tagName === 'BUTTON' && n.attributes['aria-label']?.startsWith('Put back tint'));
  /** Whether `kind` can happen now, and what it does to the panel, the session and the model. */
  const events = {
    valid: () => true,
    invalid: () => true,
    other: () => true,
    accept: () => ['set', 'revert'].includes(w.open?.op) && (session.touched[w.open.body.path] ?? 0) <= w.open.body.revision,
    stale: () => ['set', 'revert'].includes(w.open?.op) && (session.touched[w.open.body.path] ?? 0) > w.open.body.revision,
    refuse: () => w.open?.op === 'set' && (session.touched[w.open.body.path] ?? 0) <= w.open.body.revision,
    describe: () => w.open?.op === 'describe',
    schema: () => w.open?.op === 'describe',
    held: () => w.open?.op === 'describe' && w.open.then.revision !== session.revision,
    back: () => back().length > 0,
    // The window gains focus with the colour's red box focused, once: the panel asks for a description.
    focus: () => !model.focused,
    // The number box is typed in while another request waits: `4`, then `4e`.
    four: () => w.open !== null && w.open.body.path !== COUNT && model.count.pending === null && model.count.shows === model.count.value,
    'four-e': () => model.count.pending === '4',
  };
  const apply = {
    valid: () => {
      const red = String(19 + w.step);
      boxes()[0].value = red;
      boxes()[0].fire('input');
      model.valid(red);
    },
    invalid: () => {
      boxes()[0].value = '300';
      boxes()[0].fire('input');
      model.invalid('300');
    },
    other: () => {
      const channel = channels(session.value);
      channel[1] = String(99 + w.step);
      session.change(PATH, hexOf(channel), { value: hexOf(channel), at: w.step });
    },
    accept: () => {
      const { op, body } = w.open;
      if (op === 'set') {
        const other = session.other;
        if (body.path === PATH && other && !displays.some(([at, path, k]) => at >= other.at && path === PATH && k === key(channels(other.value)))) {
          fault('(b)', `${body.value} overwrote another caller's ${other.value} before the panel showed it`);
        }
        session.change(body.path, body.value);
        model.answer(answer({ ok: true, path: body.path, part: '00', digest: '0x0', revision: session.revision }));
      } else {
        const reverted = session.value !== session.saved[PATH] ? [PATH] : [];
        if (reverted.length) session.change(PATH, session.saved[PATH]);
        model.answer(answer({ ok: true, reverted, revision: session.revision }));
      }
    },
    stale: () => {
      const { path, revision } = w.open.body, value = session.values[path];
      const message = `${path} changed after revision ${revision}: it is ${value} now; set it again if you still mean it`;
      model.answer(answer({ ok: false, refused: 'stale', path, value, message, revision: session.revision }));
    },
    refuse: () => model.answer(answer({ ok: false, refused: 'refused', path: w.open.body.path, message: 'the checker refuses it', diagnostics: [], revision: session.revision })),
    describe: () => model.answer(answer(session.describe())),
    schema: () => {
      const next = session.describe();
      next.types.Paint[0].fields[1].hints = { extent: [0, 100], step: 1 };
      model.answer(answer(next));
    },
    held: () => model.answer(answer(w.open.then)),
    back: () => {
      back()[0].fire('click');
      model.enqueue('revert');
    },
    focus: () => {
      document.activeElement = boxes()[0];
      w.focus();
      model.focused = true;
      model.enqueue('describe');
    },
    four: () => {
      number().value = '4';
      number().fire('input');
      model.four();
    },
    'four-e': () => {
      // A number box holding `4e` holds no number: its value is empty and its input bad.
      number().value = '';
      number().validity.badInput = true;
      number().fire('input');
      model.fourE();
    },
  };
  /** The panel's controls against the model's. */
  const compare = () => {
    const { fields } = view(), e = fields.get(PATH), c = fields.get(COUNT);
    const panel = {
      shows: display(), typed: Boolean(e.refused), seen: e.seen, value: e.value, inflight: w.open && { op: w.open.op, body: w.open.body },
      count: { shows: shows(), typed: Boolean(c.refused), seen: c.seen, value: c.value },
    };
    const m = model.count;
    const meant = {
      shows: model.shows, typed: model.typed !== null, seen: model.seen, value: model.value, inflight: model.inflight,
      count: { shows: m.shows, typed: m.typed !== null, seen: m.seen, value: m.value },
    };
    if (JSON.stringify(panel) !== JSON.stringify(meant)) w.differs ??= { step: w.step, why: `the panel holds ${JSON.stringify(panel)}; the model ${JSON.stringify(meant)}` };
  };
  compare();
  if (w.differs) fail(w.differs.why);
  return {
    w,
    display,
    note: () => byId(`${BOX}-note`).textContent,
    /** Accepts the set in flight, past the model. */
    async accept() {
      session.change(w.open.body.path, w.open.body.value);
      answer({ ok: true, path: w.open.body.path, part: '00', digest: '0x0', revision: session.revision });
      await settle();
    },
    /** Types `text` into the channel `i` (0 is red) alone, past the model. */
    async type(i, text) {
      boxes()[i].value = text;
      boxes()[i].fire('input');
      await settle();
    },
    /** Runs `sequence`, throwing where an invariant fails unless faults are collected; gives the events
     * that can happen after it. Where the panel first differs from the model is kept in `w.differs`. */
    async run(sequence) {
      for (const kind of sequence) {
        w.step += 1;
        if (!events[kind]()) fail(`${kind} cannot happen here`);
        apply[kind]();
        await settle();
        if (w.faults.length && !collect) fail(w.faults.map(f => `${f.invariant} ${f.why}`).join('; '));
        shown();
        compare();
      }
      return EVENTS.filter(kind => events[kind]());
    },
  };
}

/** Every sequence of up to `depth` events over the panel `source`: the counts a length, and each failure:
 * an invariant broken, which ends its sequence, or the event at which the panel first differs from the model.
 * With `until`, the walk ends at the first failure that names it. */
async function walk(source, depth = 6, until = null) {
  const make = loader(source), counts = [], failures = [];
  let frontier = [[]], sends = 0;
  for (let d = 0; d <= depth; d += 1) {
    const next = [];
    counts.push(frontier.length);
    for (const sequence of frontier) {
      try {
        const w = await world(make), after = await w.run(sequence);
        sends += w.w.sends;
        if (w.w.differs?.step === d) failures.push(`${sequence.join(', ')}: ${w.w.differs.why}`);
        if (d < depth) for (const kind of after) next.push([...sequence, kind]);
      } catch (error) {
        failures.push(`${sequence.join(', ')}: ${error.message}`);
      }
      if (until && failures.some(f => f.includes(until))) return { counts, failures, sends };
    }
    frontier = next;
  }
  return { counts, failures, sends };
}

const seeded = (from, to) => {
  if (!PANEL.includes(from)) throw new Error(`the seed changes nothing in panel.mjs: ${from}`);
  return PANEL.replace(from, to);
};

async function queuedPutBack(source) {
  const w = await world(loader(source));
  await w.run(['valid', 'accept', 'valid', 'back', 'accept']);
  expect(w.w.open).toMatchObject({ op: 'revert', body: { path: PATH, revision: 2 } });
  expect(w.w.differs).toBeNull();
  await w.run(['accept', 'describe']);
  expect(w.display()).toEqual(channels(START));
}
test('a put back inside a drag follows the delayed answer to the panel’s own set', () => queuedPutBack(PANEL));
test('seed: a queued put back that retains its revision before the set answer is refused', async () => {
  await expect(queuedPutBack(seeded('waiting.revision = answer.revision;', 'waiting.revision = body.revision;'))).rejects.toThrow();
});

test('a queued put back stays stale across an external change or description', async () => {
  for (const events of [
    ['valid', 'accept', 'valid', 'back', 'other', 'stale', 'stale', 'describe'],
    ['valid', 'accept', 'focus', 'back', 'other', 'describe', 'stale', 'describe'],
  ]) {
    const w = await world(loader(PANEL));
    await w.run(events);
    expect(w.w.differs).toBeNull();
    expect(w.display()).not.toEqual(channels(START));
  }
});

test('a stale answer shows the newer value and sets aside a refused text, so a corrected channel is sent over what was shown', async () => {
  const w = await world(loader(PANEL));
  await w.run(['other', 'valid', 'invalid', 'stale']);
  expect(w.display()).toEqual(['17', '100', '51', '68']);
  await w.run(['valid', 'describe']);
  expect([w.w.open.body, w.w.differs]).toEqual([{ path: PATH, value: '#18643344', revision: 1 }, null]);
});

test('every sequence of up to six events keeps the control as the model does, sends what it shows and overwrites no unseen change', async () => {
  const { counts, failures, sends } = await walk(PANEL);
  console.log(JSON.stringify({ sequences: counts, total: counts.reduce((a, b) => a + b, 0), sends, failures: failures.length, first: failures.slice(0, 3) }));
  expect(failures).toEqual([]);
}, 600_000);

/** Each spelling typed as green: the colour sent, or null where it is refused at the control. */
async function bytes(source) {
  // Each is still shown as typed once it is sent and once its answer has come.
  const read = {};
  for (const typed of ['17.0', '1e2', '1.7E1', '2.55e2', '0.17e2', '1700e-2', '0', '-0', '17.5', '256', '-1', '1e3', '2.555e2', '1e-1', '17.0000000000000001']) {
    const w = await world(loader(source));
    await w.type(1, typed);
    expect(w.display()[1]).toBe(typed);
    read[typed] = w.w.open?.op === 'set' ? w.w.open.body.value : w.note().includes(`green ${typed} is not a byte`) ? null : 'neither';
    if (read[typed]) await w.accept();
    expect(w.display()[1]).toBe(typed);
  }
  return read;
}

const BYTES = {
  ...{ '17.0': '#11113344', '1e2': '#11643344', '1.7E1': '#11113344', '2.55e2': '#11ff3344', '0.17e2': '#11113344', '1700e-2': '#11113344', 0: '#11003344', '-0': '#11003344' },
  ...{ 17.5: null, 256: null, '-1': null, '1e3': null, '2.555e2': null, '1e-1': null, '17.0000000000000001': null },
};

test('a byte is a whole number from 0 to 255 by its value, in any spelling a number box takes, and is shown as typed', async () => {
  expect(await bytes(PANEL)).toEqual(BYTES);
});

test('seed: a byte read by its spelling, digits alone, is refused', async () => {
  const source = seeded('(eight && byteOf(b.value) === null)', "(eight && !(/^\\d+$/.test(b.value) && Number(b.value) <= 255))");
  expect((await bytes(source))['17.0']).toBeNull();
});

test('seed: a byte read through a float is refused', async () => {
  const source = seeded('(eight && byteOf(b.value) === null)', '(eight && !(Number.isInteger(Number(b.value)) && Number(b.value) >= 0 && Number(b.value) <= 255))');
  const read = await bytes(source.replace('hex2(byteOf(b.value))', 'hex2(Number(b.value))'));
  expect(read['17.0000000000000001']).toBe('#11113344');
});

// Seeds of the walk: each puts back a way the control once went wrong, and some sequence is refused.
const WALKED = {
  'a stale answer that keeps a refused text': ['      shown(e, answer.revision);\n      noteAt(e, answer.message);', '      e.seen = answer.revision;\n      noteAt(e, answer.message);', 'never shown'],
  'a describe that records as seen what a pending change hides': ['    if (!pending.has(f.path) && !typing) shown(e, answer.revision);', '    if (!pending.has(f.path) && !typing) shown(e, answer.revision);\n    else e.seen = answer.revision;', 'never shown'],
  "a refusal of an earlier change that keeps the text refused here": ['      if (!pending.has(path)) shown(e, e.seen);\n', '', 'the model'],
  "a description that replaces a focused control's text while its value is unchanged": ['    if (!pending.has(f.path) && !typing) shown(e, answer.revision);', '    if (!pending.has(f.path)) shown(e, answer.revision);', 'the model'],
  'a number box that keeps its queued change when it holds no number': ["return refuse(unreadable(f.name, from));", 'return;', 'while the control showed (no number)'],
  'a put back answered and not shown': ['      else shown(e, answer.revision);', '      else e.seen = answer.revision;', 'the model'],
};
for (const [name, [from, to, reason]] of Object.entries(WALKED)) {
  test(`seed: ${name} is refused`, async () => {
    const { failures } = await walk(seeded(from, to), 6, process.env.TUNE_SEEDS ? null : reason);
    if (process.env.TUNE_SEEDS) console.log(`${name}: ${failures.length} sequences refused; first: ${failures[0]?.slice(0, 300)}`);
    expect(failures.some(f => f.includes(reason))).toBe(true);
  }, 600_000);
}

test('seed: the stale answer that keeps a refused text is refused at the sequence that shows it', async () => {
  const [from, to] = WALKED['a stale answer that keeps a refused text'];
  const w = await world(loader(seeded(from, to)));
  await w.run(['other', 'valid', 'invalid', 'stale']);
  expect(w.w.differs.why).toInclude('the panel holds');
  await expect(w.run(['valid', 'describe'])).rejects.toThrow('whose value #11643344 its author was never shown');
});

test('a focused control keeps its typed text through a description that holds its value, and shows a changed one', async () => {
  const w = await world(loader(PANEL));
  await w.run(['focus', 'invalid', 'describe']);
  expect([w.display()[0], w.note()]).toEqual(['300', 'red 300 is not a byte: a channel of an srgb8 colour holds a whole number from 0 to 255; fix: write one']);
  const sent = await world(loader(PANEL));
  await sent.run(['valid', 'focus', 'accept', 'describe']);
  expect([sent.display()[0], sent.w.differs]).toEqual(['20', null]);
  const changed = await world(loader(PANEL));
  await changed.run(['focus', 'invalid', 'other', 'describe']);
  expect(changed.display()[0]).toBe('17');
});

test('a number box typed with no number while another change waits sends nothing of what it held', async () => {
  const w = await world(loader(PANEL));
  await w.run(['valid', 'four', 'four-e', 'accept']);
  expect([w.w.open, w.w.sends, w.w.differs]).toEqual([null, 1, null]);
});

test('seed: invariant (b) refuses the seven events alone, past the (a) fault before it', async () => {
  const [from, to] = WALKED['a stale answer that keeps a refused text'];
  const w = await world(loader(seeded(from, to)), { collect: true });
  await w.run(['other', 'valid', 'invalid', 'stale', 'valid', 'describe', 'accept']);
  expect(w.w.faults.map(f => [f.step, f.invariant])).toEqual([[6, '(a)'], [7, '(b)']]);
  expect(w.w.faults[1].why).toBe("#18223344 overwrote another caller's #11643344 before the panel showed it");
});

async function changedSchema(source) {
  for (const draft of ['invalid', 'valid']) {
    const w = await world(loader(source));
    await w.run(['focus', draft, 'schema']);
    expect(w.w.differs).toBeNull();
  }
}

test('a schema change elsewhere retains the focused draft, refusal and seen revision', async () => {
  await changedSchema(PANEL);
});

test('seed: rebuilding unchanged controls loses the focused draft and is refused', async () => {
  await expect(changedSchema(seeded('if (!e || signature(e.f) !== signature(f))', 'if (true)'))).rejects.toThrow();
});
