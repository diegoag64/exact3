// Contract-derived packed binary slab (`TypedSlab` v1) for WebAssembly linear memory
// (`wasmMemory.buffer`) and Transferable `ArrayBuffer` worker boundaries (LLP 1208 D6).
//
// Layout matches `js/value/src/slab.rs` bit-for-bit:
// - 32-byte little-endian header: magic ("TSL1"), flags, rowCount, rowStride,
//   fieldCount, stringPoolOffset, totalBytes, schemaHash (FNV-1a 32-bit).
// - Fixed-stride 8-byte-aligned rows: f64 columns, (u32 off, u32 len) string columns,
//   u8 bool columns, optional presence bitset, padded to 8 bytes.
// - Contiguous UTF-8 string pool: Rust -> Web sets FLAG_STR_OFFS_UTF16 so JS runs
//   one batched `TextDecoder.decode(pool)` per slab and slices each string in O(1);
//   Web -> Rust emits UTF-8 byte offsets using an ASCII `charCodeAt` fast-path.

export const SLAB_MAGIC = 0x54534c31;
export const SLAB_HEADER_BYTES = 32;
export const FLAG_STR_OFFS_UTF16 = 1 << 0;

const KIND_NUMBER = 1;
const KIND_BOOL = 2;
const KIND_STRING = 3;
const KIND_UNIT = 4;
const KIND_OPT_NUMBER = 5;
const KIND_OPT_BOOL = 6;
const KIND_OPT_STRING = 7;

const fatalDecoder = new TextDecoder('utf-8', { fatal: true });
const textEncoder = new TextEncoder();

function isSharedBuffer(buffer) {
  return typeof SharedArrayBuffer !== 'undefined' && buffer instanceof SharedArrayBuffer;
}

function columnKindFor(descriptor, fieldName) {
  if (descriptor === 'n') return KIND_NUMBER;
  if (descriptor === 'b') return KIND_BOOL;
  if (descriptor === 's') return KIND_STRING;
  if (descriptor === 'u') return KIND_UNIT;
  if (Array.isArray(descriptor) && descriptor[0] === '?') {
    const inner = descriptor[1];
    if (inner === 'n') return KIND_OPT_NUMBER;
    if (inner === 'b') return KIND_OPT_BOOL;
    if (inner === 's') return KIND_OPT_STRING;
    throw new TypeError(`field \`${fieldName}\` uses nested option type not supported in flat TypedSlab`);
  }
  throw new TypeError(`field \`${fieldName}\` uses nested type not supported in flat TypedSlab`);
}

function isOptionalKind(kind) {
  return kind === KIND_OPT_NUMBER || kind === KIND_OPT_BOOL || kind === KIND_OPT_STRING;
}

function fnvMixU8(h, byte) {
  return Math.imul((h ^ byte) >>> 0, 0x01000193) >>> 0;
}

function fnvMixU32(h, val) {
  h = fnvMixU8(h, val & 0xff);
  h = fnvMixU8(h, (val >>> 8) & 0xff);
  h = fnvMixU8(h, (val >>> 16) & 0xff);
  h = fnvMixU8(h, (val >>> 24) & 0xff);
  return h;
}

function computeSchemaHash(columns) {
  let h = 0x811c9dc5;
  h = fnvMixU32(h, columns.length);
  for (let i = 0; i < columns.length; i++) {
    const col = columns[i];
    h = fnvMixU8(h, col.kind);
    const nameBytes = textEncoder.encode(col.name);
    h = fnvMixU32(h, nameBytes.length);
    for (let j = 0; j < nameBytes.length; j++) {
      h = fnvMixU8(h, nameBytes[j]);
    }
  }
  return h >>> 0;
}

/**
 * Compile a flat JS type descriptor (`{ field: 'n' | 'b' | 's' | 'u' | ['?', 'n'|'b'|'s'] }`)
 * into the deterministic `TypedSlab` v1 layout matching `exact_js_value::slab::SlabLayout`.
 */
