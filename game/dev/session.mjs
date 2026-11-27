// A session's source is its saved bytes and current text (LLP 1183.012 V6/V7).
// A save overlays only the paths in changed on the disk text just read.
// Every other effective value, including defaults, remains the disk's value.
// Bytes outside changed value spans and their one insertion remain the disk's bytes.
// Every author edit is pending in changed, on disk at its row in whichever file holds it,
// given up by its author's revert, or reported as a conflict or refusal naming its path.
// An ok save means every path that left changed is on disk.
import * as fs from 'node:fs/promises';
import { join } from 'node:path';

const under = (path, of) => path === of || path.startsWith(`${of}/`);
const overlaps = (a, b) => under(a, b) || under(b, a);
const equal = (a, b) => a?.canonical === b?.canonical;
const index = answer => new Map((answer.values ?? []).map(v => [v.path, v]));

// Descend only when both values have the same children; a resized list is one change.
function difference(before, after) {
  const children = new Map();
  for (const p of new Set([...before.keys(), ...after.keys()])) {
    const parent = p.slice(0, p.lastIndexOf('/'));
    if (!children.has(parent)) children.set(parent, []);
    children.get(parent).push(p);
  }
  const out = [];
  function visit(path) {
    const a = before.get(path), b = after.get(path);
    if (equal(a, b)) return;
    const below = children.get(path) ?? [];
    if (below.length && below.every(p => before.has(p) && after.has(p))) below.forEach(visit);
    else out.push({ path, file: (b ?? a).file, was: a?.value ?? null, is: b?.value ?? null });
  }
  for (const p of new Set([...before.keys(), ...after.keys()])) if (p.split('/').length === 2) visit(p);
  return out;
}

function decode(bytes, file) {
  for (let i = 0; i < bytes.length;) {
    const c = bytes[i];
    const n = c < 128 ? 1 : c >= 194 && c <= 223 ? 2 : c >= 224 && c <= 239 ? 3 : c >= 240 && c <= 244 ? 4 : 0;
    const lo = c === 224 ? 160 : c === 240 ? 144 : 128;
    const hi = c === 237 ? 159 : c === 244 ? 143 : 191;
    if (!n || i + n > bytes.length
      || n > 1 && (bytes[i + 1] < lo || bytes[i + 1] > hi)
      || n > 2 && (bytes[i + 2] < 128 || bytes[i + 2] > 191)
      || n > 3 && (bytes[i + 3] < 128 || bytes[i + 3] > 191)) {
      throw new Error(`${file}: invalid UTF-8 at byte ${i}; fix: encode the file as UTF-8`);
    }
    i += n;
  }
  return bytes.toString('utf8');
}

/** Installs only a successful part newer than the one the page holds. */
export const newer = (installed, answer) => answer.ok && typeof answer.part === 'string' && answer.revision > (installed?.revision ?? -1);
/** What ending a session says of its unsaved values. */
export const ending = n => n ? `${n} unsaved change${n === 1 ? '' : 's'} discarded: nothing was written` : 'nothing unsaved';

