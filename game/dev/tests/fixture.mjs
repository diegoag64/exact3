// A session double the panel's browser check drives: two look types and a dozen rows holding
// every shape of LLP 1183.012 V5, with the hints `describe` gives (stated here until the
// checker's description carries them). It answers in `Session`'s shapes: each field's structural
// shape, its effective value (a default where it is left out, with no written text) and its nested
// fields by path; a revision a change; `stale` for a set older than its path's last change; a
// refusal for a number that is not one; and, once `refuse` is called, a refused description that
// refuses every set and save, names the paths that block it, and is adopted when they are put back.

const hints = (extent = null, step = null, group = null, kind = null) => ({ extent, step, group, kind });

/** The structural shape `describe` gives a type the fixture names. */
function shapeOf(type) {
  const array = /^\[(\w+); (\d+)\]$/.exec(type), seq = /^Seq<(\w+), (\d+)>$/.exec(type), option = /^Option<(\w+)>$/.exec(type);
  if (array) return { kind: 'array', length: Number(array[2]), item: shapeOf(array[1]) };
  if (seq) return { kind: 'sequence', capacity: Number(seq[2]), item: shapeOf(seq[1]) };
  if (option) return { kind: 'option', item: shapeOf(option[1]) };
  if (/^(?:bool|[iuf](?:8|16|32|64))$/.test(type)) return { kind: type };
  throw new Error(`the fixture names no shape for ${type}`);
}
const unitVariant = name => ({ name, unit: '', shape: { kind: 'record', name, form: 'unit', fields: [] } });
const enumOf = (name, variants) => ({ kind: 'enum', name, variants });
const field = (name, type, value, more = {}) => ({ name, type, unit: '', variants: [], value, written: value, shape: more.shape ?? shapeOf(type), fields: [], hints: hints(), ...more });
/** A field left out of its row: its value is its default, and it has no written text. */
const left = (name, type, value, more = {}) => ({ ...field(name, type, value, more), written: null });
/** A record of numbers, shown by its fields. */
const record = (name, type, value, members) => {
  const shape = { kind: 'record', name: type, form: 'named', fields: members.map(([n, t]) => ({ name: n, unit: '', shape: shapeOf(t) })) };
  return field(name, type, value, { shape, fields: members.map(([n, t, v]) => field(n, t, v)) });
};
const SKY = enumOf('Sky', ['Clear', 'Overcast', 'Banded'].map(unitVariant));
const MODE = enumOf('Mode', [unitVariant('Soft'), { name: 'Hard', unit: '', shape: { kind: 'record', name: 'Hard', form: 'named', fields: [{ name: 'edge', unit: '', shape: { kind: 'u8' } }] } }]);

/** The fields of a `Daylight` row: every shape the panel shows, a record shown by its fields, and three it cannot change. */
const daylight = (sun, fog, shadows, sky) => [
  field('sun', 'f32', sun, { hints: hints([0, 8], 0.1, 'sun') }),
  field('sun_at_noon', '[f32; 3]', '[1.0, 0.95, 0.9]', { hints: hints(null, 0.01, 'sun', 'colour') }),
  field('fog', 'f32', fog, { hints: hints([0, 0.05], 0.001, 'air') }),
  left('haze', 'f32', '0.0'),
  field('shadows', 'bool', shadows),
  field('sky', 'Sky', sky, { variants: ['Clear', 'Overcast', 'Banded'], shape: SKY }),
  field('tint', '[u8; 3]', '#ffaa00', { unit: 'srgb8' }),
  field('weights', '[f32; 4]', '[1, 0.5, 0.25, 0]'),
  record('near', 'Near', '{ x: 1, y: 2 }', [['x', 'f32', '1'], ['y', 'f32', '2']]),
  field('reach', 'Option<f32>', 'some(2.5)'),
  field('steps', 'Seq<u8, 4>', '[1, 2]'),
  field('mode', 'Mode', 'Hard { edge: 3 }', { variants: ['Soft', 'Hard'], shape: MODE }),
];

/** The fields of a `Framing` row: a camera's numbers, an angle and a duration in ticks. */
const framing = (height, lens) => [
  field('height', 'f32', height, { hints: hints([0, 20], 0.5, 'camera') }),
  field('distance', 'f32', '7.5', { hints: hints([0, 30], 0.5, 'camera') }),
  field('lens', 'f32', lens, { hints: hints([0.2, 2], 0.05, 'lens', 'angle') }),
  field('fade', 'u32', '2s', { unit: 'ticks' }),
];

/** Each type's rows, by key, as a file of look rows would write them. */
export const ROWS = {
  Daylight: [
    ['clear', daylight('3.4', '0.004', 'true', 'Clear')],
    ['storm', daylight('0.85', '0.014', 'false', 'Overcast')],
    ['golden', daylight('2.6', '0.006', 'true', 'Banded')],
    ['dusk', daylight('1.2', '0.01', 'true', 'Clear')],
    ['night', daylight('0.05', '0.02', 'false', 'Overcast')],
    ['mist', daylight('1.8', '0.04', 'false', 'Overcast')],
  ],
  Framing: [
    ['garden', framing('6', '0.9')],
    ['overview', framing('14', '0.7')],
    ['close', framing('3', '1.1')],
    ['wide', framing('8', '0.5')],
    ['low', framing('1.5', '1.0')],
    ['high', framing('18', '0.6')],
  ],
};

/** A row of colours of three and four channels, every spelling of a number the checker reads, a
 * defaulted list and a value that cannot be changed here. */