export function compileSlabLayout(descriptor) {
  if (!descriptor || typeof descriptor !== 'object' || Array.isArray(descriptor)) {
    throw new TypeError('TypedSlab requires a flat record descriptor');
  }
  const keys = Object.keys(descriptor);
  const columns = new Array(keys.length);
  let optCount = 0;
  let hasProtoField = false;

  for (let i = 0; i < keys.length; i++) {
    const name = keys[i];
    if (name === '__proto__') hasProtoField = true;
    const kind = columnKindFor(descriptor[name], name);
    const optBit = isOptionalKind(kind) ? optCount++ : -1;
    columns[i] = { name, kind, byteOffset: 0, optBit };
  }

  let cursor = 0;
  for (let i = 0; i < columns.length; i++) {
    const k = columns[i].kind;
    if (k === KIND_NUMBER || k === KIND_OPT_NUMBER) {
      columns[i].byteOffset = cursor;
      cursor += 8;
    }
  }
  for (let i = 0; i < columns.length; i++) {
    const k = columns[i].kind;
    if (k === KIND_STRING || k === KIND_OPT_STRING) {
      columns[i].byteOffset = cursor;
      cursor += 8;
    }
  }
  for (let i = 0; i < columns.length; i++) {
    const k = columns[i].kind;
    if (k === KIND_BOOL || k === KIND_OPT_BOOL) {
      columns[i].byteOffset = cursor;
      cursor += 1;
    }
  }
  const presenceOffset = cursor;
  cursor += (optCount + 7) >> 3;
  const rowStride = (cursor + 7) & ~7;
  const schemaHash = computeSchemaHash(columns);

  return Object.freeze({
    columns: Object.freeze(columns.map((c) => Object.freeze(c))),
    rowStride,
    presenceOffset,
    optCount,
    schemaHash,
    hasProtoField,
  });
}

function validateHeader(buffer, byteOffset, byteLength, layout) {
  if ((byteOffset & 7) !== 0) {
    throw new RangeError('TypedSlab byteOffset must be 8-byte aligned');
  }
  if (byteLength < SLAB_HEADER_BYTES || byteOffset < 0 || byteOffset + byteLength > buffer.byteLength) {
    throw new RangeError('truncated TypedSlab header');
  }
  const hdr = new Uint32Array(buffer, byteOffset, 8);
  const magic = hdr[0];
  if (magic !== SLAB_MAGIC) {
    throw new TypeError(`invalid TypedSlab magic 0x${magic.toString(16)}`);
  }
  const flags = hdr[1];
  if ((flags & ~FLAG_STR_OFFS_UTF16) !== 0) {
    throw new TypeError(`unsupported TypedSlab flags 0x${flags.toString(16)}`);
  }
  const rowCount = hdr[2];
  const rowStride = hdr[3];
  const fieldCount = hdr[4];
  const poolOffset = hdr[5];
  const totalBytes = hdr[6];
  const schemaHash = hdr[7];

  if (schemaHash !== layout.schemaHash) {
    throw new TypeError(
      `TypedSlab schema hash mismatch: got 0x${schemaHash.toString(16)}, expected 0x${layout.schemaHash.toString(16)}`,
    );
  }
  if (fieldCount !== layout.columns.length) {
    throw new TypeError(`TypedSlab field count mismatch: got ${fieldCount}, expected ${layout.columns.length}`);
  }
  if (rowStride !== layout.rowStride || (rowStride & 7) !== 0) {
    throw new TypeError(`TypedSlab row stride mismatch: got ${rowStride}, expected ${layout.rowStride}`);
  }
  const expectedPoolOffset = SLAB_HEADER_BYTES + rowCount * rowStride;
  if (poolOffset !== expectedPoolOffset) {
    throw new TypeError('TypedSlab string pool offset does not match header dimensions');
  }
  if (totalBytes < poolOffset || totalBytes !== byteLength) {
    throw new RangeError(`TypedSlab length mismatch: header declares ${totalBytes} bytes, buffer has ${byteLength}`);
  }
  return {
    utf16Offsets: (flags & FLAG_STR_OFFS_UTF16) !== 0,
    rowCount,
    rowStride,
    poolOffset,
    totalBytes,
  };
}

function decodePoolBytes(buffer, byteOffset, poolOffset, totalBytes) {
  const poolBytes = new Uint8Array(buffer, byteOffset + poolOffset, totalBytes - poolOffset);
  const src = isSharedBuffer(buffer) ? poolBytes.slice() : poolBytes;
  return { poolBytes: src, decoded: fatalDecoder.decode(src) };
}

function isPresent(u8, rowByte, presenceOffset, optBit) {
  return (u8[rowByte + presenceOffset + (optBit >> 3)] & (1 << (optBit & 7))) !== 0;
}

/**
 * Zero-materialization view directly over a `TypedSlab` v1 buffer (`wasmMemory.buffer`,
 * transferred `ArrayBuffer`, or `SharedArrayBuffer`). Reads numbers/booleans directly from
 * typed arrays and decodes the contiguous UTF-8 string pool at most once.
 */
