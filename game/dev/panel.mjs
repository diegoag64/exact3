// The tuning panel (LLP 1183.012 V4 to V7): a page built from the serving build's `describe`
// alone, one control a field by its shape and hints. It knows no game's names. One request is
// in flight at a time; a control moved while one is sends its latest value when the answer has
// come, and an answer older than what the panel holds is dropped. Each change carries the revision
// at which its control last showed the session's value. A request unanswered after WAIT ms means
// the serving build has gone: the panel says so, shows the values last answered and sends nothing more.

/** How long a request waits for its answer, and after how long the panel says it is waiting. */
const WAIT = 3000;
const SLOW = 300;
const token = location.hash.slice(1);
const NUMBER = /^[iuf](?:8|16|32|64)$/;
/** Why a value is not changed here, by the reason the session refuses it with (V7). */
const WHY = {
  'left-out': 'left-out: a field of a record left out of the text is written in the text, not here',
  grows: 'grows: a list that grows is written in the text, not here',
  variant: 'variant: a variant with fields is rewritten whole in the text, not here',
  value: 'value: this is not one value alone, so it is changed in the text, not here',
  spelled: 'spelled: this number is written in a way the panel does not show, so it is changed in the text, not here',
};
/** What blocks every change while the session's `broken` is held, by its kind. */
const BLOCKED = {
  paths: n => `The new description is refused: ${n === 1 ? 'an unsaved change' : `${n} unsaved changes`} cannot be kept under it. Put ${n === 1 ? 'it' : 'them'} back to adopt it; nothing is set or saved until then.`,
  disk: 'The look text on disk needs repair: nothing is set or saved until it checks. Fix it in the file; the panel follows.',
  other: 'Nothing is set or saved until this is repaired:',
};

let revision = -1, busy = null, gone = false, built = '', broken = null, saving = false;
let conflicts = new Map();
const queue = [], pending = new Map(), fields = new Map();
const $ = id => document.getElementById(id);

/** An element with properties `props` and attributes `attrs`, holding `kids`. */
function el(tag, props = {}, attrs = {}, ...kids) {
  const e = Object.assign(document.createElement(tag), props);
  for (const [name, value] of Object.entries(attrs)) e.setAttribute(name, value);
  e.append(...kids.filter(k => k !== null && k !== undefined && k !== false));
  return e;
}

/** A field's structural shape with any transparent wrapper (a positional record of one field) taken off. */
const bare = s => (s.kind === 'record' && s.form === 'positional' && s.fields.length === 1 ? bare(s.fields[0].shape) : s);

/** A fixed list of numbers' length and item kind, or null. */
function listOf(f) {
  const s = bare(f.shape);
  return s.kind === 'array' && NUMBER.test(bare(s.item).kind) ? { n: s.length, item: bare(s.item).kind } : null;
}

/** The shape of control a field takes (V5), `record` for one shown by its fields, or `spelled` for a
 * number no control here shows as written. A choice offers the variants that carry no fields. */
function shapeOf(f) {
  const h = f.hints, s = bare(f.shape), list = listOf(f), shows = (shape, ok) => (f.value === null || ok() ? shape : 'spelled');
  if (f.outside) return 'left-out';
  if (list && (list.n === 3 || list.n === 4) && (f.unit === 'srgb8' || h.kind === 'colour')) return shows('colour', () => channels(f, f.value));
  if (NUMBER.test(s.kind)) return shows(h.extent ? 'slider' : 'number', () => split(f.value, f.unit).n !== '');
  if (s.kind === 'bool') return 'switch';
  if (s.kind === 'enum') return f.value === null || choices(s).includes(f.value) ? 'choice' : 'variant';
  if (list) return shows('list', () => !items(f.value).map(plain).includes(null));
  if (s.kind === 'record' && f.fields.length) return 'record';
  return s.kind === 'sequence' ? 'grows' : 'value';
}

/** The variants of an enum's shape that carry no fields. */
const choices = s => s.variants.filter(v => v.shape.kind === 'record' && v.shape.form === 'unit').map(v => v.name);

/** A number the checker reads, as a number box takes it (`0x10`: `16`, `1_000`: `1000`), or null.
 * A hex or binary integer is converted exactly, through no float. */