export class Session {
  /** `io` supplies file operations; a replacement checker can retain this session's texts. */
  constructor({ checker, description, dir, io = fs }) {
    Object.assign(this, { checker, description, dir, io });
    this.disk = new Map();
    this.text = new Map();
    this.base = new Map();
    this.view = new Map();
    this.conflicts = new Map();
    this.touched = new Map();
    this.revision = 0;
    this.last = null;
    this.broken = null;
    this.queue = Promise.resolve();
  }
  async open() {
    await this.refresh();
    if (this.broken) throw new Error(this.broken.message);
    return this;
  }
  async ask(op, files, more = {}) {
    const checker = this.checker;
    try {
      return await checker.ask({ op, description: this.description, descriptionBytes: this.descriptionBytes, files: [...files], ...more });
    } catch (error) {
      if (!checker.failure || !checker.restart) throw error;
      this.checker = checker.restart();
      return { ok: false, refused: 'checker', message: `${error.message}; the checker was replaced: retry with the retained texts`, diagnostics: [] };
    }
  }
  disks() {
    return new Map([...this.disk].map(([name, { text }]) => [name, text]));
  }
  serial(step) {
    const run = this.queue.then(step);
    this.queue = run.catch(() => {});
    return run;
  }
  answer(fields) {
    return { ...fields, revision: this.revision, ...(this.broken ? { broken: this.broken } : {}) };
  }
  get changes() {
    return difference(this.base, this.view).map(({ is, ...c }) => ({ ...c, value: is }));
  }
  unsaved() {
    return this.changes.length;
  }
  async refresh() {
    this.broken = null;
    const names = (await this.io.readdir(this.dir)).filter(n => n.endsWith('.scene'));
    const disks = new Map();
    try {
      for (const name of [...new Set([...names, ...this.disk.keys()])].sort()) {
        const bytes = await this.io.readFile(join(this.dir, name)).catch(e => e.code === 'ENOENT' ? Buffer.alloc(0) : Promise.reject(e));
        disks.set(name, { bytes, text: decode(bytes, name) });
      }
    } catch (e) {
      this.broken = { ok: false, refused: 'utf8', message: e.message, diagnostics: [] };
      return;
    }
    const changed = [...disks].filter(([name, d]) => !this.disk.has(name) || !d.bytes.equals(this.disk.get(name).bytes));
    const description = await fs.readFile(this.description);
    if (!changed.length && this.descriptionBytes?.equals(description)) return;
    const texts = new Map([...disks].map(([n, d]) => [n, d.text]));
    const candidate = { descriptionBytes: description };
    const checked = await this.ask('inspect', texts, candidate);
    let priorBase = this.base, priorView = this.view, pending = difference(this.base, this.view);
    if (this.descriptionBytes && !this.descriptionBytes.equals(description)) {
      const saved = await this.ask('inspect', this.disks(), candidate);
      const current = await this.ask('inspect', this.text, candidate);
      const a = index(saved), b = index(current);
      const valid = v => v && !v.canonical.startsWith('invalid:');
      const paths = pending.filter(c => !valid(a.get(c.path)) || !valid(b.get(c.path)) || equal(a.get(c.path), b.get(c.path))).map(c => c.path);
      if (paths.length) {
        this.broken = { ok: false, refused: 'description', paths, message: 'the new description cannot retain these pending paths: revert them or restore their description before setting or saving', diagnostics: [...(saved.diagnostics ?? []), ...(current.diagnostics ?? [])] };
        return;
      }
      // Only pending paths cross descriptions; removed, untouched fields need not survive.
      priorBase = a;
      priorView = b;
      pending = pending.map(c => ({ ...c, was: a.get(c.path).value, is: b.get(c.path).value }));
    }
    if (!checked.ok) {
      this.broken = this.descriptionBytes && !this.descriptionBytes.equals(description)
        ? { ...checked, refused: 'description', paths: [], message: 'the new description refuses the disk texts: fix them to adopt it before setting or saving; revert remains available' }
        : { ...checked, refused: 'refused', message: 'the disk texts do not check: fix them before saving' };
      return;
    }
    const base = index(checked), next = new Map(texts), conflicts = new Map(this.conflicts);
    for (const c of pending) {
      const a = priorBase.get(c.path), b = priorView.get(c.path), d = base.get(c.path);
      if (equal(d, b)) {
        conflicts.delete(c.path);
        continue;
      }
      if (!equal(d, a)) conflicts.set(c.path, { path: c.path, file: c.file, saved: c.was, theirs: d?.value ?? null, ours: c.is });
      const done = await this.merge(next, c, description);
      if (!done.ok) {
        this.broken = done.refused === 'checker' ? done : { ...done, message: 'the session value cannot be merged: restore its row on disk' };
        return;
      }
      next.set(done.file, done.text);
    }
    const baked = await this.ask('bake', next, candidate);
    if (baked.refused === 'checker') {
      this.broken = baked;
      return;
    }
    const projection = baked.ok ? baked : await this.ask('inspect', next, candidate);
    if (projection.ok && projection.description !== checked.description) {
      this.broken = { ok: false, refused: 'description', message: 'the description changed during the merge: restore it and retry', diagnostics: [] };
      return;
    }
    if (!projection.ok) {
      this.broken = { ...projection, message: 'the merged texts do not check: repair the disk text or description' };
      return;
    }
    const changes = difference(priorBase, base);
    if (changes.length) this.revision += 1;
    for (const c of changes) this.touched.set(c.path, this.revision);
    Object.assign(this, { descriptionBytes: description, disk: disks, base, text: next, view: index(projection), conflicts, last: baked.ok ? baked : this.last });
  }
  async merge(files, change, descriptionBytes = this.descriptionBytes) {
    let path = change.path;
    let done = await this.ask('splice', files, { path, value: change.is, descriptionBytes });
    if (done.ok || done.refused !== 'left-out') return done;
    const inspected = await this.ask('inspect', files, { descriptionBytes });
    if (!inspected.ok) return inspected;
    const disk = index(inspected);
    while (!done.ok && done.refused === 'left-out' && path.split('/').length > 3) {
      path = path.slice(0, path.lastIndexOf('/'));
      done = await this.ask('splice', files, { path, value: disk.get(path)?.value, descriptionBytes });
    }
    if (!done.ok) return done;
    return this.merge(new Map(files).set(done.file, done.text), change, descriptionBytes);
  }
  async install(next, baked) {
    if (baked.description !== this.last?.description) throw new Error('the description changed during the edit: restore it and retry');
    Object.assign(this, { text: next, view: index(baked), last: baked });
  }
  stale(path, file, revision) {
    return [...this.touched].some(([p, r]) => r > revision && overlaps(p, path));
  }
  describe() {
    return this.serial(async () => {
      await this.refresh();
      const now = await this.ask('describe', this.text), types = {};
      for (const { type, key, file, fields } of now.rows ?? []) {
        const describe = (f, parent) => {
          const path = `${parent}/${f.name}`;
          return { ...f, path, saved: this.base.get(path)?.value ?? null, fields: f.fields.map(c => describe(c, path)) };
        };
        (types[type] ??= []).push({ key, file, fields: fields.map(f => describe(f, `${type}/${key}`)) });
      }
      return this.answer({ ...now, types, conflicts: [...this.conflicts.values()], digest: this.last?.digest });
    });
  }
  set(path, value, revision) {
    return this.serial(async () => {
      if (typeof path !== 'string' || !['string', 'number'].includes(typeof value) || !Number.isInteger(revision)) return this.answer({ ok: false, refused: 'request', message: 'set takes a path, a value and the revision its caller saw' });
      await this.refresh();
      if (this.broken) return this.answer(this.broken);
      const read = await this.ask('rewrite', this.text, { path, value: null });
      if (!read.ok) return this.answer(read);
      path = read.path;
      if (this.stale(path, read.file, revision)) return this.answer({ ok: false, refused: 'stale', path, value: read.was, message: `${path} changed after revision ${revision}: set it again if you still mean it` });
      const baked = await this.ask('edit', this.text, { path, value: String(value).trim() });
      if (!baked.ok) return this.answer({ ...baked, path, message: `${path}: ${baked.message}` });
      if (baked.unchanged) {
        for (const p of this.conflicts.keys()) if (under(p, path)) this.conflicts.delete(p);
        return this.answer({ ok: true, path, part: this.last?.part, digest: this.last?.digest });
      }
      const next = new Map(this.text).set(baked.file, baked.text);
      await this.install(next, baked);
      for (const p of this.conflicts.keys()) if (under(p, path)) this.conflicts.delete(p);
      this.revision += 1;
      this.touched.set(path, this.revision);
      return this.answer({ ok: true, path, part: baked.part, digest: baked.digest });
    });
  }
  changed() {
    return this.serial(async () => {
      await this.refresh();
      return this.answer({ ok: !this.broken, changed: difference(this.base, this.view).map(({ path, was, is }) => ({ path, was, is })), conflicts: [...this.conflicts.values()] });
    });
  }
  revert(path) {
    return this.serial(async () => {
      await this.refresh();
      if (this.broken && this.broken.refused !== 'description') return this.answer(this.broken);
      if (path !== undefined) {
        const read = await this.ask('rewrite', this.text, { path, value: null });
        if (!read.ok) return this.answer(read);
        path = read.path;
      }
      const changes = difference(this.base, this.view);
      const gone = changes.filter(c => path === undefined || under(c.path, path));
      const next = new Map(this.text), files = new Set(gone.map(c => c.file));
      for (const file of files) next.set(file, this.disk.get(file).text);
      const kept = changes.filter(c => files.has(c.file) && !gone.includes(c));
      for (const c of kept) {
        const done = await this.merge(next, c);
        if (!done.ok) return this.answer(done);
        next.set(done.file, done.text);
      }
      const baked = await this.ask('bake', next);
      if (!baked.ok) return this.answer(baked);
      await this.install(next, baked);
      if (gone.length) this.revision += 1;
      for (const c of gone) {
        this.conflicts.delete(c.path);
        this.touched.set(c.path, this.revision);
      }
      await this.refresh();
      return this.answer({ ok: true, reverted: gone.map(c => c.path), part: this.last.part, digest: this.last.digest });
    });
  }
  save() {
    return this.serial(async () => {
      await this.refresh();
      if (this.broken) return this.answer(this.broken);
      if (this.conflicts.size) return this.answer({ ok: false, refused: 'conflict', message: 'keep one value of each conflict with set or revert, then save again', conflicts: [...this.conflicts.values()] });
      const changes = difference(this.base, this.view);
      const candidate = this.disks();
      for (const c of changes) {
        const done = await this.merge(candidate, c);
        if (!done.ok) return this.answer(done);
        candidate.set(done.file, done.text);
      }
      const baked = await this.ask('bake', candidate);
      if (!baked.ok) return this.answer(baked);
      await this.install(candidate, baked);
      const saved = [];
      for (const [file, text] of candidate) {
        if (text === this.disk.get(file).text) continue;
        const path = join(this.dir, file);
        if (!(await this.io.readFile(path)).equals(this.disk.get(file).bytes)) return this.answer({ ok: false, refused: 'underneath', saved, message: `${file} changed while saving: save again` });
        const temporary = `${path}.${process.pid}.saving`;
        await this.io.writeFile(temporary, text);
        await this.io.rename(temporary, path);
        this.disk.set(file, { bytes: Buffer.from(text), text });
        for (const [p, v] of this.base) if (v.file === file) this.base.delete(p);
        for (const [p, v] of index(baked)) if (v.file === file) this.base.set(p, v);
        saved.push(file);
      }
      this.last = baked;
      return this.answer({ ok: true, saved, part: baked.part, digest: baked.digest });
    });
  }
}
