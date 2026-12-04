import { describe, expect, test } from 'bun:test';
import {
  FLAG_STR_OFFS_UTF16,
  SLAB_HEADER_BYTES,
  SLAB_MAGIC,
  TypedSlabView,
  compileSlabLayout,
  decodeSlabObjects,
  encodeSlabObjects,
} from './typed-slab.js';

const MESSAGE_DESCRIPTOR = {
  id: 'n',
  channelId: 'n',
  authorName: 's',
  text: 's',
  pinned: 'b',
  editedAt: ['?', 'n'],
  badge: ['?', 's'],
  muted: ['?', 'b'],
  marker: 'u',
};

const SAMPLE_ROWS = [
  {
    id: 1001,
    channelId: 7,
    authorName: 'author_1',
    text: 'Hello café 🚀 日本語!',
    pinned: true,
    editedAt: 1735689645000,
    badge: 'mod ✅',
    muted: false,
    marker: null,
  },
  {
    id: 1002,
    channelId: 7,
    authorName: 'author_2',
    text: 'Plain ASCII reply',
    pinned: false,
    editedAt: null,
    badge: null,
    muted: null,
    marker: null,
  },
  {
    id: 1003,
    channelId: 12,
    authorName: '',
    text: '🚀',
    pinned: true,
    editedAt: 0,
    badge: '',
    muted: true,
    marker: null,
  },
];

