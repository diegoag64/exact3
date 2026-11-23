// The build emits the descriptor from the core's Data shapes.
export function encode(value, shape) {
  const chunks = [];
  const number = (value, kind) => {
    const bits = Number(kind.slice(1)), bytes = new Uint8Array(bits / 8), view = new DataView(bytes.buffer);
    const integer = kind[0] !== 'F', signed = kind[0] === 'I';
    const valid = integer && bits === 64
      ? typeof value === 'bigint' && value >= (signed ? -(1n << 63n) : 0n) && value < (1n << BigInt(signed ? 63 : 64))
      : typeof value === 'number' && Number.isFinite(value) && (!integer || Number.isInteger(value)
        && value >= (signed ? -(2 ** (bits - 1)) : 0) && value < 2 ** (signed ? bits - 1 : bits));
    if (!valid) throw Error(`invalid ${kind}; fix: supply a finite value within the declared range`);
    const method = `${kind[0] === 'F' ? 'Float' : kind[0] === 'I' ? 'Int' : 'Uint'}${bits}`;
    view[`set${bits === 64 && kind[0] !== 'F' ? 'Big' : ''}${method}`](0, bits === 64 && kind[0] !== 'F' ? BigInt(value) : value, true);
    chunks.push(bytes);
  };
  const fields = (v, rows) => { for (const [name, type] of rows) write(v[name], type); };
  const write = (v, s) => {
    if (s === 'Bool') { if (typeof v !== 'boolean') throw Error('invalid Bool; fix: supply true or false'); number(v ? 1 : 0, 'U8'); }
    else if (s === 'Str') { if (typeof v !== 'string') throw Error('invalid Str; fix: supply text'); const b = new TextEncoder().encode(v); number(b.length, 'U32'); chunks.push(b); }
    else if (typeof s === 'string') number(v, s);
    else if (s.record) fields(v, s.record);
    else if (s.variants) {
      const row = s.variants.find(r => r[1] === v.name);
      if (!row) throw Error('unknown input variant; fix: use the generated core schema');
      number(row[0], 'U32'); fields(v, row[2]);
    } else if (s.option) { number(v == null ? 0 : 1, 'U8'); if (v != null) write(v, s.option); }
    else if (s.array || s.seq) {
      if (s.seq) number(v.length, 'U32');
      else if (v.length !== s.array[0]) throw Error('array length; fix: provide every field');
      for (const item of v) write(item, s.seq ?? s.array[1]);
    } else throw Error('unknown shape; fix: regenerate the input schema');
  };
  write(value, shape);
  const out = new Uint8Array(chunks.reduce((n, c) => n + c.length, 0));
  let at = 0; for (const chunk of chunks) { out.set(chunk, at); at += chunk.length; }
  return out;
}

// Reports state their encoding in byte zero: JSON in development, compact binary
// in delivery. Binary f32 values become the shortest decimal that round-trips to
// the same f32, which is the numeric contract of the development JSON encoder.
export function decodeReport(bytes) {
  if (bytes[0] === 0) return JSON.parse(new TextDecoder().decode(bytes.subarray(1)));
  if (bytes[0] !== 1) throw Error('unknown report encoding; fix: rebuild the worker and wasm together');
  const shortest = value => {
    value = Math.fround(value);
    for (let precision = 1; precision <= 9; precision++) {
      const candidate = Number(value.toPrecision(precision));
      if (Object.is(Math.fround(candidate), value)) return candidate;
    }
    return value;
  };
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength); let at = 1;
  const u32 = () => { const n = view.getUint32(at, true); at += 4; return n; };
  const f32 = () => { const n = shortest(view.getFloat32(at, true)); at += 4; return n; };
  const pixels = [u32(), u32()], tick = Number(view.getBigUint64(at, true)); at += 8; const phase = f32();
  const rectangles = Array.from({ length: u32() }, () => [f32(), f32(), f32(), f32()]);
  const colours = Array.from({ length: u32() }, () => { const rgba = [...new Uint8Array(bytes.buffer, bytes.byteOffset + at, 4)]; at += 4; return { rgba, pixels: u32(), perimeter: f32() }; });
  return { tick, phase, pixels, rectangles, colours };
}