function plain(text) {
  const at = /^(-?)(?:0x([\da-f_]+)|0b([01_]+)|([\d_]+(?:\.[\d_]+)?(?:e[-+]?[\d_]+)?))$/i.exec(text);
  if (!at) return null;
  const [, sign, hex, binary, decimal] = at, digits = (hex ?? binary ?? decimal).replace(/_/g, '');
  return `${sign}${decimal === undefined ? BigInt(`0${hex ? 'x' : 'b'}${digits}`).toString() : digits}`;
}

/** A number's text split into the number a box shows and a duration's unit after it (`0.5s`: `0.5`, `s`). */
function split(text, unit) {
  const ticks = unit === 'ticks', at = ticks ? /^(.*?)(ms|t|s)$/.exec(text ?? '') : null;
  return { n: plain(at ? at[1] : (text ?? '')) ?? '', suffix: at ? at[2] : ticks ? 's' : '' };
}

/** The items of a list's text, as written. */
const items = text => (text ?? '').replace(/^\[|\]$/g, '').split(',').map(s => s.trim()).filter(Boolean);

/** A colour's channels as its boxes show them, alpha among them, or null where its text is no colour
 * of that many channels. A four-channel `srgb8` written `#rrggbb` has alpha 255, as the checker reads it. */
function channels(f, value) {
  const { n } = listOf(f);
  if (f.unit !== 'srgb8') {
    const parts = items(value).map(plain);
    return parts.length === n && !parts.includes(null) ? parts : null;
  }
  const hex = /^#((?:[\da-f]{2}){3,4})$/i.exec(value ?? '')?.[1];
  if (!hex || hex.length > 2 * n) return null;
  return Array.from({ length: n }, (_, i) => String(2 * i < hex.length ? parseInt(hex.slice(2 * i, 2 * i + 2), 16) : 255));
}

/** The field's unit as its label says it: its unit, or an angle's kind. */
const unitOf = f => f.unit || (f.hints.kind === 'angle' ? 'angle' : '');

/** A control's accessible name: the field's name and unit, the part of it, its group, its row. */
function nameOf(f, part = '') {
  const unit = unitOf(f);
  return `${f.name}${unit ? ` (${unit})` : ''}${part ? ` ${part}` : ''}${f.hints.group ? `, ${f.hints.group}` : ''}, ${f.row} ${f.key}`;
}

/** The id of a field's first control; its others add `-1`, `-2`, … */
const idOf = path => `f-${path.replace(/[^\w-]/g, c => `_${c.charCodeAt(0).toString(16)}_`)}`;

/** A number field, and a slider beside it when the field has an extent. */
function numberControl(f, send, refuse) {
  const h = f.hints, kind = bare(f.shape).kind, int = /^[iu]/.test(kind), id = idOf(f.path);
  const step = h.step ?? (h.extent ? (h.extent[1] - h.extent[0]) / 100 : int ? 1 : 'any');
  const box = el('input', { type: 'number', step: h.step ?? (int ? 1 : 'any'), id, className: /64$/.test(kind) ? 'wide' : '' }, { 'aria-label': nameOf(f) });
  const range = h.extent && el('input', { type: 'range', min: h.extent[0], max: h.extent[1], step, id: `${id}-1` }, { 'aria-label': nameOf(f, 'slider') });
  const unit = el('span', { className: 'unit' });
  let suffix = '';
  const moved = from => {
    if (from.value === '' || from.validity.badInput) return refuse(unreadable(f.name, from));
    if (range) (from === range ? box : range).value = from.value;
    send(`${from.value}${suffix}`);
  };
  box.addEventListener('input', () => moved(box));
  range?.addEventListener('input', () => moved(range));
  const show = text => {
    const s = split(text, f.unit);
    suffix = s.suffix;
    unit.textContent = suffix;
    box.value = s.n;
    box.placeholder = text === null ? 'left out' : '';
    if (range) range.value = s.n;
  };
  return { parts: [range, box, unit].filter(Boolean), show };
}

/** The byte a channel's text holds by its value (`17`, `17.0`, `1.7e1`: 17), or null where that value is
 * no whole number from 0 to 255. Decided on the digits, so no float rounds a fraction to a whole. */
function byteOf(text) {
  const at = /^(-?)(\d*)(?:\.(\d*))?(?:e([-+]?\d+))?$/i.exec(text);
  if (!at || !(at[2] || at[3])) return null;
  const [, sign, whole, part = '', exp = '0'] = at, digits = `${whole}${part}`.replace(/^0+/, ''), kept = digits.replace(/0+$/, '');
  const shift = Number(exp) - part.length + digits.length - kept.length;
  if (kept === '') return 0;
  const n = sign || shift < 0 || shift > 2 || kept.length > 3 ? null : Number(kept) * 10 ** shift;
  return n !== null && n <= 255 ? n : null;
}

