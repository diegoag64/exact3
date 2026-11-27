// The judge records author requests and reads actual scene texts, never checker projections.
import { expect } from 'bun:test';
import { isDeepStrictEqual } from 'node:util';
import { effectiveRows, parseValue, effective, lawCounts } from './save-law.mjs';

const under = (p, q) => p === q || p.startsWith(`${q}/`);
function leaves(value, path) {
  if (value && typeof value === 'object' && !Array.isArray(value)) {
    return Object.entries(value).flatMap(([key, child]) => leaves(child, `${path}/${key}`));
  }
  return [{ path, value }];
}
function values(files, defaults) {
  const out = new Map();
  for (const [file, text] of files) {
    if (!file.endsWith('.scene')) continue;
    for (const [row, value] of Object.entries(effectiveRows(text.toString(), defaults))) {
      for (const entry of leaves(value, row)) {
        if (!out.has(entry.path)) out.set(entry.path, []);
        out.get(entry.path).push(entry.value);
      }
    }
  }
  return out;
}

export class Conservation {
  constructor(session, disk, defaults = {}) {
    Object.assign(this, { session, disk, defaults, pending: [] });
    for (const op of ['set', 'changed', 'describe', 'revert', 'save']) {
      const call = session[op].bind(session);
      session[op] = async (...args) => {
        const before = session.changes.map(c => ({ path: c.path, value: effective(parseValue(c.value)) }));
        let answer;
        try {
          answer = await call(...args);
          if (op === 'set' && answer.ok) {
            const path = answer.path ?? args[0];
            const edits = leaves(effective(parseValue(String(args[1]))), path);
            // A later author assignment replaces that author's earlier assignment at these leaves.
            this.pending = this.pending.filter(e => !edits.some(c => under(e.path, c.path)));
            this.pending.push(...edits);
          }
          if (op === 'revert' && answer.ok) {
            this.pending = this.pending.filter(e => args[0] && !under(e.path, args[0]));
          }
          return answer;
        } finally {
          await this.check(op, answer, before);
        }
      };
    }
  }
  async check(op, answer, before = []) {
    lawCounts.events += 1;
    const disk = values(await this.disk(), this.defaults);
    const current = values(this.session.text, this.defaults);
    const changed = this.session.changes.map(c => c.path);
    const onDisk = e => disk.get(e.path)?.length === 1 && isDeepStrictEqual(disk.get(e.path)[0], e.value);
    const pending = e => changed.some(p => under(e.path, p)) && current.get(e.path)?.length === 1
      && isDeepStrictEqual(current.get(e.path)[0], e.value);
    const reports = [answer, answer?.broken].filter(Boolean);
    const named = e => reports.some(a => a.conflicts?.some(c => under(e.path, c.path))
      || a.ok === false && (a.paths?.some(p => under(e.path, p)) || a.path && under(e.path, a.path)));
    for (const e of this.pending) {
      lawCounts.conserved += 1;
      expect(pending(e) || onDisk(e) || named(e), `edit conservation after ${op}: ${e.path}`).toBe(true);
    }
    if (op === 'save' && answer?.ok) for (const change of before) {
      for (const e of leaves(change.value, change.path)) {
        if (changed.some(p => under(e.path, p))) continue;
        lawCounts.conserved += 1;
        expect(onDisk(e), `edit conservation after ok save: ${e.path} left changed without reaching disk`).toBe(true);
      }
    }
    // A disk receipt discharges an edit; subsequent external edits begin a new history.
    this.pending = this.pending.filter(e => !onDisk(e));
  }
}