export class TypedSlabView {
  constructor(buffer, layout, byteOffset = 0, byteLength = buffer.byteLength - byteOffset) {
    const meta = validateHeader(buffer, byteOffset, byteLength, layout);
    this.buffer = buffer;
    this.layout = layout;
    this.byteOffset = byteOffset;
    this.rowCount = meta.rowCount;
    this.rowStride = meta.rowStride;
    this.poolOffset = meta.poolOffset;
    this.totalBytes = meta.totalBytes;
    this.utf16Offsets = meta.utf16Offsets;

    const tableBytes = meta.rowCount * meta.rowStride;
    this._u8 = new Uint8Array(buffer, byteOffset + SLAB_HEADER_BYTES, tableBytes);
    this._u32 = new Uint32Array(buffer, byteOffset + SLAB_HEADER_BYTES, tableBytes >> 2);
    this._f64 = new Float64Array(buffer, byteOffset + SLAB_HEADER_BYTES, tableBytes >> 3);
    this._strideU32 = meta.rowStride >> 2;
    this._strideF64 = meta.rowStride >> 3;
    this._poolBytes = null;
    this._decodedPool = null;
  }

  get length() {
    return this.rowCount;
  }

  _ensurePool() {
    if (this._decodedPool === null) {
      const { poolBytes, decoded } = decodePoolBytes(
        this.buffer,
        this.byteOffset,
        this.poolOffset,
        this.totalBytes,
      );
      this._poolBytes = poolBytes;
      this._decodedPool = decoded;
    }
  }

  _checkRow(row) {
    if (row < 0 || row >= this.rowCount) {
      throw new RangeError(`row index ${row} out of bounds (len ${this.rowCount})`);
    }
  }

  getNumber(row, colIndex) {
    this._checkRow(row);
    const col = this.layout.columns[colIndex];
    if (col.kind === KIND_OPT_NUMBER) {
      if (!isPresent(this._u8, row * this.rowStride, this.layout.presenceOffset, col.optBit)) {
        return null;
      }
    } else if (col.kind !== KIND_NUMBER) {
      throw new TypeError(`column \`${col.name}\` is not a number`);
    }
    const n = this._f64[row * this._strideF64 + (col.byteOffset >> 3)];
    if (!Number.isFinite(n)) {
      throw new TypeError(`row ${row} field \`${col.name}\`: non-finite number`);
    }
    return n;
  }

  getBool(row, colIndex) {
    this._checkRow(row);
    const col = this.layout.columns[colIndex];
    const rowByte = row * this.rowStride;
    if (col.kind === KIND_OPT_BOOL) {
      if (!isPresent(this._u8, rowByte, this.layout.presenceOffset, col.optBit)) {
        return null;
      }
    } else if (col.kind !== KIND_BOOL) {
      throw new TypeError(`column \`${col.name}\` is not a bool`);
    }
    const b = this._u8[rowByte + col.byteOffset];
    if (b !== 0 && b !== 1) {
      throw new TypeError(`row ${row} field \`${col.name}\`: invalid bool tag ${b}`);
    }
    return b === 1;
  }

  getString(row, colIndex) {
    this._checkRow(row);
    const col = this.layout.columns[colIndex];
    if (col.kind === KIND_OPT_STRING) {
      if (!isPresent(this._u8, row * this.rowStride, this.layout.presenceOffset, col.optBit)) {
        return null;
      }
    } else if (col.kind !== KIND_STRING) {
      throw new TypeError(`column \`${col.name}\` is not a string`);
    }
    this._ensurePool();
    const u32Idx = row * this._strideU32 + (col.byteOffset >> 2);
    const off = this._u32[u32Idx];
    const len = this._u32[u32Idx + 1];
    const end = off + len;
    if (this.utf16Offsets) {
      if (end > this._decodedPool.length) {
        throw new RangeError(`row ${row} field \`${col.name}\`: UTF-16 string slice out of bounds`);
      }
      // Reject slices splitting a UTF-16 surrogate pair.
      if (len > 0) {
        const first = this._decodedPool.charCodeAt(off);
        const last = this._decodedPool.charCodeAt(end - 1);
        if ((first >= 0xdc00 && first <= 0xdfff) || (last >= 0xd800 && last <= 0xdbff)) {
          throw new TypeError(`row ${row} field \`${col.name}\`: UTF-16 slice splits surrogate pair`);
        }
      }
      return this._decodedPool.slice(off, end);
    }
    if (end > this._poolBytes.length) {
      throw new RangeError(`row ${row} field \`${col.name}\`: UTF-8 string slice out of bounds`);
    }
    return fatalDecoder.decode(this._poolBytes.subarray(off, end));
  }