export const VALUES = {
  Paint: [
    ['wall', [
      field('tint', '[u8; 4]', '#11223344', { unit: 'srgb8' }),
      field('mask', '[u8; 4]', '#aabbcc', { unit: 'srgb8' }),
      left('base', '[u8; 3]', '#000000', { unit: 'srgb8' }),
      field('glow', '[f32; 4]', '[1, 0.5, 0.25, 0.75]', { hints: hints(null, 0.05, null, 'colour') }),
      field('count', 'u32', '0x10'),
      field('many', 'u32', '1_000', { hints: hints([0, 2000], 1) }),
      field('huge', 'u64', '0xffffffffffffffff'),
      field('pair', '[u32; 2]', '[1_000, 0x10]'),
      field('wait', 'u32', '1_000t', { unit: 'ticks' }),
      left('offsets', '[f32; 3]', '[0.0, 0.0, 0.0]'),
      field('reach', 'Option<f32>', 'some(1)'),
    ]],
  ],
};

const NUMBER = /^[iuf](?:8|16|32|64)$/;
const within = (path, of) => path === of || path.startsWith(`${of}/`);

export class Fixture {
  constructor(rows = ROWS) {
    this.revision = 0;
    this.touched = new Map();
    this.fields = new Map();
    this.types = {};
    this.broken = null;
    for (const [type, list] of Object.entries(rows)) {
      this.types[type] = list.map(([key, fields]) => ({ key, file: 'looks.scene', fields: fields.map(f => this.add(`${type}/${key}`, f)) }));
    }
    this.last = { part: '00', digest: '0x0' };
  }

  /** A field under `parent`, held by its path with its nested fields. */
  add(parent, f) {
    const path = `${parent}/${f.name}`, held = { ...f, path, saved: f.value, kept: f.written };
    held.fields = f.fields.map(c => this.add(path, c));
    this.fields.set(path, held);
    return held;
  }

  /** The fixture gains a field on every row of `type` (law 12). */
  gain(type, f) {
    for (const row of this.types[type]) row.fields.push(this.add(`${type}/${row.key}`, { written: f.value, fields: [], shape: shapeOf(f.type), ...f }));
  }

  /** The description is refused: `paths` block it until they are put back; with none, until `repair`. */
  refuse(paths, message, diagnostics = []) {
    this.broken = { ok: false, refused: 'description', paths, message, diagnostics };
  }

  repair() {
    this.broken = null;
    this.part();
  }

  answer(more) {
    return { revision: this.revision, ...more, ...(this.broken ? { broken: this.broken } : {}) };
  }

  part() {
    this.revision += 1;
    this.last = { part: this.revision.toString(16).padStart(2, '0'), digest: `0x${this.revision}` };
    return { part: this.last.part, digest: this.last.digest };
  }

  changes() {
    return [...this.fields.values()].filter(f => f.value !== f.saved && !f.fields.length);
  }

  async describe() {
    const copy = ({ kept, ...f }) => ({ ...f, fields: f.fields.map(copy) });
    const types = Object.fromEntries(Object.entries(this.types).map(([t, rows]) => [t, rows.map(r => ({ ...r, fields: r.fields.map(copy) }))]));
    return this.answer({ ok: true, description: '0x1', types, diagnostics: [], conflicts: [], digest: this.last.digest });
  }

  async set(path, value, revision) {
    if (this.broken) return this.answer(this.broken);
    path = typeof path === 'string' ? path.replace(/\/0+(\d)/g, '/$1') : path;
    const f = this.fields.get(path), text = String(value).trim();
    if (!f) return this.answer({ ok: false, refused: 'step', path, message: `\`${path}\` steps into a value that has no such field or item` });
    if ((this.touched.get(path) ?? 0) > revision) {
      return this.answer({ ok: false, refused: 'stale', path, value: f.value, message: `${path} changed after revision ${revision}: it is ${f.value} now; set it again if you still mean it` });
    }
    if (NUMBER.test(f.shape.kind) && !/^[-+]?(\d+\.?\d*|\.\d+)(e[-+]?\d+)?[a-z]*$/i.test(text)) {
      const message = `\`${text}\` is not a number`, [type, key] = path.split('/');
      return this.answer({ ok: false, refused: 'refused', path, message, diagnostics: [{ at: `looks of ${type} > ${key} > ${type}.${f.name}`, message, text: `${message}\n  fix  write a number` }] });
    }
    Object.assign(f, { value: text, written: text });
    const done = this.part();
    this.touched.set(path, this.revision);
    return this.answer({ ok: true, path, ...done });
  }

  async changed() {
    return this.answer({ ok: !this.broken, changed: this.changes().map(f => ({ path: f.path, was: f.saved, is: f.value })), conflicts: [] });
  }

  async revert(path) {
    const gone = this.changes().filter(f => path === undefined || within(f.path, path));
    for (const f of gone) Object.assign(f, { value: f.saved, written: f.kept });
    if (gone.length) this.part();
    const held = this.broken?.paths.filter(p => this.changes().some(f => within(p, f.path)));
    if (held?.length === 0 && this.broken.paths.length) this.broken = null;
    else if (held) this.broken = { ...this.broken, paths: held };
    return this.answer({ ok: true, reverted: gone.map(f => f.path), part: this.last.part, digest: this.last.digest });
  }

  async save() {
    if (this.broken) return this.answer(this.broken);
    const saved = this.changes();
    for (const f of saved) Object.assign(f, { saved: f.value, kept: f.written });
    return this.answer({ ok: true, saved: saved.length ? ['looks.scene'] : [], ...this.part() });
  }

  unsaved() {
    return this.changes().length;
  }
}