/** Why a number box sends nothing: it holds no number, or nothing. */
const unreadable = (what, box) => `${what} ${box.validity.badInput ? 'is not a number' : 'is empty'}: nothing is sent; fix: write a number`;

const hex2 = n => Math.max(0, Math.min(255, Math.round(n))).toString(16).padStart(2, '0');
const CHANNELS = ['red', 'green', 'blue', 'alpha'];

/** A colour well and a number a channel, alpha among them: bytes sent as `#rrggbb` or `#rrggbbaa` for an
 * `srgb8` field, fractions sent as a list for a colour kind. A channel that holds no such number is
 * refused at the control, and nothing is sent: what is sent is what the boxes show. */
function colourControl(f, send, refuse) {
  const eight = f.unit === 'srgb8', id = idOf(f.path), { n } = listOf(f);
  const well = el('input', { type: 'color', id }, { 'aria-label': nameOf(f, 'colour well') });
  const boxes = CHANNELS.slice(0, n).map((c, i) =>
    el('input', { type: 'number', step: eight ? 1 : (f.hints.step ?? 0.01), ...(eight ? { min: 0, max: 255 } : {}), id: `${id}-${i + 1}` }, { 'aria-label': nameOf(f, c) }),
  );
  const paint = () => (well.value = `#${boxes.slice(0, 3).map(b => hex2(Number(b.value) * (eight ? 1 : 255))).join('')}`);
  const fault = () => {
    const at = boxes.findIndex(b => b.value === '' || b.validity.badInput || (eight && byteOf(b.value) === null));
    if (at < 0) return '';
    const [b, c] = [boxes[at], CHANNELS[at]];
    if (b.validity.badInput) return `${c} is not a number; fix: write a number`;
    if (b.value === '') return `${c} is empty: a colour is sent with every channel; fix: write ${c}`;
    return `${c} ${b.value} is not a byte: a channel of an srgb8 colour holds a whole number from 0 to 255; fix: write one`;
  };
  const changed = () => {
    const why = fault();
    if (why) return refuse(why);
    paint();
    send(eight ? `#${boxes.map(b => hex2(byteOf(b.value))).join('')}` : `[${boxes.map(b => b.value).join(', ')}]`);
  };
  well.addEventListener('input', () => {
    const rgb = [1, 3, 5].map(i => parseInt(well.value.slice(i, i + 2), 16));
    rgb.forEach((v, i) => (boxes[i].value = eight ? v : String(Math.round((v / 255) * 1000) / 1000)));
    if (n === 4 && boxes[3].value === '') boxes[3].value = eight ? '255' : '1';
    changed();
  });
  for (const b of boxes) b.addEventListener('input', changed);
  const show = value => {
    const parts = channels(f, value) ?? [];
    boxes.forEach((b, i) => Object.assign(b, { value: parts[i] ?? '', placeholder: value === null ? 'left out' : '' }));
    if (parts.length) paint();
    else well.value = '#000000';
  };
  return { parts: [well, ...boxes], show };
}

/** A fixed list of numbers, on one line; a box that holds no number is refused there, and nothing is sent. */
function listControl(f, send, refuse) {
  const { item, n } = listOf(f), id = idOf(f.path);
  const boxes = Array.from({ length: n }, (_, i) =>
    el('input', { type: 'number', step: f.hints.step ?? (/^[iu]/.test(item) ? 1 : 'any'), id: i ? `${id}-${i}` : id }, { 'aria-label': nameOf(f, `item ${i + 1}`) }),
  );
  for (const b of boxes) {
    b.addEventListener('input', () => {
      const at = boxes.findIndex(x => x.value === '' || x.validity.badInput);
      if (at >= 0) return refuse(unreadable(`item ${at + 1}`, boxes[at]));
      send(`[${boxes.map(x => x.value).join(', ')}]`);
    });
  }
  const show = value => {
    const parts = items(value).map(plain);
    boxes.forEach((b, i) => Object.assign(b, { value: parts[i] ?? '', placeholder: value === null ? 'left out' : '' }));
  };
  return { parts: boxes, show };
}

