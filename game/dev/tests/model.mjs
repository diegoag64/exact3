// A plain reference: two texts, with edits merged by the values in this fixture.
// It shares no session or rewrite code. Every operation is followed by comparison.
export const LIGHT = (process.env.TUNE_LOOK_BLOCKS ? 'looks' : 'table') + ' of Light\n  clear { sun: 3, colour: [1, 1, 1], fog: 0, near: {}, far: {}, steps: [1, 2], mode: Soft }\n';
export const OTHER = 'table of Other\n  clear { value: 4 }\n';
export const fields = ['Light/clear/sun', 'Light/clear/colour/0', 'Light/clear/colour/1', 'Light/clear/colour/2', 'Other/clear/value'];
export const fileOf = path => path.startsWith('Other/') ? 'other.scene' : 'light.scene';
// An aggregate list difference and its element differences name the same values.
export function leaves(changes) {
  return changes.flatMap(change => {
    if (!change.path.endsWith('/colour')) return [change];
    const before = JSON.parse(change.was), after = JSON.parse(change.is);
    return after.flatMap((value, index) => before[index] === value ? [] : [{
      path: `${change.path}/${index}`, was: String(before[index]), is: String(value),
    }]);
  });
}
export function read(text, path) {
  const name = path.split('/')[2];
  const raw = text.match(new RegExp(`${name}: (\\[[^\\]]*\\]|[^,}\\s]+)`))?.[1];
  return path.split('/').length === 4 ? raw?.slice(1, -1).split(',').map(s => s.trim())[Number(path.split('/')[3])] : raw;
}
export function put(text, path, value) {
  const name = path.split('/')[2];
  if (path.split('/').length === 4) {
    const list = read(text, path.split('/').slice(0, 3).join('/')).slice(1, -1).split(',').map(s => s.trim());
    list[Number(path.split('/')[3])] = value;
    value = `[${list.join(', ')}]`;
  }
  return text.replace(new RegExp(`(${name}: )(\\[[^\\]]*\\]|[^,}\\s]+)`), (_, start) => start + value);
}
const equal = (a, b) => a === b || a !== undefined && b !== undefined && Number(a) === Number(b);
export class Model {
  constructor(files = { 'light.scene': LIGHT, 'other.scene': OTHER }) {
    this.base = { ...files };
    this.text = { ...files };
    this.disk = { ...files };
    this.conflicts = [];
    this.integer = false;
    this.heldInteger = false;
    this.blocked = false;
  }
  valid(texts, integer = this.heldInteger) {
    return Object.entries(texts).every(([file, text]) => !text.includes('\ufffd') && fields.filter(p => fileOf(p) === file).every(p => {
      const n = Number(read(text, p));
      return Number.isFinite(n) && (!integer || p !== fields[0] || n >= 0 && Number.isInteger(n));
    }));
  }
  changed() {
    return fields.flatMap(path => {
      const file = fileOf(path), was = read(this.base[file], path), is = read(this.text[file], path);
      return equal(was, is) ? [] : [{ path, was, is }];
    });
  }
  refresh() {
    const unsigned = value => Number.isInteger(Number(value)) && Number(value) >= 0;
    const blockedPath = this.changed().some(c => c.path === fields[0] && (!unsigned(c.was) || !unsigned(c.is)));
    this.blocked = this.integer !== this.heldInteger && (!this.valid(this.disk, this.integer) || blockedPath);
    if (this.blocked) return false;
    if (!this.valid(this.disk, this.integer)) return false;
    this.heldInteger = this.integer;
    for (const file of Object.keys(this.disk)) {
      if (this.disk[file] === this.base[file]) continue;
      let merged = this.disk[file];
      for (const path of fields.filter(p => fileOf(p) === file)) {
        const a = read(this.base[file], path), b = read(this.text[file], path), c = read(this.disk[file], path);
        if (equal(a, b)) continue;
        if (equal(c, b)) this.conflicts = this.conflicts.filter(c => c.path !== path);
        if (!equal(c, a) && !equal(c, b)) {
          this.conflicts = this.conflicts.filter(c => c.path !== path);
          this.conflicts.push({ path, file, saved: a, theirs: c, ours: b });
        }
        if (!equal(c, b)) merged = put(merged, path, b);
      }
      this.base[file] = this.disk[file];
      this.text[file] = merged;
    }
    return true;
  }
  set(path, value) {
    if (!this.refresh()) return;
    const file = fileOf(path), next = { ...this.text, [file]: put(this.text[file], path, value) };
    if (!this.valid(next)) return;
    this.text = next;
    this.conflicts = this.conflicts.filter(c => c.path !== path && !c.path.startsWith(`${path}/`));
  }
  revert() {
    if (!this.refresh() && !this.blocked) return;
    this.text = { ...this.base };
    this.conflicts = [];
    this.refresh();
  }
  save(interrupted = false) {
    if (!this.refresh() || this.conflicts.length || !this.valid(this.text) || interrupted) return;
    this.disk = { ...this.text };
    this.base = { ...this.text };
  }
}