  getField(row, colIndex) {
    const col = this.layout.columns[colIndex];
    switch (col.kind) {
      case KIND_NUMBER:
      case KIND_OPT_NUMBER:
        return this.getNumber(row, colIndex);
      case KIND_BOOL:
      case KIND_OPT_BOOL:
        return this.getBool(row, colIndex);
      case KIND_STRING:
      case KIND_OPT_STRING:
        return this.getString(row, colIndex);
      case KIND_UNIT:
        this._checkRow(row);
        return null;
    }
  }

  rowObject(row) {
    this._checkRow(row);
    const cols = this.layout.columns;
    const obj = {};
    for (let c = 0; c < cols.length; c++) {
      const val = this.getField(row, c);
      if (this.layout.hasProtoField && cols[c].name === '__proto__') {
        Object.defineProperty(obj, '__proto__', { value: val, enumerable: true, writable: true, configurable: true });
      } else {
        obj[cols[c].name] = val;
      }
    }
    return obj;
  }
}

/**
 * Decode a `TypedSlab` v1 buffer into an array of plain JS objects in declared field order.
 * Validates the entire UTF-8 string pool once and decodes strings in a single batched pass.
 */
export function decodeSlabObjects(buffer, layout, byteOffset = 0, byteLength = buffer.byteLength - byteOffset) {
  const view = new TypedSlabView(buffer, layout, byteOffset, byteLength);
  // Eagerly validate pool UTF-8 even if there are no string columns or 0 rows with stray bytes.
  view._ensurePool();
  const out = new Array(view.rowCount);
  for (let r = 0; r < view.rowCount; r++) {
    out[r] = view.rowObject(r);
  }
  return out;
}

function writeUtf8Fast(str, dst, offset) {
  const n = str.length;
  for (let i = 0; i < n; i++) {
    const c = str.charCodeAt(i);
    if (c >= 0x80) {
      const res = textEncoder.encodeInto(str, dst.subarray(offset));
      if (res.read !== n) {
        throw new RangeError('TypedSlab destination buffer too small for UTF-8 string pool');
      }
      return res.written;
    }
    if (offset + i >= dst.length) {
      throw new RangeError('TypedSlab destination buffer too small for string pool');
    }
    dst[offset + i] = c;
  }
  return n;
}

function measureUtf8MaxBytes(rows, layout) {
  let maxStrBytes = 0;
  const cols = layout.columns;
  for (let r = 0; r < rows.length; r++) {
    const row = rows[r];
    if (!row || typeof row !== 'object' || Array.isArray(row)) {
      throw new TypeError(`row ${r}: expected an object`);
    }
    for (let c = 0; c < cols.length; c++) {
      const k = cols[c].kind;
      if (k === KIND_STRING || k === KIND_OPT_STRING) {
        const v = row[cols[c].name];
        if (typeof v === 'string') {
          maxStrBytes += v.length * 3;
        }
      }
    }
  }
  return SLAB_HEADER_BYTES + rows.length * layout.rowStride + maxStrBytes;
}

/**
 * Encode an array of JS row objects into a `TypedSlab` v1 buffer (`Utf8Bytes` offsets).
 * - If `destBuffer` is provided, writes directly into `destBuffer` at `byteOffset` (must be
 *   8-byte aligned; e.g. `wasmMemory.buffer` scratch region) and returns `totalBytes`.
 * - If `destBuffer` is omitted, allocates and returns a right-sized Transferable `ArrayBuffer`.
 */