/** A switch for a boolean. */
function switchControl(f, send) {
  const box = el('input', { type: 'checkbox', id: idOf(f.path) }, { role: 'switch', 'aria-label': nameOf(f) });
  box.addEventListener('change', () => send(box.checked ? 'true' : 'false'));
  return { parts: [box], show: value => Object.assign(box, { checked: value === 'true', indeterminate: value === null }) };
}

/** A choice among a variant's names. */
function choiceControl(f, send) {
  const options = [el('option', { value: '', textContent: 'left out', disabled: true }), ...choices(bare(f.shape)).map(v => el('option', { value: v, textContent: v }))];
  const box = el('select', { id: idOf(f.path) }, { 'aria-label': nameOf(f) }, ...options);
  box.addEventListener('change', () => send(box.value));
  return { parts: [box], show: value => (box.value = value ?? '') };
}

/** A value shown with its text and why it is not changed here. */
function textControl(f, why) {
  const text = el('span', { className: 'text', id: idOf(f.path) });
  const reason = el('p', { className: 'why', id: `${idOf(f.path)}-why`, textContent: WHY[why] });
  return { parts: [text], why: reason, show: value => (text.textContent = value ?? 'left out') };
}

const CONTROLS = { slider: numberControl, number: numberControl, colour: colourControl, list: listControl, switch: switchControl, choice: choiceControl };

let commandShape = '';
const commands = new Map();
function commandDefault(f) {
  if (f.value !== null) return f.value;
  const s = bare(f.shape), list = listOf(f);
  if (NUMBER.test(s.kind)) return String(f.hints.extent?.[0] ?? 0);
  if (s.kind === 'bool') return 'false';
  if (s.kind === 'enum') return choices(s)[0] ?? null;
  if (list) return f.unit === 'srgb8' ? '#000000' + (list.n === 4 ? 'ff' : '') : `[${Array(list.n).fill('0').join(', ')}]`;
  return null;
}
/** Command drafts belong to their buttons, never to a look value or its revision. */
function buildCommands(list) {
  const shape = JSON.stringify(list);
  if (commandShape === shape) return;
  commandShape = shape;
  commands.clear();
  const sections = list.map(command => {
    const note = el('p', { className: 'note' }, { 'aria-live': 'polite' });
    const button = el('button', { type: 'button', textContent: command.name });
    const entry = { note, button, busy: false, fields: [] };
    commands.set(command.path, entry);
    const controls = command.fields.map(field => {
      const f = { ...field, path: `command/${command.path}/${field.name}`, row: command.name, key: 'command', hints: { extent: null, step: null, group: null, kind: null, ...field.hints } };
      f.value = commandDefault(f);
      const draft = { name: f.name, value: f.value, refused: f.value === null };
      entry.fields.push(draft);
      const changed = value => { draft.value = value; draft.refused = false; note.textContent = ''; };
      const refused = why => { draft.refused = true; note.textContent = why; };
      const kind = shapeOf(f), control = CONTROLS[kind]?.(f, changed, refused) ?? textControl(f, kind);
      control.show(f.value);
      return el('div', { className: 'field' }, {}, el('label', { textContent: f.name, htmlFor: idOf(f.path) }), ...control.parts, control.why);
    });
    button.addEventListener('click', () => {
      if (entry.busy || gone || broken) return;
      if (entry.fields.some(f => f.refused)) { note.textContent ||= 'complete every command field before pressing'; return; }
      const values = entry.fields.map(f => f.value);
      const value = command.form === 'named' ? `{ ${entry.fields.map(f => `${f.name}: ${f.value}`).join(', ')} }`
        : command.form === 'unit' ? '{}' : values.length === 1 ? values[0] : `(${values.join(', ')})`;
      entry.busy = button.disabled = true;
      note.textContent = 'Waiting for admission…';
      enqueue({ op: 'command', body: { path: command.path, value }, command: entry });
    });
    return el('section', {}, { 'aria-label': command.name }, el('h2', { textContent: command.name }), ...controls, button, note);
  });
  $('commands')?.replaceChildren(...sections);
}

/** A field's line: its label, its control, its note, its mark and its conflict, one group named by its
 * label and described by its reason, note and mark; `seen` is the revision its control last showed. */
