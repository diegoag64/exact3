import assert from 'node:assert/strict';
import { mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { brotliCompressSync, gzipSync } from 'node:zlib';
import { describe, test } from 'bun:test';
import {
  refusalTable,
  assertKindCeilings,
  assertNoRefusalSentences,
  assertOneCallDriver,
  functionKind,
  verifyByteTable,
} from '../build.mjs';

describe('delivery byte table', () => {
  test('refuses zero or two session call drivers', () => {
    assert.doesNotThrow(() => assertOneCallDriver(['<exact_game_web::Session>::call_driver']));
    assert.throws(() => assertOneCallDriver([]), /one Session call driver/);
    assert.throws(() => assertOneCallDriver(['<exact_game_web::Session>::call_driver', '<exact_game_web::Session>::call_driver']), /one Session call driver/);
  });

  test('refuses a seeded ordered-map body over its ceiling', () => {
    assert.doesNotThrow(() => assertKindCeilings({ 'ordered map': { bytes: 12_000 } }));
    assert.throws(
      () => assertKindCeilings({ 'ordered map': { bytes: 12_001 } }),
      /ordered map function bodies are 12001 bytes; the ceiling is 12000/,
    );
  });

  test('refuses a seeded slice-sort body over its ceiling', () => {
    assert.doesNotThrow(() => assertKindCeilings({ 'slice sort': { bytes: 9_000 } }));
    assert.throws(
      () => assertKindCeilings({ 'slice sort': { bytes: 9_001 } }),
      /slice sort function bodies are 9001 bytes; the ceiling is 9000/,
    );
  });

  test('refuses a seeded float-formatting body in a delivery', () => {
    assert.doesNotThrow(() => assertKindCeilings({ 'float formatting': { bytes: 0 } }));
    assert.throws(
      () => assertKindCeilings({ 'float formatting': { bytes: 1 } }),
      /float formatting function bodies are 1 bytes; the ceiling is 0/,
    );
  });

  test('classifies a generic by its defining path', () => {
    assert.equal(functionKind('alloc::collections::btree::map::BTreeMap<u32, u32>::insert'), 'ordered map');
    assert.equal(functionKind('core::slice::sort::stable::driftsort_main<u32>'), 'slice sort');
    assert.equal(functionKind('core::num::imp::flt2dec::strategy::dragon::format_shortest'), 'float formatting');
    assert.equal(functionKind('exact_game_render_core::renderer::Renderer::frame'), 'exact-game-render-core');
    assert.equal(functionKind('alloc::vec::Vec<u32>::push'), 'standard generics');
  });

  test('refuses a seeded total that differs from the files on disk', async () => {
    const root = await mkdtemp(join(tmpdir(), 'exact-game-bytes-'));
    try {
      const body = Buffer.from('delivery bytes');
      await writeFile(join(root, 'fixture.wasm'), body);
      const file = { file: 'fixture.wasm', raw: body.length, gzip: gzipSync(body).length, brotli: brotliCompressSync(body).length };
      const table = { files: [file], total: { raw: file.raw, gzip: file.gzip, brotli: file.brotli } };
      await verifyByteTable(root, table);
      await assert.rejects(
        verifyByteTable(root, { ...table, total: { ...table.total, gzip: table.total.gzip + 1 } }),
        /byte table total differs/,
      );
    } finally {
      await rm(root, { recursive: true });
    }
  });
});

test('all three refusal tables parse every declaration and refuse missing or duplicate codes', async () => {
  const webSource = await readFile('game/web/src/refusal.rs', 'utf8');
  const d2Source = await readFile('game/2d/src/refusal.rs', 'utf8');
  const renderSource = await readFile('game/render-core/src/refusal.rs', 'utf8');
  const webTable = refusalTable(webSource, 52);
  const d2Table = refusalTable(d2Source, 14);
  const renderTable = refusalTable(renderSource, 50);
  assert.deepEqual(d2Table.E0200.arguments, ['w', 'h', 'expected', 'actual']);
  assert.equal(d2Table.E0213.template, 'Order::Y received non-finite y ({y}): keep world positions finite');
  assert.match(renderTable.E0220.template, /Registrar::pose_order/);
  assert.match(renderTable.E0246.template, /draw a range inside the geometry registered/);
  assert.equal(webTable.E0002.template, 'refusal receipt exceeded 1,024 bytes; fix: see the console or reproduce in a development build');
  assert.equal(webTable.E0130.template, '`{name}` and `{other}` have one id; give one a `#[data(name = "…")]` of its own');
  assert.throws(() => refusalTable(d2Source.replace('E0213', 'E99999'), 14), /expected 14 refusals/);
  assert.throws(() => refusalTable(d2Source.replace('E0213', 'E0212'), 14), /unique/);
  assert.throws(() => refusalTable(renderSource.replace('E0221', 'E0220'), 50), /unique/);
});

test('typed refusal receipts decode integers, signed, hex, nested, formats, text and shortest floats', async () => {
  const { decodeRefusal } = await import('../refusal.mjs');
  const table = {
    ...refusalTable(await readFile('game/web/src/refusal.rs', 'utf8'), 52),
    ...refusalTable(await readFile('game/2d/src/refusal.rs', 'utf8'), 14),
    ...refusalTable(await readFile('game/render-core/src/refusal.rs', 'utf8'), 50),
  };
  const body = (code, args) => {
    const chunks = [Buffer.from(code)];
    for (const [tag, value] of args) {
      chunks.push(Buffer.from([tag]));
      if (tag === 1 || tag === 4) {
        const bytes = Buffer.alloc(8);
        if (tag === 1) bytes.writeBigUInt64LE(BigInt(value));
        else bytes.writeBigInt64LE(BigInt(value));
        chunks.push(bytes);
      } else if (tag === 2) {
        const bytes = Buffer.alloc(4);
        bytes.writeFloatLE(value);
        chunks.push(bytes);
      } else if (tag === 3) {
        const len = Buffer.alloc(4);
        len.writeUInt32LE(Buffer.byteLength(value));
        chunks.push(len, Buffer.from(value));
      } else if (tag === 5) {
        chunks.push(body(value[0], value[1]));
      } else if (tag === 6) {
        const len = Buffer.alloc(4);
        len.writeUInt32LE(value.length);
        chunks.push(len, Buffer.from(value));
      }
    }
    return Buffer.concat(chunks);
  };
  const record = (code, args) => Buffer.concat([Buffer.from([0]), body(code, args)]);
  const accept = bytes => assert.equal(decodeRefusal(bytes, table), 'Sprite tint has alpha below 255 with Blend::Opaque: choose Blend::Alpha');
  const good = record('E0204', [[3, 'Sprite tint']]);
  accept(good);
  assert.throws(() => accept(good.subarray(0, 6)), /invalid refusal argument tag/);
  assert.throws(() => accept(record('E0204', [[3, 'Shape fill']])), /Sprite tint/);
  assert.equal(decodeRefusal(record('E0202', [[1, 8], [1, 7]]), table), 'a sprite shows cell 8 of an atlas of 7 cells: name a cell the atlas has');
  for (const [value, sentence] of [[0.1, '0.1'], [-0, '-0'], [Infinity, 'inf'], [-Infinity, '-inf'], [NaN, 'NaN'], [-1e-30, '-0.000000000000000000000000000001']]) {
    assert.equal(decodeRefusal(record('E0205', [[2, value]]), table), `Shape::Circle radius (${sentence}) must be positive`);
  }
  assert.equal(
    decodeRefusal(record('E0114', [[5, ['E0151', [[1, 99], [1, 5]]]]]), table),
    "the save's format is version 99; this build reads 5; fix: load a compatible save",
  );
  assert.equal(
    decodeRefusal(record('E0152', [[1, 0x123n], [1, 0x456n]]), table),
    "the save was made under chance mix 0x0000000000000123; this build's is 0x0000000000000456",
  );
  assert.equal(
    decodeRefusal(record('E0245', [[3, 'probe'], [3, 'color'], [6, [1, 3]], [6, [2]]]), table),
    '`probe` in pass `color` drew geometry of [Float32x2, Float32x4] through a pipeline that reads [Float32x3]: register the pipeline with the geometry\'s layout',
  );
  assert.equal(
    decodeRefusal(record('E0246', [[3, 'probe'], [3, 'color'], [1, 99], [1, 0], [4, -3], [1, 6], [4, 6]]), table),
    '`probe` in pass `color` drew 99 from 0 with base vertex -3 of a geometry of 6 and 6 vertices: draw a range inside the geometry registered',
  );
});

test('delivery wasm contains no refusal sentence markers and refuses a seeded sentence', async () => {
  const fixture = await readFile('game/web/dist/fixture.wasm');
  assertNoRefusalSentences(fixture);
  const probes = await readFile('game/web/dist/check/probes.wasm');
  assertNoRefusalSentences(probes);
  const seeded = Buffer.concat([fixture, Buffer.from("the save's format is version")]);
  assert.throws(() => assertNoRefusalSentences(seeded), /unsupported save version/);
});