export function encodeSlabObjects(rows, layout, destBuffer = null, byteOffset = 0, maxBytes = 0) {
  if (!Array.isArray(rows)) {
    throw new TypeError('encodeSlabObjects expects an array of row objects');
  }
  const allocate = destBuffer === null;
  const neededBound = allocate ? measureUtf8MaxBytes(rows, layout) : maxBytes || destBuffer.byteLength - byteOffset;
  if (!allocate && (byteOffset & 7) !== 0) {
    throw new RangeError('TypedSlab byteOffset must be 8-byte aligned');
  }

  const isSab = !allocate && isSharedBuffer(destBuffer);
  const workBuf = allocate || isSab ? new ArrayBuffer(neededBound) : destBuffer;
  const workOff = allocate || isSab ? 0 : byteOffset;

  const rowCount = rows.length;
  const rowStride = layout.rowStride;
  const poolOffset = SLAB_HEADER_BYTES + rowCount * rowStride;
  if (poolOffset > workBuf.byteLength - workOff) {
    throw new RangeError('TypedSlab destination buffer too small for row table');
  }

  const tableBytes = rowCount * rowStride;
  const u8 = new Uint8Array(workBuf, workOff + SLAB_HEADER_BYTES, tableBytes);
  u8.fill(0);
  const u32 = new Uint32Array(workBuf, workOff + SLAB_HEADER_BYTES, tableBytes >> 2);
  const f64 = new Float64Array(workBuf, workOff + SLAB_HEADER_BYTES, tableBytes >> 3);
  const poolU8 = new Uint8Array(workBuf, workOff + poolOffset, workBuf.byteLength - workOff - poolOffset);

  const cols = layout.columns;
  const strideU32 = rowStride >> 2;
  const strideF64 = rowStride >> 3;
  const presOff = layout.presenceOffset;
  let poolCursor = 0;

  for (let r = 0; r < rowCount; r++) {
    const row = rows[r];
    if (!row || typeof row !== 'object' || Array.isArray(row)) {
      throw new TypeError(`row ${r}: expected an object`);
    }
    const rowByte = r * rowStride;
    const rowU32 = r * strideU32;
    const rowF64 = r * strideF64;

    for (let c = 0; c < cols.length; c++) {
      const col = cols[c];
      const v = row[col.name];
      switch (col.kind) {
        case KIND_NUMBER:
          if (typeof v !== 'number' || !Number.isFinite(v)) {
            throw new TypeError(`row ${r} field \`${col.name}\`: expected a finite number`);
          }
          f64[rowF64 + (col.byteOffset >> 3)] = v;
          break;
        case KIND_OPT_NUMBER:
          if (v === null || v === undefined) break;
          if (typeof v !== 'number' || !Number.isFinite(v)) {
            throw new TypeError(`row ${r} field \`${col.name}\`: expected null or finite number`);
          }
          u8[rowByte + presOff + (col.optBit >> 3)] |= 1 << (col.optBit & 7);
          f64[rowF64 + (col.byteOffset >> 3)] = v;
          break;
        case KIND_BOOL:
          if (typeof v !== 'boolean') {
            throw new TypeError(`row ${r} field \`${col.name}\`: expected a bool`);
          }
          u8[rowByte + col.byteOffset] = v ? 1 : 0;
          break;
        case KIND_OPT_BOOL:
          if (v === null || v === undefined) break;
          if (typeof v !== 'boolean') {
            throw new TypeError(`row ${r} field \`${col.name}\`: expected null or bool`);
          }
          u8[rowByte + presOff + (col.optBit >> 3)] |= 1 << (col.optBit & 7);
          u8[rowByte + col.byteOffset] = v ? 1 : 0;
          break;
        case KIND_STRING:
          if (typeof v !== 'string') {
            throw new TypeError(`row ${r} field \`${col.name}\`: expected a string`);
          } {
            const off = poolCursor;
            const written = writeUtf8Fast(v, poolU8, poolCursor);
            poolCursor += written;
            const idx = rowU32 + (col.byteOffset >> 2);
            u32[idx] = off;
            u32[idx + 1] = written;
          }
          break;
        case KIND_OPT_STRING:
          if (v === null || v === undefined) break;
          if (typeof v !== 'string') {
            throw new TypeError(`row ${r} field \`${col.name}\`: expected null or string`);
          } {
            u8[rowByte + presOff + (col.optBit >> 3)] |= 1 << (col.optBit & 7);
            const off = poolCursor;
            const written = writeUtf8Fast(v, poolU8, poolCursor);
            poolCursor += written;
            const idx = rowU32 + (col.byteOffset >> 2);
            u32[idx] = off;
            u32[idx + 1] = written;
          }
          break;
        case KIND_UNIT:
          if (v !== null && v !== undefined) {
            throw new TypeError(`row ${r} field \`${col.name}\`: expected null for unit`);
          }
          break;
      }
    }
  }

  const totalBytes = poolOffset + poolCursor;
  const hdr = new Uint32Array(workBuf, workOff, 8);
  hdr[0] = SLAB_MAGIC;
  hdr[1] = 0; // UTF-8 byte offsets
  hdr[2] = rowCount;
  hdr[3] = rowStride;
  hdr[4] = cols.length;
  hdr[5] = poolOffset;
  hdr[6] = totalBytes;
  hdr[7] = layout.schemaHash;

  if (allocate) {
    return workBuf.slice(0, totalBytes);
  }
  if (isSab) {
    new Uint8Array(destBuffer, byteOffset, totalBytes).set(new Uint8Array(workBuf, 0, totalBytes));
  }
  return totalBytes;
}