function fieldOf(f, seen) {
  const shape = shapeOf(f), e = { f, value: f.value, saved: f.saved, written: f.written, seen }, id = idOf(f.path);
  const control = CONTROLS[shape] ? CONTROLS[shape](f, text => moved(e, text), why => refused(e, why)) : textControl(f, shape);
  const unit = unitOf(f);
  const label = el(control.why ? 'span' : 'label', { className: 'name', id: `${id}-name`, textContent: f.name, ...(control.why ? {} : { htmlFor: id }) });
  if (unit) label.append(' ', el('span', { className: 'unit', textContent: `(${unit})` }));
  const note = el('p', { className: 'note', id: `${id}-note` }, { 'aria-live': 'polite' });
  for (const part of control.parts) if (part.tagName !== 'SPAN') part.setAttribute('aria-describedby', `${id}-left ${id}-note ${id}-was`);
  Object.assign(e, { control, note, left: el('span', { className: 'left', id: `${id}-left` }), was: el('div', { className: 'was' }) });
  e.conflict = el('div', { className: 'conflict' }, { role: 'group', 'aria-label': `Conflict at ${nameOf(f)}` });
  const described = [control.why && `${id}-why`, `${id}-left`, `${id}-note`, `${id}-was`].filter(Boolean).join(' ');
  const group = { role: 'group', 'aria-labelledby': label.id, 'aria-describedby': described };
  e.root = el('div', { className: 'field' }, group, label, el('div', { className: 'control' }, {}, ...control.parts, e.left), control.why, note, e.was, e.conflict);
  control.show(pending.get(f.path) ?? f.value);
  fields.set(f.path, e);
  return e.root;
}

const signature = ({ value, saved, written, fields, ...f }) => JSON.stringify([f, shapeOf({ ...f, value, fields: [] })]);

/** Rebuilds sections while retaining each unchanged control and its author's draft. */
function build(types) {
  const focused = document.activeElement?.id, before = new Map(fields);
  fields.clear();
  const keep = f => {
    const e = before.get(f.path);
    if (!e || signature(e.f) !== signature(f)) return fieldOf(f, e?.seen ?? -1);
    fields.set(f.path, e);
    return e.root;
  };
  const sections = Object.entries(types).map(([type, rows]) =>
    el('section', {}, { 'aria-labelledby': `t-${type}` }, el('h2', { id: `t-${type}`, textContent: type }),
      ...rows.map(row => {
        const groups = new Map([[null, []]]);
        for (const f of row.fields) (groups.get(f.hints.group) ?? groups.set(f.hints.group, []).get(f.hints.group)).push(f);
        const parts = [...groups].filter(([, list]) => list.length).map(([group, list]) =>
          group === null ? el('div', {}, {}, ...list.map(keep)) : el('fieldset', {}, {}, el('legend', { textContent: group }), ...list.map(keep)),
        );
        const heading = el('h3', { id: `r-${type}-${row.key}`, textContent: `${type} ${row.key}` });
        return el('section', { className: 'row' }, { 'aria-labelledby': heading.id }, heading, ...parts);
      }),
    ),
  );
  $('types').replaceChildren(...sections);
  if (focused) $(focused)?.focus();
}

/** Says `text` in the status line; `bad` marks it a refusal or a fault. */
function say(text, bad = false) {
  $('status').textContent = text;
  $('status').className = bad ? 'bad' : '';
}

/** A field's note: a refusal's sentence, or what changed elsewhere. */
function noteAt(e, text, bad = false) {
  e.note.textContent = text;
  e.note.className = bad ? 'note bad' : 'note';
  for (const part of e.control.parts) if (part.tagName === 'INPUT' || part.tagName === 'SELECT') part.setAttribute('aria-invalid', String(bad));
}

/** The pending paths a refused description names as blocking it, and whether a put back can be asked. */
const blocking = () => (broken?.refused === 'description' ? (broken.paths ?? []) : []);
const revertable = () => broken === null || broken.refused === 'description';
const within = (path, of) => path === of || path.startsWith(`${of}/`);

/** Marks a field whose value differs from the saved text with what it was, whether it blocks a refused
 * description, and a press that puts it back where one can; shows its conflict and whether it is left out. */
