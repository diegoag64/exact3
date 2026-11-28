// Independent scene reader for the save law: no checker projections or session merge code.
import { expect } from 'bun:test';

export function valueReader(text) {
  const tokens = [...text.matchAll(/\/\/[^\n]*|"(?:\\.|[^"\\])*"|(?:[A-Za-z_]\w*::)+[A-Za-z_]\w*|[{}()[\],:]|[^\s{}()[\],:]+/g)]
    .filter(m => !m[0].startsWith('//')).map(m => ({ text: m[0], start: m.index, end: m.index + m[0].length }));
  let at = 0;
  const take = () => tokens[at++];
  function value() {
    const first = take();
    if (!first) throw new Error('missing value');
    const node = { start: first.start, end: first.end, children: {} };
    const close = { '{': '}', '[': ']', '(': ')' }[first.text];
    if (close) {
      node.kind = first.text;
      let i = 0;
      while (tokens[at]?.text !== close) {
        const key = first.text === '{' ? take() : null;
        if (key && take().text !== ':') throw new Error('missing colon');
        const child = value();
        child.keyStart = key?.start ?? child.start;
        node.children[key?.text ?? i++] = child;
        if (tokens[at]?.text === ',') take();
      }
      node.end = take().end;
    } else if (['(', '{'].includes(tokens[at]?.text)) {
      node.kind = 'call';
      node.tag = first.text;
      node.payload = value();
      node.end = node.payload.end;
    } else {
      node.kind = 'scalar';
      const raw = first.text.replaceAll('_', '');
      node.value = first.text.startsWith('"') ? JSON.parse(first.text.replace(/\\(u\{([0-9a-fA-F]+)\}|.)/g, (whole, escape, hex) => hex ? JSON.stringify(String.fromCodePoint(parseInt(hex, 16))).slice(1, -1) : whole))
        : /^[-+]?(?:\d+|0x[0-9a-f]+)$/i.test(raw) && !Number.isSafeInteger(Number(raw)) ? BigInt(raw)
        : /^[-+]?(?:\d|\.\d)/.test(raw) && Number.isFinite(Number(raw)) ? Number(raw) : first.text;
    }
    return node;
  }
  return { value, take, peek: () => tokens[at] };
}
export function parseValue(text) {
  const reader = valueReader(text), node = reader.value();
  if (reader.peek()) throw new Error('trailing input after value');
  return node;
}
export function scene(text) {
  const reader = valueReader(text), rows = {};
  let type;
  while (reader.peek()) {
    const word = reader.take().text;
    if (word === 'table' || word === 'looks') {
      if (reader.take().text !== 'of') throw new Error('missing row type');
      type = reader.take().text;
    } else rows[`${type}/${word}`] = reader.value();
  }
  return rows;
}
export function effective(node, fallback) {
  if (!node) node = fallback;
  if (!node) return undefined;
  if (node.kind === 'scalar') return node.value;
  if (node.kind === 'call') return [node.tag, effective(node.payload)];
  return Object.fromEntries([...new Set([...Object.keys(node.children), ...Object.keys(fallback?.children ?? {})])]
    .map(k => [k, effective(node.children[k], fallback?.children[k])]));
}
export const effectiveRows = (text, defaults = {}) => Object.fromEntries(Object.entries(scene(text))
  .map(([path, node]) => [path, effective(node, defaults[path.split('/')[0]])]));
const under = (p, q) => p === q || p.startsWith(`${q}/`);
function lookup(rows, path) {
  const [type, key, ...parts] = path.split('/');
  return parts.reduce((v, k) => v?.children[k], rows[`${type}/${key}`]);
}
function erase(text, spans) {
  const merged = [];
  for (const [a, b] of spans.sort((a, b) => a[0] - b[0])) {
    const last = merged.at(-1);
    if (last && a <= last[1]) last[1] = Math.max(last[1], b);
    else merged.push([a, b]);
  }
  for (const [a, b] of merged.reverse()) text = text.slice(0, a) + text.slice(b);
  return text;
}
export const lawCounts = { saves: 0, assertions: 0, events: 0, conserved: 0 };
export function saveLaw(before, after, changed, defaults = {}) {
  lawCounts.saves += 1;
  const paths = changed.map(c => typeof c === 'string' ? c : c.path);
  const assert = (a, b, why) => { lawCounts.assertions += 1; expect(a, why).toEqual(b); };
  const oldRows = scene(before), newRows = scene(after);
  const oldValues = effectiveRows(before, defaults), newValues = effectiveRows(after, defaults);
  function visit(a, b, path) {
    if (paths.some(p => under(path, p))) return;
    if (a && typeof a === 'object' && !Array.isArray(a)) {
      for (const k of new Set([...Object.keys(a), ...Object.keys(b ?? {})])) visit(a[k], b?.[k], `${path}/${k}`);
    } else assert(b, a, `untouched value ${path}`);
  }
  for (const row of new Set([...Object.keys(oldValues), ...Object.keys(newValues)])) visit(oldValues[row], newValues[row], row);
  const oldSpans = [], newSpans = [], inserted = new Set();
  for (const path of paths) {
    const row = path.split('/').slice(0, 2).join('/');
    if (!(row in oldRows) && !(row in newRows)) continue;
    const old = lookup(oldRows, path), next = lookup(newRows, path);
    if (old) {
      if (!next) throw new Error(`saved path missing: ${path}`);
      oldSpans.push([old.start, old.end]); newSpans.push([next.start, next.end]);
    } else {
      let parent = path.slice(0, path.lastIndexOf('/')), missing = path;
      while (!lookup(oldRows, parent) && parent.split('/').length > 1) {
        missing = parent; parent = parent.slice(0, parent.lastIndexOf('/'));
      }
      if (inserted.has(missing)) continue;
      inserted.add(missing);
      const record = lookup(oldRows, parent), savedRecord = lookup(newRows, parent);
      if (!record || record.kind !== '{') throw new Error(`no insertion parent: ${path}`);
      const last = Object.keys(record.children).at(-1);
      const a = last === undefined ? record.start + 1 : record.children[last].end;
      const b = last === undefined ? savedRecord.start + 1 : savedRecord.children[last].end;
      oldSpans.push([a, a]); newSpans.push([b, lookup(newRows, missing).end]);
    }
  }
  assert(erase(after, newSpans), erase(before, oldSpans), 'bytes outside changed values and insertions');
}