// ============================================================================
// IBSL v1 zero-materialization reader (shared binary slab with ibex-seam).
// ============================================================================

export const IBSL_MAGIC = 0x4c534249; // "IBSL" little-endian
export const IBSL_VERSION = 1;
export const IBSL_HEADER_BYTES = 64;
export const IBSL_DIR_ENTRY_BYTES = 24;
export const IBSL_FLAG_ASCII_ONLY = 1 << 0;
export const IBSL_FLAG_STR_OFFS_UTF16 = 1 << 1;
export const IBSL_FLAG_HAS_NULL_MASK = 1 << 2;

const IBSL_KIND_F64 = 1;
const IBSL_KIND_I64 = 2;
const IBSL_KIND_U32 = 3;
const IBSL_KIND_BOOL = 4;
const IBSL_KIND_STR = 5;

const JS_MAX_SAFE_INT_BIG = 9007199254740991n;
const JS_MIN_SAFE_INT_BIG = -9007199254740991n;

function ibslFieldMeta(kindName) {
  switch (kindName) {
    case 'f64':
      return { kind: IBSL_KIND_F64, align: 8, size: 8 };
    case 'i64':
      return { kind: IBSL_KIND_I64, align: 8, size: 8 };
    case 'u32':
      return { kind: IBSL_KIND_U32, align: 4, size: 4 };
    case 'bool':
      return { kind: IBSL_KIND_BOOL, align: 4, size: 4 };
    case 'str':
      return { kind: IBSL_KIND_STR, align: 4, size: 8 };
    default:
      throw new TypeError(`unsupported IBSL field kind \`${kindName}\``);
  }
}

/**
 * Compile an IBSL v1 positional schema matching `ibex_seam::TypedSlabSchema::new`.
 * `fields` is an array of `{ name, kind: 'f64'|'i64'|'u32'|'bool'|'str', nullable?: boolean }`.
 */
export function compileIbslSchema(schemaId, fields) {
  if (!Array.isArray(fields) || fields.length > 64) {
    throw new TypeError('IBSL schema requires an array of at most 64 fields');
  }
  const idBig = typeof schemaId === 'bigint' ? schemaId : BigInt(schemaId);
  const hasNullMask = fields.some((f) => Boolean(f.nullable));
  let cursor = hasNullMask ? 8 : 0;
  let hasProtoField = false;
  const compiled = new Array(fields.length);

  for (let i = 0; i < fields.length; i++) {
    const f = fields[i];
    if (!f || typeof f.name !== 'string') {
      throw new TypeError(`IBSL field ${i} missing string name`);
    }
    if (f.name === '__proto__') hasProtoField = true;
    const meta = ibslFieldMeta(f.kind);
    cursor = (cursor + (meta.align - 1)) & ~(meta.align - 1);
    compiled[i] = Object.freeze({
      name: f.name,
      kind: meta.kind,
      nullable: Boolean(f.nullable),
      byteOffset: cursor,
    });
    cursor += meta.size;
  }
  const rowStride = Math.max(8, (cursor + 7) & ~7);
  return Object.freeze({
    schemaId: idBig,
    fields: Object.freeze(compiled),
    hasNullMask,
    rowStride,
    hasProtoField,
  });
}