function mark(e) {
  const { f } = e, changed = e.value !== e.saved, c = conflicts.get(f.path), blocks = blocking().some(p => within(p, f.path));
  e.root.classList.toggle('changed', changed);
  e.root.classList.toggle('blocking', blocks);
  e.left.textContent = e.written === null ? 'left out: the default' : '';
  const back = el('button', { type: 'button', textContent: 'Put back' }, { 'aria-label': `Put back ${nameOf(f)} to ${e.saved ?? 'left out'}` });
  back.addEventListener('click', () => enqueue({ op: 'revert', body: { path: f.path, revision: e.seen } }));
  const was = `was ${e.saved ?? 'left out'}${blocks ? '; it blocks the new description' : ''}`;
  e.was.replaceChildren(...(changed && !c ? [el('span', { id: `${idOf(f.path)}-was`, textContent: was }), ...(revertable() ? [back] : [])] : []));
  if (!c) return e.conflict.replaceChildren();
  const theirs = c.theirs ?? 'nothing it can read';
  const keep = el('button', { type: 'button', textContent: `Keep yours (${c.ours})`, disabled: broken !== null }, { 'aria-label': `Keep yours, ${c.ours}, at ${nameOf(f)}` });
  const take = el('button', { type: 'button', textContent: `Take the file's (${theirs})`, disabled: !revertable() }, { 'aria-label': `Take the file's, ${theirs}, at ${nameOf(f)}` });
  keep.addEventListener('click', () => enqueue({ op: 'set', path: f.path, value: c.ours, revision: e.seen }));
  take.addEventListener('click', () => enqueue({ op: 'revert', body: { path: f.path, revision: e.seen } }));
  e.conflict.replaceChildren(el('span', { textContent: `Changed on disk too: the file holds ${theirs}; yours is ${c.ours}.` }), keep, take);
}

/** The count of changes, and Save, which is disabled while a conflict is open or the files do not check
 * (law 9), and from its press until its answer and the description after it. */
function count() {
  const n = [...fields.values()].filter(e => e.value !== e.saved).length, open = conflicts.size;
  $('count').textContent = `${n ? `${n} unsaved change${n === 1 ? '' : 's'}` : 'No changes'}${open ? `, ${open} conflict${open === 1 ? '' : 's'} to settle` : ''}`;
  $('save').disabled = gone || broken !== null || open > 0 || n === 0 || saving !== false;
  const disk = broken && !blocking().length ? 'the look text on disk is repaired' : 'what blocks the new description is put back';
  $('unsaveable').textContent = broken ? `Save waits until ${disk}` : open ? 'Save waits until each conflict is settled' : '';
}

/** Holds what the session's answer says blocks every change: said once at the top, in the session's
 * words, with a put back for each blocking path no control shows and one for all of them; every
 * control is disabled while it holds, since a set is refused. */
function hold(next) {
  broken = next ?? null;
  const paths = blocking(), kind = broken?.refused, seen = revision;
  const lead = paths.length ? BLOCKED.paths(paths.length) : ['description', 'refused', 'utf8'].includes(kind) ? BLOCKED.disk : BLOCKED.other;
  const back = (text, label, ps) => {
    const b = el('button', { type: 'button', textContent: text }, { 'aria-label': label });
    b.addEventListener('click', () => ps.forEach(path => enqueue({ op: 'revert', body: { path, revision: seen } })));
    return b;
  };
  const loose = paths.filter(p => ![...fields.keys()].some(at => within(p, at))).map(p => back(`Put back ${p}`, `Put back ${p}`, [p]));
  for (const held of broken?.unplaced ?? []) loose.push(back(`Put back ${held.identity.join(' / ')}`, `Put back ${held.identity.join(' / ')}`, [held.token]));
  const all = paths.length ? [back('Put back all that block it', 'Put back all that block the new description', paths)] : [];
  const text = broken ? [lead, broken.message, ...(broken.diagnostics ?? []).map(d => d.text)].join('\n') : '';
  $('broken').replaceChildren(...(broken ? [el('p', { textContent: text }), ...loose, ...all] : []));
  for (const e of fields.values()) {
    for (const part of e.control.parts) if (part.tagName === 'INPUT' || part.tagName === 'SELECT') part.disabled = broken !== null;
    mark(e);
  }
  count();
}

