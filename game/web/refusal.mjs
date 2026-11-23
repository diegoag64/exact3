// Typed refusals carry a code and plain data; only the host builds the sentence.
const FORMATS = ['Float32', 'Float32x2', 'Float32x3', 'Float32x4', 'Uint32', 'Unorm8x4'];

export function decodeRefusal(bytes, table) {
  if (bytes[0] !== 0) return null;
  const text = new TextDecoder();
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const decoded = decodeBody(bytes, view, text, table, 1);
  if (decoded.at !== bytes.length) throw Error('refusal argument count differs from sidecar');
  return decoded.text;
}

function decodeBody(bytes, view, text, table, at) {
  if (at + 5 > bytes.length) throw Error('truncated refusal code');
  const code = text.decode(bytes.subarray(at, at + 5)), row = table[code];
  if (!row) throw Error(`unknown refusal ${code}; fix: load the matching sidecar`);
  at += 5;
  const args = {};
  for (const name of row.arguments) {
    const tag = bytes[at++];
    if (tag === 1 || tag === 4) {
      if (at + 8 > bytes.length) throw Error('truncated refusal integer');
      args[name] = tag === 1 ? view.getBigUint64(at, true) : view.getBigInt64(at, true); at += 8;
    } else if (tag === 2) {
      if (at + 4 > bytes.length) throw Error('truncated refusal float');
      args[name] = displayFloat(view.getFloat32(at, true)); at += 4;
    } else if (tag === 3 || tag === 6) {
      if (at + 4 > bytes.length) throw Error('truncated refusal length');
      const length = view.getUint32(at, true); at += 4;
      if (at + length > bytes.length) throw Error('truncated refusal text');
      const slice = bytes.subarray(at, at + length); at += length;
      args[name] = tag === 3 ? text.decode(slice) : `[${[...slice].map(i => FORMATS[i] ?? '?').join(', ')}]`;
    } else if (tag === 5) {
      const inner = decodeBody(bytes, view, text, table, at);
      args[name] = inner.text; at = inner.at;
    } else throw Error('invalid refusal argument tag');
  }
  const formatted = row.template.replace(/\{(\w+)(?::([^}]+))?\}/g, (_, name, spec) => {
    if (!(name in args)) throw Error(`missing refusal argument ${name}`);
    const value = args[name];
    if (!spec) return String(value);
    if (spec === '#x') return '0x' + value.toString(16);
    if (spec === '#018x') return '0x' + value.toString(16).padStart(16, '0');
    throw Error(`unsupported refusal format ${spec}`);
  });
  return { text: formatted, at };
}

function displayFloat(value) {
  if (!Number.isFinite(value)) return Number.isNaN(value) ? 'NaN' : value < 0 ? '-inf' : 'inf';
  if (Object.is(value, -0)) return '-0';
  let shortest = value.toPrecision(9);
  for (let digits = 1; digits < 9; digits++) {
    const candidate = value.toPrecision(digits);
    if (Math.fround(Number(candidate)) === value) { shortest = candidate; break; }
  }
  const [mantissa, exponent = '0'] = shortest.split('e'), negative = mantissa.startsWith('-');
  const parts = mantissa.replace('-', '').split('.'), digits = parts.join('');
  const point = parts[0].length + Number(exponent);
  let result = point <= 0 ? '0.' + '0'.repeat(-point) + digits
    : point >= digits.length ? digits + '0'.repeat(point - digits.length)
    : digits.slice(0, point) + '.' + digits.slice(point);
  if (result.includes('.')) result = result.replace(/0+$/, '').replace(/\.$/, '');
  return (negative ? '-' : '') + result;
}