function validateIbslHeader(buffer, byteOffset, byteLength, schema) {
  if ((byteOffset & 7) !== 0) {
    throw new RangeError('IBSL byteOffset must be 8-byte aligned');
  }
  if (byteLength < IBSL_HEADER_BYTES || byteOffset < 0 || byteOffset + byteLength > buffer.byteLength) {
    throw new RangeError('truncated IBSL header');
  }
  const dv = new DataView(buffer, byteOffset, IBSL_HEADER_BYTES);
  const magic = dv.getUint32(0, true);
  if (magic !== IBSL_MAGIC) {
    throw new TypeError(`invalid IBSL magic 0x${magic.toString(16)}`);
  }
  const version = dv.getUint32(4, true);
  if (version !== IBSL_VERSION) {
    throw new TypeError(`unsupported IBSL version ${version}`);
  }
  const schemaId = dv.getBigUint64(8, true);
  if (schemaId !== schema.schemaId) {
    throw new TypeError(`IBSL schemaId mismatch: got ${schemaId}, expected ${schema.schemaId}`);
  }
  const slabId = dv.getBigUint64(16, true);
  const rowCount = dv.getUint32(24, true);
  const rowStride = dv.getUint32(28, true);
  const flags = dv.getUint32(32, true);
  const dirOffset = dv.getUint32(36, true);
  const rowsOffset = dv.getUint32(40, true);
  const poolOffset = dv.getUint32(44, true);
  const poolLen = dv.getUint32(48, true);
  const poolUtf16Len = dv.getUint32(52, true);
  const totalBytesBig = dv.getBigUint64(56, true);

  if ((flags & ~(IBSL_FLAG_ASCII_ONLY | IBSL_FLAG_STR_OFFS_UTF16 | IBSL_FLAG_HAS_NULL_MASK)) !== 0) {
    throw new TypeError(`unsupported IBSL flags 0x${flags.toString(16)}`);
  }
  const hasNullFlag = (flags & IBSL_FLAG_HAS_NULL_MASK) !== 0;
  if (hasNullFlag !== schema.hasNullMask) {
    throw new TypeError('IBSL null-mask flag does not match schema');
  }
  if (rowStride !== schema.rowStride || (rowStride & 7) !== 0) {
    throw new TypeError(`IBSL row stride mismatch: got ${rowStride}, expected ${schema.rowStride}`);
  }
  const totalBytes = Number(totalBytesBig);
  if (totalBytes !== byteLength) {
    throw new RangeError(`IBSL length mismatch: header declares ${totalBytes}, buffer has ${byteLength}`);
  }
  const dirEnd = dirOffset + rowCount * IBSL_DIR_ENTRY_BYTES;
  const rowsEnd = rowsOffset + rowCount * rowStride;
  const poolEnd = poolOffset + poolLen;
  if (
    dirOffset < IBSL_HEADER_BYTES ||
    (dirOffset & 7) !== 0 ||
    (rowsOffset & 7) !== 0 ||
    (poolOffset & 7) !== 0 ||
    dirEnd > rowsOffset ||
    rowsEnd > poolOffset ||
    poolEnd > totalBytes
  ) {
    throw new RangeError('IBSL section bounds invalid or overlapping');
  }
  return {
    slabId,
    rowCount,
    rowStride,
    flags,
    asciiOnly: (flags & IBSL_FLAG_ASCII_ONLY) !== 0,
    utf16Offsets: (flags & IBSL_FLAG_STR_OFFS_UTF16) !== 0,
    dirOffset,
    rowsOffset,
    poolOffset,
    poolLen,
    poolUtf16Len,
    totalBytes,
  };
}

/**
 * Zero-materialization view over an IBSL v1 slab (`ibex_seam::TypedSlab` wire format).
 */
export class IbslSlabView {
  constructor(buffer, schema, byteOffset = 0, byteLength = buffer.byteLength - byteOffset) {
    const meta = validateIbslHeader(buffer, byteOffset, byteLength, schema);
    this.buffer = buffer;
    this.schema = schema;
    this.byteOffset = byteOffset;
    this.slabId = meta.slabId;
    this.rowCount = meta.rowCount;
    this.rowStride = meta.rowStride;
    this.flags = meta.flags;
    this.asciiOnly = meta.asciiOnly;
    this.utf16Offsets = meta.utf16Offsets;
    this.dirOffset = meta.dirOffset;
    this.rowsOffset = meta.rowsOffset;
    this.poolOffset = meta.poolOffset;
    this.poolLen = meta.poolLen;
    this.poolUtf16Len = meta.poolUtf16Len;
    this._dv = new DataView(buffer, byteOffset, meta.totalBytes);
    this._poolBytes = null;
    this._decodedPool = null;
  }

  get length() {
    return this.rowCount;
  }

  _checkRow(row) {
    if (row < 0 || row >= this.rowCount) {
      throw new RangeError(`row index ${row} out of bounds (len ${this.rowCount})`);
    }
  }