/** Shows what `describe` answered, rebuilding the controls only where the fields changed (law 12). */
function render(answer) {
  buildCommands(answer.commands ?? []);
  const types = {}, prior = new Map([...fields].map(([path, e]) => [path, e.value]));
  // A record is shown by its fields, each a line named `record.field`; those of a record left out are not changed here.
  const flat = (f, row, key, parent = '', outside = false) => {
    const g = { ...f, name: `${parent}${f.name}`, hints: { extent: null, step: null, group: null, kind: null, ...f.hints }, row, key, outside };
    return shapeOf({ ...g, outside: false }) === 'record' ? f.fields.flatMap(c => flat(c, row, key, `${g.name}.`, outside || f.written === null)) : [g];
  };
  for (const [type, rows] of Object.entries(answer.types ?? {})) types[type] = rows.map(r => ({ ...r, fields: r.fields.flatMap(f => flat(f, type, r.key)) }));
  const all = Object.values(types).flat().flatMap(r => r.fields);
  const shape = JSON.stringify(all.map(signature));
  if (shape !== built) build(types);
  built = shape;
  conflicts = new Map((answer.conflicts ?? []).map(c => [c.path, c]));
  for (const f of all) {
    const e = fields.get(f.path);
    Object.assign(e, { value: f.value, saved: f.saved, written: f.written });
    // A focused control keeps what its author is typing, and the revision they saw, while its value is unchanged.
    const typing = e.control.parts.includes(document.activeElement) && prior.get(f.path) === f.value;
    if (!pending.has(f.path) && !typing) shown(e, answer.revision);
  }
  if (saving === 'answered') saving = false;
  hold(answer.broken);
  if (/^(Asking|Waiting)/.test($('status').textContent)) say(`${all.length} values in ${Object.values(types).flat().length} rows of ${Object.keys(types).length} types`);
}

/** Shows the session's value at `e`'s control and records `seen` as the revision its author saw: a text
 * refused there is set aside, since it survives only an answer that accepts an earlier change. */
function shown(e, seen) {
  e.control.show(e.value);
  if (e.refused) noteAt(e, '');
  Object.assign(e, { refused: false, seen });
}

/** The checker's sentence for a refused value, at its field where it names one. */
function sentence(answer, f) {
  const ds = answer.diagnostics ?? [], d = ds.find(d => d.at?.endsWith(`> ${f.key} > ${f.row}.${f.name}`)) ?? ds[0];
  const fix = d?.text?.split('\n').find(line => line.trim().startsWith('fix'))?.trim().replace(/^fix\s+/, 'fix: ');
  return d ? `${d.message}${fix ? `; ${fix}` : ''}` : answer.message;
}

/** Takes the answer to `item`, sent as `body`: an answer older than what the panel holds is dropped (law 7). */
function receive(item, body, answer) {
  if (answer.refused === 'caller') return stop(answer.message);
  if (item.op === 'command') {
    item.command.busy = item.command.button.disabled = false;
    item.command.note.textContent = answer.ok ? `Admitted at tick ${answer.tick}` : answer.message;
    return;
  }
  if (!(answer.revision >= revision)) return;
  // Only an acknowledgement of this queue's preceding edit advances a waiting request.
  if (answer.ok && ['set', 'revert'].includes(item.op)) {
    for (const next of queue) {
      const waiting = next.body ?? next;
      if (['set', 'revert'].includes(next.op) && waiting.path === body.path && waiting.revision === body.revision) waiting.revision = answer.revision;
    }
  }
  const jumped = answer.revision > revision + (item.op === 'set' && answer.ok ? 1 : 0);
  if (item.op === 'revert' && answer.ok && answer.revision === revision + 1) {
    for (const e of (answer.reverted ?? []).map(p => fields.get(p)).filter(Boolean)) {
      e.value = e.saved;
      if (pending.has(e.f.path)) e.seen = answer.revision;
      else shown(e, answer.revision);
    }
  }
  revision = answer.revision;
  if (item.op === 'describe') return render(answer);
  const blocked = answer.broken !== undefined || broken !== null;
  if (item.op === 'set') {
    // The session names the path canonically.
    const e = fields.get(answer.path) ?? fields.get(body.path), path = e?.f.path;
    if (!e) return;
    if (answer.ok) {
      Object.assign(e, { value: body.value, written: body.value, seen: answer.revision });
      conflicts.delete(path);
      if (!e.refused) noteAt(e, '');
    } else if (answer.refused === 'stale') {
      e.value = answer.value;
      pending.delete(path);
      queue.splice(0, queue.length, ...queue.filter(q => !(q.op === 'set' && q.path === path)));
      shown(e, answer.revision);
      noteAt(e, answer.message);
    } else {
      if (!pending.has(path)) shown(e, e.seen);
      if (!answer.broken) noteAt(e, sentence(answer, e.f), true);
    }
    hold(answer.broken);
    if (jumped || answer.refused === 'stale' || blocked) enqueue({ op: 'describe' });
    return;
  }
  hold(answer.broken);
  if (answer.ok) say(item.op === 'save' ? `Saved ${answer.saved?.length ? answer.saved.join(', ') : 'nothing: nothing was changed'}` : '');
  else if (answer.broken) say(`Not ${item.op === 'save' ? 'saved' : 'put back'}: what blocks it is said above`, true);
  else say(`${answer.message}${answer.diagnostics?.length ? `\n${answer.diagnostics.map(d => d.text).join('\n')}` : ''}`, true);
  enqueue({ op: 'describe' });
}