describe('TypedSlab v1 (LLP 1208 D6)', () => {
  test('layout compilation matches Rust SlabLayout bit-for-bit', () => {
    const layout = compileSlabLayout(MESSAGE_DESCRIPTOR);
    expect(layout.rowStride).toBe(56);
    expect(layout.presenceOffset).toBe(50);
    expect(layout.optCount).toBe(3);
    // Exact FNV-1a digest shared with js/value/tests/it/slab.rs (P11).
    expect(layout.schemaHash).toBe(0x1517ec8d);
    expect(layout.columns.map((c) => [c.name, c.byteOffset, c.optBit])).toEqual([
      ['id', 0, -1],
      ['channelId', 8, -1],
      ['authorName', 24, -1],
      ['text', 32, -1],
      ['pinned', 48, -1],
      ['editedAt', 16, 0],
      ['badge', 40, 1],
      ['muted', 49, 2],
      ['marker', 0, -1],
    ]);
  });

  test('binary wire format matches Rust exact_js_value::slab byte-for-byte', () => {
    const layout = compileSlabLayout(MESSAGE_DESCRIPTOR);
    const expectedUtf8Hex =
      '314c535400000000030000003800000009000000c80000000f0100008dec1715' +
      '0000000000488f400000000000001c400080bca2f24179420000000008000000' +
      '080000001b000000230000000700000001000700000000000000000000508f40' +
      '0000000000001c4000000000000000002a000000080000003200000011000000' +
      '000000000000000000000000000000000000000000588f400000000000002840' +
      '0000000000000000430000000000000043000000040000004700000000000000' +
      '0101070000000000617574686f725f3148656c6c6f20636166c3a920f09f9a80' +
      '20e697a5e69cace8aa9e216d6f6420e29c85617574686f725f32506c61696e20' +
      '4153434949207265706c79f09f9a80';
    const expectedUtf16Hex =
      '314c535401000000030000003800000009000000c80000000f0100008dec1715' +
      '0000000000488f400000000000001c400080bca2f24179420000000008000000' +
      '08000000120000001a0000000500000001000700000000000000000000508f40' +
      '0000000000001c4000000000000000001f000000080000002700000011000000' +
      '000000000000000000000000000000000000000000588f400000000000002840' +
      '0000000000000000380000000000000038000000020000003a00000000000000' +
      '0101070000000000617574686f725f3148656c6c6f20636166c3a920f09f9a80' +
      '20e697a5e69cace8aa9e216d6f6420e29c85617574686f725f32506c61696e20' +
      '4153434949207265706c79f09f9a80';

    const utf8Bytes = new Uint8Array(encodeSlabObjects(SAMPLE_ROWS, layout));
    expect(Buffer.from(utf8Bytes).toString('hex')).toBe(expectedUtf8Hex);

    const rustUtf16Buf = Uint8Array.from(Buffer.from(expectedUtf16Hex, 'hex')).buffer;
    expect(decodeSlabObjects(rustUtf16Buf, layout)).toEqual(SAMPLE_ROWS);
  });

  test('round-trips UTF-8 slabs, UTF-16 Rust->Web slabs, zero-alloc views, and wasm-style linear memory', () => {
    const layout = compileSlabLayout(MESSAGE_DESCRIPTOR);

    // 1. Allocate Transferable ArrayBuffer (JS -> Rust wire format)
    const buf = encodeSlabObjects(SAMPLE_ROWS, layout);
    const hdr = new Uint32Array(buf, 0, 8);
    expect(hdr[0]).toBe(SLAB_MAGIC);
    expect(hdr[1]).toBe(0);
    expect(hdr[2]).toBe(3);
    expect(hdr[3]).toBe(56);
    expect(hdr[7]).toBe(layout.schemaHash);

    const view = new TypedSlabView(buf, layout);
    expect(view.length).toBe(3);
    expect(view.getNumber(0, 0)).toBe(1001);
    expect(view.getString(0, 3)).toBe('Hello café 🚀 日本語!');
    expect(view.getString(0, 6)).toBe('mod ✅');
    expect(view.getBool(0, 7)).toBe(false);
    expect(view.getNumber(1, 5)).toBeNull();
    expect(view.getString(1, 6)).toBeNull();
    expect(view.getBool(1, 7)).toBeNull();
    expect(view.getString(2, 2)).toBe('');
    expect(view.getString(2, 3)).toBe('🚀');
    expect(decodeSlabObjects(buf, layout)).toEqual(SAMPLE_ROWS);

    // 2. Write directly into an 8-byte-aligned offset inside a simulated wasmMemory.buffer
    const wasmMem = new ArrayBuffer(4096);
    const offset = 128;
    const written = encodeSlabObjects(SAMPLE_ROWS, layout, wasmMem, offset, 2048);
    expect(written).toBe(buf.byteLength);
    expect(decodeSlabObjects(wasmMem, layout, offset, written)).toEqual(SAMPLE_ROWS);

    // 3. Verify Rust -> Web UTF-16 code-unit offset mode (single batched TextDecoder.decode + .slice)
    const utf16Buf = buildUtf16OffsetSlab(SAMPLE_ROWS, layout);
    expect(new Uint32Array(utf16Buf, 0, 8)[1]).toBe(FLAG_STR_OFFS_UTF16);
    expect(decodeSlabObjects(utf16Buf, layout)).toEqual(SAMPLE_ROWS);
  });

  test('handles empty 0-row slabs and 4,096-row batches', () => {
    const layout = compileSlabLayout(MESSAGE_DESCRIPTOR);
    const empty = encodeSlabObjects([], layout);
    expect(empty.byteLength).toBe(SLAB_HEADER_BYTES);
    expect(decodeSlabObjects(empty, layout)).toEqual([]);

    const rows = [];
    for (let i = 0; i < 4096; i++) {
      rows.push({
        id: i,
        channelId: i % 16,
        authorName: `user_${i % 100}`,
        text: i % 7 === 0 ? 'emoji 🚀 café' : 'plain ascii payload',
        pinned: (i & 1) === 0,
        editedAt: i % 3 === 0 ? i + 0.5 : null,
        badge: i % 5 === 0 ? 'vip' : null,
        muted: (i & 2) !== 0,
        marker: null,
      });
    }
    const big = encodeSlabObjects(rows, layout);
    expect(decodeSlabObjects(big, layout)).toEqual(rows);
  });

  test('refuses nested descriptors and all seeded header/payload corruptions', () => {
    expect(() => compileSlabLayout({ tags: ['[', 's'] })).toThrow(TypeError);
    expect(() => compileSlabLayout('n')).toThrow(TypeError);

    const layout = compileSlabLayout(MESSAGE_DESCRIPTOR);
    const badNaN = [{ ...SAMPLE_ROWS[0], id: Number.NaN }];
    expect(() => encodeSlabObjects(badNaN, layout)).toThrow(TypeError);

    const valid = new Uint8Array(encodeSlabObjects(SAMPLE_ROWS, layout));

    // Seeded 1: bad magic
    const badMagic = valid.slice();
    badMagic[0] ^= 0xff;
    expect(() => decodeSlabObjects(badMagic.buffer, layout)).toThrow(TypeError);

    // Seeded 2: unknown flags bit
    const badFlags = valid.slice();
    new DataView(badFlags.buffer).setUint32(4, 2, true);
    expect(() => decodeSlabObjects(badFlags.buffer, layout)).toThrow(TypeError);

    // Seeded 3: schema hash mismatch
    const badHash = valid.slice();
    badHash[28] ^= 1;
    expect(() => decodeSlabObjects(badHash.buffer, layout)).toThrow(TypeError);

    // Seeded 4: truncated buffer
    expect(() => decodeSlabObjects(valid.slice(0, valid.length - 1).buffer, layout)).toThrow(RangeError);
    expect(() => decodeSlabObjects(valid.slice(0, 12).buffer, layout)).toThrow(RangeError);

    // Seeded 5: non-finite number injected into row slot
    const badNum = valid.slice();
    new DataView(badNum.buffer).setFloat64(SLAB_HEADER_BYTES, Number.POSITIVE_INFINITY, true);
    expect(() => decodeSlabObjects(badNum.buffer, layout)).toThrow(TypeError);

    // Seeded 6: invalid bool tag (2)
    const badBool = valid.slice();
    badBool[SLAB_HEADER_BYTES + 48] = 2;
    expect(() => decodeSlabObjects(badBool.buffer, layout)).toThrow(TypeError);

    // Seeded 7: out-of-bounds string slice
    const badSlice = valid.slice();
    new DataView(badSlice.buffer).setUint32(SLAB_HEADER_BYTES + 36, 999999, true);
    expect(() => decodeSlabObjects(badSlice.buffer, layout)).toThrow(RangeError);

    // Seeded 8: invalid UTF-8 byte in string pool
    const badUtf8 = valid.slice();
    badUtf8[badUtf8.length - 1] = 0xff;
    expect(() => decodeSlabObjects(badUtf8.buffer, layout)).toThrow();

    // Seeded 9: UTF-16 slice splitting a surrogate pair ("🚀")
    const badSurrogate = new Uint8Array(buildUtf16OffsetSlab(SAMPLE_ROWS, layout));
    const row2TextLenOff = SLAB_HEADER_BYTES + 2 * layout.rowStride + 36;
    new DataView(badSurrogate.buffer).setUint32(row2TextLenOff, 1, true);
    expect(() => decodeSlabObjects(badSurrogate.buffer, layout)).toThrow(TypeError);
  });
});

// Helper mirroring Rust's `encode_rows(..., Utf16CodeUnits)` to test UTF-16 offset decoding.
function buildUtf16OffsetSlab(rows, layout) {
  const utf8Buf = encodeSlabObjects(rows, layout);
  const out = new Uint8Array(utf8Buf).slice();
  const dv = new DataView(out.buffer);
  dv.setUint32(4, FLAG_STR_OFFS_UTF16, true);
  let u16Cursor = 0;
  for (let r = 0; r < rows.length; r++) {
    const row = rows[r];
    const rowBase = SLAB_HEADER_BYTES + r * layout.rowStride;
    for (const col of layout.columns) {
      if (col.kind === 3 || col.kind === 7) {
        const s = row[col.name];
        if (s === null || s === undefined) continue;
        dv.setUint32(rowBase + col.byteOffset, u16Cursor, true);
        dv.setUint32(rowBase + col.byteOffset + 4, s.length, true);
        u16Cursor += s.length;
      }
    }
  }
  return out.buffer;
}