  _ensurePool() {
    if (this._decodedPool === null) {
      const poolView = new Uint8Array(this.buffer, this.byteOffset + this.poolOffset, this.poolLen);
      const src = isSharedBuffer(this.buffer) ? poolView.slice() : poolView;
      if (this.asciiOnly) {
        for (let i = 0; i < src.length; i++) {
          if (src[i] >= 0x80) {
            throw new TypeError('IBSL ASCII_ONLY pool contains non-ASCII byte');
          }
        }
      }
      const decoded = fatalDecoder.decode(src);
      if (this.utf16Offsets && decoded.length !== this.poolUtf16Len) {
        throw new RangeError('IBSL UTF-16 pool length does not match header');
      }
      this._poolBytes = src;
      this._decodedPool = decoded;
    }
  }

  rowMeta(row) {
    this._checkRow(row);
    const off = this.dirOffset + row * IBSL_DIR_ENTRY_BYTES;
    return {
      keyHash: this._dv.getBigUint64(off, true),
      rowRev: this._dv.getBigUint64(off + 8, true),
      flags: this._dv.getUint32(off + 16, true),
    };
  }

  isNull(row, fieldIdx) {
    this._checkRow(row);
    if (!this.schema.hasNullMask) return false;
    const mask = this._dv.getBigUint64(this.rowsOffset + row * this.rowStride, true);
    return (mask & (1n << BigInt(fieldIdx))) !== 0n;
  }

  getField(row, fieldIdx) {
    this._checkRow(row);
    const f = this.schema.fields[fieldIdx];
    if (!f) {
      throw new RangeError(`field index ${fieldIdx} out of bounds`);
    }
    if (this.isNull(row, fieldIdx)) return null;
    const off = this.rowsOffset + row * this.rowStride + f.byteOffset;
    switch (f.kind) {
      case IBSL_KIND_F64: {
        const n = this._dv.getFloat64(off, true);
        if (!Number.isFinite(n)) {
          throw new TypeError(`row ${row} field \`${f.name}\`: non-finite f64`);
        }
        return n;
      }
      case IBSL_KIND_I64: {
        const v = this._dv.getBigInt64(off, true);
        if (v < JS_MIN_SAFE_INT_BIG || v > JS_MAX_SAFE_INT_BIG) {
          throw new RangeError(`row ${row} field \`${f.name}\`: i64 outside JS safe integer range`);
        }
        return Number(v);
      }
      case IBSL_KIND_U32:
        return this._dv.getUint32(off, true);
      case IBSL_KIND_BOOL: {
        const b = this._dv.getUint32(off, true);
        if (b !== 0 && b !== 1) {
          throw new TypeError(`row ${row} field \`${f.name}\`: invalid bool tag ${b}`);
        }
        return b === 1;
      }
      case IBSL_KIND_STR: {
        this._ensurePool();
        const sOff = this._dv.getUint32(off, true);
        const sLen = this._dv.getUint32(off + 4, true);
        const sEnd = sOff + sLen;
        if (this.utf16Offsets || this.asciiOnly) {
          if (sEnd > this._decodedPool.length) {
            throw new RangeError(`row ${row} field \`${f.name}\`: UTF-16 string slice out of bounds`);
          }
          if (sLen > 0) {
            const first = this._decodedPool.charCodeAt(sOff);
            const last = this._decodedPool.charCodeAt(sEnd - 1);
            if ((first >= 0xdc00 && first <= 0xdfff) || (last >= 0xd800 && last <= 0xdbff)) {
              throw new TypeError(`row ${row} field \`${f.name}\`: UTF-16 slice splits surrogate pair`);
            }
          }
          return this._decodedPool.slice(sOff, sEnd);
        }
        if (sEnd > this._poolBytes.length) {
          throw new RangeError(`row ${row} field \`${f.name}\`: UTF-8 string slice out of bounds`);
        }
        return fatalDecoder.decode(this._poolBytes.subarray(sOff, sEnd));
      }
    }
  }

  rowObject(row) {
    this._checkRow(row);
    const fields = this.schema.fields;
    const obj = {};
    for (let i = 0; i < fields.length; i++) {
      const val = this.getField(row, i);
      if (this.schema.hasProtoField && fields[i].name === '__proto__') {
        Object.defineProperty(obj, '__proto__', { value: val, enumerable: true, writable: true, configurable: true });
      } else {
        obj[fields[i].name] = val;
      }
    }
    return obj;
  }
}

export function decodeIbslObjects(buffer, schema, byteOffset = 0, byteLength = buffer.byteLength - byteOffset) {
  const view = new IbslSlabView(buffer, schema, byteOffset, byteLength);
  view._ensurePool();
  const out = new Array(view.rowCount);
  for (let r = 0; r < view.rowCount; r++) {
    out[r] = view.rowObject(r);
  }
  return out;
}