/** Asks the serving build; a request it does not answer within WAIT ms, or cannot take, stops the panel. */
async function ask(op, body) {
  const slow = setTimeout(() => say('Waiting for the serving build to answer…'), SLOW);
  try {
    const headers = { 'Content-Type': 'application/json', 'X-Tune-Token': token };
    const response = await fetch(`/tune/${op}`, { method: 'POST', headers, body: JSON.stringify(body), signal: AbortSignal.timeout(WAIT) });
    if ($('status').textContent.startsWith('Waiting')) say('');
    return await response.json();
  } catch (error) {
    stop(error.name === 'TimeoutError' ? `The serving build did not answer within ${WAIT / 1000} s` : 'The serving build cannot be reached');
    return null;
  } finally {
    clearTimeout(slow);
  }
}

/** Sends the next request once the one in flight has been answered: one at a time. A set whose
 * control was refused is dropped, and a save is dropped where a conflict or a broken file is shown. */
async function pump() {
  if (busy || gone || !queue.length) return;
  const item = queue.shift();
  if (item.op === 'set' && item.value === undefined && !pending.has(item.path)) return pump();
  if (item.op === 'save' && (conflicts.size || broken)) {
    saving = false;
    say(`Not saved: ${broken ? broken.message : 'a conflict is open; keep one value of each and save again'}`, true);
    count();
    return pump();
  }
  busy = item;
  const value = item.op === 'set' ? (item.value ?? pending.get(item.path)) : undefined;
  const body = item.op === 'set' ? { path: item.path, value, revision: item.revision ?? fields.get(item.path)?.seen ?? revision } : (item.body ?? {});
  if (item.op === 'set' && item.value === undefined) pending.delete(item.path);
  const answer = await ask(item.op, body);
  busy = null;
  try {
    if (answer && !gone) receive(item, body, answer);
  } finally {
    if (item.op === 'save' && !gone) {
      saving = 'answered';
      enqueue({ op: 'describe' });
    }
    pump();
  }
}

/** Queues a request; a set of a path already queued sends the latest value when its turn comes. */
function enqueue(item) {
  if (gone) return;
  if (item.op === 'set' && item.value === undefined && queue.some(q => q.op === 'set' && q.path === item.path && q.value === undefined)) return;
  if (item.op === 'describe' && queue.some(q => q.op === 'describe')) return;
  queue.push(item);
  pump();
}

/** A control moved to `text`. */
function moved(e, text) {
  if (gone) return;
  pending.set(e.f.path, text);
  e.refused = false;
  enqueue({ op: 'set', path: e.f.path });
}

/** A control holds what its field cannot take: `why` is said at it, and nothing of it is sent; an
 * answer accepting an earlier change leaves it as it is, and any other answer shows the session's value. */
function refused(e, why) {
  pending.delete(e.f.path);
  e.refused = true;
  noteAt(e, why, true);
}

/** The serving build has gone: say so, show the values it last answered and send nothing more until asked again. */
function stop(reason) {
  gone = true;
  saving = false;
  queue.length = 0;
  pending.clear();
  for (const entry of commands.values()) {
    if (!entry.busy) continue;
    entry.note.textContent = entry === busy?.command
      ? 'The command may already be queued; press again only if you want another command.'
      : 'The command was not sent; press again when the serving build answers.';
    entry.busy = entry.button.disabled = false;
  }
  for (const e of fields.values()) e.control.show(e.value);
  say(`${reason}: nothing more is sent, and the values shown are the last it answered. Start it again and open the address it prints, or ask again.`, true);
  $('again').hidden = false;
  count();
}

$('save').addEventListener('click', () => {
  saving = 'sent';
  count();
  enqueue({ op: 'save' });
});
$('again').addEventListener('click', () => {
  gone = false;
  $('again').hidden = true;
  say('Asking the serving build…');
  enqueue({ op: 'describe' });
});
window.addEventListener('focus', () => enqueue({ op: 'describe' }));
enqueue({ op: 'describe' });
