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
// Exact changes use the path; a trailing slash holds its latest descendant change.
function* prefixes(path) {
  while (path) {
    yield path;
    const at = path.lastIndexOf('/');
    path = at < 0 ? '' : path.slice(0, at);
  }
}
function stamp(history, path, revision) {
  history.set(path, revision);
  for (const prefix of prefixes(path)) history.set(`${prefix}/`, revision);
  history.set('/', revision);
}
function latest(history, path) {
  if (path === undefined) return history.get('/') ?? 0;
  let revision = history.get(`${path}/`) ?? 0;
  for (const prefix of prefixes(path)) revision = Math.max(revision, history.get(prefix) ?? 0);
  return revision;
}
const equal = (a, b) => a?.canonical === b?.canonical;
const index = answer => new Map((answer.values ?? []).map(v => [v.path, v]));
const identityKey = identity => JSON.stringify(identity.slice(0, 3)) + (identity[3] ? '/' + identity[3] : '');
const identityIndex = values => {
  const out = new Map();
  for (const v of values.values()) {
    const key = identityKey(v.identity);
    out.set(key, out.has(key) ? null : v);
  }
  return out;
};
const placed = (values, destinations) => new Map([...values.values()].map(v => {
  const at = destinations.get(identityKey(v.identity));
  const path = at?.path ?? `@${identityKey(v.identity)}`;
  return [path, { ...v, path, file: at?.file ?? v.file }];
}));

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
    else out.push({ path, identity: (b ?? a).identity, file: (b ?? a).file, was: a?.value ?? null, is: b?.value ?? null });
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
  constructor({ checker, description, dir, io = fs, readDescription = fs.readFile }) {
    Object.assign(this, { checker, description, dir, io, readDescription });
    this.disk = new Map();
    this.text = new Map();
    this.base = new Map();
    this.view = new Map();
    this.conflicts = new Map();
    this.touched = new Map();
    this.pathTouched = new Map(); // Value and owner revisions retain vacant paths until the session ends.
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
    const description = await this.readDescription(this.description);
    if (!changed.length && this.descriptionBytes?.equals(description)) return;
    const texts = new Map([...disks].map(([n, d]) => [n, d.text]));
    const candidate = { descriptionBytes: description };
    const checked = await this.ask('inspect', texts, candidate);
    if (checked.refused === 'path-ambiguous') {
      this.broken = { ...checked, paths: [] };
      return;
    }
    if (!checked.ok && !checked.values) {
      this.broken = checked;
      return;
    }
    const destinations = identityIndex(checked.values ?? []);
    let priorBase = this.base, priorView = this.view, pending = difference(this.base, this.view);
    const unplaced = pending.filter(c => !destinations.get(identityKey(c.identity))).map(c => ({
      ...c, token: `@${identityKey(c.identity)}`,
      message: `${c.identity[0]} ${c.identity[1]}/${c.identity[2]}/${c.identity[3]} has no unique path: put back this held edit or restore the value`,
    }));
    if (unplaced.length) {
      this.broken = { ok: false, refused: 'description', paths: unplaced.map(c => c.path), unplaced,
        placements: pending.map(c => [c.path, destinations.get(identityKey(c.identity))?.path ?? null]),
        message: unplaced.map(c => c.message).join('; '), diagnostics: checked.diagnostics ?? [] };
      return;
    }
    if (this.descriptionBytes && !this.descriptionBytes.equals(description)) {
      const saved = await this.ask('inspect', this.disks(), candidate);
      const current = await this.ask('inspect', this.text, candidate);
      const a = identityIndex(index(saved)), b = identityIndex(index(current));
      const valid = v => v && !v.canonical.startsWith('invalid:');
      const paths = pending.filter(c => !valid(a.get(identityKey(c.identity))) || !valid(b.get(identityKey(c.identity))) || equal(a.get(identityKey(c.identity)), b.get(identityKey(c.identity)))).map(c => c.path);
      if (paths.length) {
        this.broken = { ok: false, refused: 'description', paths, message: 'the new description cannot retain these pending paths: revert them or restore their description before setting or saving', diagnostics: [...(saved.diagnostics ?? []), ...(current.diagnostics ?? [])] };
        return;
      }
      // Only pending paths cross descriptions; removed, untouched fields need not survive.
      priorBase = placed(index(saved), destinations);
      priorView = placed(index(current), destinations);
      pending = pending.map(c => ({ ...c, was: a.get(identityKey(c.identity)).value, is: b.get(identityKey(c.identity)).value }));
    }
    if (!checked.ok) {
      this.broken = this.descriptionBytes && !this.descriptionBytes.equals(description)
        ? { ...checked, refused: 'description', paths: [], message: 'the new description refuses the disk texts: fix them to adopt it before setting or saving; revert remains available' }
        : { ...checked, refused: checked.refused ?? 'refused', message: checked.message ?? 'the disk texts do not check: fix them before saving' };
      return;
    }
    priorBase = placed(priorBase, destinations);
    priorView = placed(priorView, destinations);
    pending = pending.map(c => ({ ...c, path: destinations.get(identityKey(c.identity)).path }));
    const base = index(checked), next = new Map(texts), conflicts = new Map([...this.conflicts.values()].map(c => {
      const path = destinations.get(identityKey(c.identity))?.path ?? c.path;
      return [path, { ...c, path }];
    }));
    for (const c of pending) {
      const a = priorBase.get(c.path), b = priorView.get(c.path), d = base.get(c.path);
      if (equal(d, b)) {
        conflicts.delete(c.path);
        continue;
      }
      if (!equal(d, a)) conflicts.set(c.path, { path: c.path, identity: c.identity, file: d.file, saved: c.was, theirs: d?.value ?? null, ours: c.is });
      const done = await this.merge(next, c, description);
      if (!done.ok) {
        this.broken = done.refused === 'checker' ? done : { ...done, message: 'the session value cannot be merged: restore its row on disk' };
        return;
      }
      next.set(done.file, done.text);
    }
    const baked = await this.ask('bake', next, candidate);
    if (!baked.ok) {
      this.broken = baked;
      return;
    }
    const projection = baked;
    if (projection.ok && projection.description !== checked.description) {
      this.broken = { ok: false, refused: 'description', message: 'the description changed during the merge: restore it and retry', diagnostics: [] };
      return;
    }
    if (!projection.ok) {
      this.broken = { ...projection, message: 'the merged texts do not check: repair the disk text or description' };
      return;
    }
    const view = index(projection);
    // The base as it was held, not as the new description reads the old text: a default that
    // changed beneath a held edit moves neither the reprojected base nor the view.
    const changes = [...difference(priorBase, base), ...difference(placed(this.base, destinations), base), ...difference(placed(this.view, destinations), view)];
    const rebound = [...new Set([...this.view.keys(), ...view.keys()])].filter(path => {
      const before = this.view.get(path), after = view.get(path);
      return !before || !after || identityKey(before.identity) !== identityKey(after.identity);
    });
    if (changes.length || rebound.length) this.revision += 1;
    for (const c of changes) stamp(this.touched, identityKey(c.identity), this.revision);
    for (const path of rebound) stamp(this.pathTouched, path, this.revision);
    Object.assign(this, { descriptionBytes: description, disk: disks, base, text: next, view, conflicts, last: baked.ok ? baked : this.last });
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
  stale(path, revision) {
    if (revision === undefined) return false;
    const value = this.view.get(path), key = value && identityKey(value.identity);
    return latest(this.pathTouched, path) > revision
      || (path === undefined || key !== undefined) && latest(this.touched, key) > revision;
  }
  refuseStale(path, revision) {
    const value = this.view.get(path);
    return this.answer({ ok: false, refused: 'stale', path, identity: value?.identity, value: value?.value ?? null,
      message: `${path ?? 'all paths'} changed after revision ${revision}: set it again if you still mean it` });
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
  command(path, value) {
    return this.serial(async () => {
      if (typeof path !== 'string' || typeof value !== 'string') return this.answer({ ok: false, refused: 'request', message: 'command takes its declared path and field text' });
      await this.refresh();
      if (this.broken) return this.answer(this.broken);
      const checked = await this.ask('command', new Map(), { path, value });
      if (!checked.ok) return this.answer(checked);
      if (!this.dispatch) return this.answer({ ok: false, refused: 'page', message: 'open one game page before sending a command' });
      return this.answer(await this.dispatch(checked));
    });
  }
  set(path, value, revision) {
    return this.serial(async () => {
      if (typeof path !== 'string' || !['string', 'number'].includes(typeof value) || revision !== undefined && !Number.isInteger(revision)) return this.answer({ ok: false, refused: 'request', message: 'set takes a path, a value and optionally the integer revision its caller saw' });
      await this.refresh();
      if (this.broken) return this.answer(this.broken);
      const read = await this.ask('rewrite', this.text, { path, value: null });
      if (!read.ok) return !path.endsWith('/') && this.pathTouched.has(path) && this.stale(path, revision) ? this.refuseStale(path, revision) : this.answer(read);
      path = read.path;
      if (!this.view.has(path)) return this.answer({ ok: false, refused: 'path', message: `${path} has no checked identity: refresh the description before setting it` });
      if (this.stale(path, revision)) return this.refuseStale(path, revision);
      const identity = this.view.get(path).identity;
      const baked = await this.ask('edit', this.text, { path, value: String(value).trim() });
      if (!baked.ok) return this.answer({ ...baked, path, identity, message: `${path}: ${baked.message}` });
      if (baked.unchanged) {
        for (const p of this.conflicts.keys()) if (under(p, path)) this.conflicts.delete(p);
        return this.answer({ ok: true, path, identity, part: this.last?.part, digest: this.last?.digest });
      }
      const next = new Map(this.text).set(baked.file, baked.text);
      await this.install(next, baked);
      for (const p of this.conflicts.keys()) if (under(p, path)) this.conflicts.delete(p);
      this.revision += 1;
      stamp(this.touched, identityKey(this.view.get(path).identity), this.revision);
      stamp(this.pathTouched, path, this.revision);
      return this.answer({ ok: true, path, identity, part: baked.part, digest: baked.digest });
    });
  }
  changed() {
    return this.serial(async () => {
      await this.refresh();
      const placements = new Map(this.broken?.placements);
      return this.answer({ ok: !this.broken, changed: difference(this.base, this.view).map(({ path, was, is }) => ({ path: placements.has(path) ? placements.get(path) : path, was, is })), held: difference(this.base, this.view).map(c => ({ ...c, path: placements.has(c.path) ? placements.get(c.path) : c.path })), conflicts: [...this.conflicts.values()] });
    });
  }
  revert(path, revision) {
    return this.serial(async () => {
      if (path !== undefined && typeof path !== 'string' || revision !== undefined && !Number.isInteger(revision)) return this.answer({ ok: false, refused: 'request', message: 'revert takes an optional path and integer revision its caller saw' });
      await this.refresh();
      if (this.broken && this.broken.refused !== 'description') return this.answer(this.broken);
      path = this.broken?.unplaced?.find(c => c.token === path)?.path ?? path;
      if (path !== undefined) {
        const read = await this.ask('rewrite', this.text, { path, value: null });
        if (!read.ok) return !path.endsWith('/') && this.pathTouched.has(path) && this.stale(path, revision) ? this.refuseStale(path, revision) : this.answer(read);
        path = read.path;
      }
      if (this.stale(path, revision)) return this.refuseStale(path, revision);
      const identity = this.view.get(path)?.identity;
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
        stamp(this.touched, identityKey(c.identity), this.revision);
        stamp(this.pathTouched, c.path, this.revision);
      }
      await this.refresh();
      return this.answer({ ok: true, identity, identities: gone.map(c => c.identity), reverted: gone.map(c => c.path), part: this.last.part, digest: this.last.digest });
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
