import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { readFile } from 'node:fs/promises';
import { describe, test } from 'bun:test';
import { decodeRefusal } from '../refusal.mjs';

const FIXTURE = JSON.parse(await readFile('game/web/tests/float-fixture.json', 'utf8'));
const MASK64 = 0xffffffffffffffffn;
const TABLE_DBG = { E9999: { template: '{x:?}', arguments: ['x'] } };
const TABLE_DSP = { E9999: { template: '{x}', arguments: ['x'] } };

function splitmix64(state) {
  const next = (state + 0x9e3779b97f4a7c15n) & MASK64;
  let z = next;
  z = ((z ^ (z >> 30n)) * 0xbf58476d1ce4e5b9n) & MASK64;
  z = ((z ^ (z >> 27n)) * 0x94d049bb133111ebn) & MASK64;
  return [next, (z ^ (z >> 31n)) & MASK64];
}

function powersOfTwoF32() {
  const out = [];
  for (const sign of [0, 0x80000000]) {
    for (let shift = 0; shift < 23; shift++) {
      const base = (1 << shift) >>> 0;
      out.push((sign | (base - 1)) >>> 0, (sign | base) >>> 0, (sign | (base + 1)) >>> 0);
    }
    for (let exp = 1; exp <= 254; exp++) {
      const base = (exp << 23) >>> 0;
      out.push((sign | (base - 1)) >>> 0, (sign | base) >>> 0, (sign | (base + 1)) >>> 0);
    }
  }
  return out;
}

function powersOfTwoF64() {
  const out = [];
  for (const sign of [0n, 0x8000000000000000n]) {
    for (let shift = 0n; shift < 52n; shift++) {
      const base = 1n << shift;
      out.push(sign | (base - 1n), sign | base, sign | (base + 1n));
    }
    for (let exp = 1n; exp <= 2046n; exp++) {
      const base = exp << 52n;
      out.push(sign | (base - 1n), sign | base, sign | (base + 1n));
    }
  }
  return out;
}

// Decodes a float through the real sidecar wire path (`decodeRefusal`).
const wire32 = new Uint8Array(1 + 5 + 1 + 4);
wire32.set([0, 0x45, 0x39, 0x39, 0x39, 0x39, 2]);
const view32 = new DataView(wire32.buffer);
const wire64 = new Uint8Array(1 + 5 + 1 + 8);
wire64.set([0, 0x45, 0x39, 0x39, 0x39, 0x39, 7]);
const view64 = new DataView(wire64.buffer);

function renderSidecar(bits, f32, dbg) {
  if (f32) {
    view32.setUint32(7, Number(bits), true);
    return decodeRefusal(wire32, dbg ? TABLE_DBG : TABLE_DSP);
  }
  view64.setBigUint64(7, BigInt(bits), true);
  return decodeRefusal(wire64, dbg ? TABLE_DBG : TABLE_DSP);
}

// Seeded legacy formatters that the differential check must refuse.
const scratch = new ArrayBuffer(8);
const scratchView = new DataView(scratch);

function renderLegacySearch(bits, f32, dbg) {
  let v;
  if (f32) {
    scratchView.setUint32(0, Number(bits), true);
    v = scratchView.getFloat32(0, true);
  } else {
    scratchView.setBigUint64(0, BigInt(bits), true);
    v = scratchView.getFloat64(0, true);
  }
  if (!Number.isFinite(v)) return Number.isNaN(v) ? 'NaN' : v < 0 ? '-inf' : 'inf';
  if (v === 0) return (Object.is(v, -0) ? '-' : '') + (dbg ? '0.0' : '0');
  let s = String(v);
  if (f32) {
    s = v.toPrecision(9);
    for (let d = 1; d < 9; d++) if (Math.fround(Number(v.toPrecision(d))) === v) { s = v.toPrecision(d); break; }
  }
  const [m, e = '0'] = s.split('e'), neg = m[0] === '-' ? '-' : '', p = m.replace('-', '').split('.');
  const raw = p.join(''), lead = raw.search(/[1-9]/), dig = raw.slice(lead).replace(/0+$/, '');
  const exp = +e + p[0].length - 1 - lead, abs = Math.abs(v);
  if (dbg && (abs < (f32 ? Math.fround(1e-4) : 1e-4) || abs >= (f32 ? Math.fround(1e16) : 1e16))) {
    return `${neg}${dig.length > 1 ? `${dig[0]}.${dig.slice(1)}` : dig}e${exp}`;
  }
  const pt = exp + 1;
  const r = pt <= 0 ? '0.' + '0'.repeat(-pt) + dig : pt >= dig.length ? dig + '0'.repeat(pt - dig.length) : dig.slice(0, pt) + '.' + dig.slice(pt);
  return neg + (dbg && !r.includes('.') ? r + '.0' : r);
}

function checkDifferential(render, fixture, { includeBulk = true } = {}) {
  const failures = [];
  for (const row of fixture.named_f32) {
    const bits = Number(row.bits);
    const dbg = render(bits, true, true);
    const dsp = render(bits, true, false);
    if (dbg !== row.debug) failures.push(`f32 ${row.label} (${row.bits}) Debug: got ${dbg}, want ${row.debug}`);
    if (dsp !== row.display) failures.push(`f32 ${row.label} (${row.bits}) Display: got ${dsp}, want ${row.display}`);
  }
  for (const row of fixture.named_f64) {
    const bits = BigInt(row.bits);
    const dbg = render(bits, false, true);
    const dsp = render(bits, false, false);
    if (dbg !== row.debug) failures.push(`f64 ${row.label} (${row.bits}) Debug: got ${dbg}, want ${row.debug}`);
    if (dsp !== row.display) failures.push(`f64 ${row.label} (${row.bits}) Display: got ${dsp}, want ${row.display}`);
  }

  const p32 = powersOfTwoF32();
  assert.equal(p32.length, fixture.powers_of_two.f32.count);
  const hP32 = createHash('sha256');
  for (const bits of p32) {
    hP32.update(`${bits.toString(16).padStart(8, '0')}\t${render(bits, true, true)}\t${render(bits, true, false)}\n`);
  }
  if (hP32.digest('hex') !== fixture.powers_of_two.f32.sha256) {
    failures.push('f32 powers-of-two digest differs from compiler');
  }

  const p64 = powersOfTwoF64();
  assert.equal(p64.length, fixture.powers_of_two.f64.count);
  const hP64 = createHash('sha256');
  for (const bits of p64) {
    hP64.update(`${bits.toString(16).padStart(16, '0')}\t${render(bits, false, true)}\t${render(bits, false, false)}\n`);
  }
  if (hP64.digest('hex') !== fixture.powers_of_two.f64.sha256) {
    failures.push('f64 powers-of-two digest differs from compiler');
  }

  if (includeBulk) {
    let s32 = BigInt(fixture.bulk.f32.seed);
    const hB32 = createHash('sha256');
    for (let i = 0; i < fixture.bulk.f32.count; i++) {
      let raw;
      [s32, raw] = splitmix64(s32);
      const bits = Number(raw & 0xffffffffn);
      hB32.update(`${bits.toString(16).padStart(8, '0')}\t${render(bits, true, true)}\t${render(bits, true, false)}\n`);
    }
    if (hB32.digest('hex') !== fixture.bulk.f32.sha256) {
      failures.push(`f32 bulk (${fixture.bulk.f32.count}) digest differs from compiler`);
    }

    let s64 = BigInt(fixture.bulk.f64.seed);
    const hB64 = createHash('sha256');
    for (let i = 0; i < fixture.bulk.f64.count; i++) {
      let bits;
      [s64, bits] = splitmix64(s64);
      hB64.update(`${bits.toString(16).padStart(16, '0')}\t${render(bits, false, true)}\t${render(bits, false, false)}\n`);
    }
    if (hB64.digest('hex') !== fixture.bulk.f64.sha256) {
      failures.push(`f64 bulk (${fixture.bulk.f64.count}) digest differs from compiler`);
    }
  }
  return failures;
}

describe('sidecar float formatting matches Rust Debug and Display', () => {
  test('matches compiler across named cases, all powers of two with neighbours, and 200,000 generated patterns', () => {
    const failures = checkDifferential(renderSidecar, FIXTURE, { includeBulk: true });
    assert.deepEqual(failures, []);
  }, 120_000);

  test('refuses seeded precision-search f32 formatter', () => {
    const seededPrecisionSearch = (bits, f32, dbg) =>
      f32 ? renderLegacySearch(bits, true, dbg) : renderSidecar(bits, false, dbg);
    const failures = checkDifferential(seededPrecisionSearch, FIXTURE, { includeBulk: true });
    assert(failures.some(f => f.includes('0x0f800000')), `expected 0x0f800000 mismatch, got: ${failures.join('\n')}`);
    assert(failures.some(f => f.includes('0x6b000000')), `expected 0x6b000000 mismatch, got: ${failures.join('\n')}`);
    assert(failures.some(f => f.includes('0x6c800000')), `expected 0x6c800000 mismatch, got: ${failures.join('\n')}`);
    assert(failures.some(f => f.includes('f32 powers-of-two digest')), `expected f32 powers-of-two digest mismatch`);
  }, 120_000);

  test('refuses seeded String(v) f64 formatter', () => {
    const seededStringF64 = (bits, f32, dbg) =>
      f32 ? renderSidecar(bits, true, dbg) : renderLegacySearch(bits, false, dbg);
    const failures = checkDifferential(seededStringF64, FIXTURE, { includeBulk: true });
    assert(failures.some(f => f.includes('0x3ff0000800000000')), `expected 1.00000762939453125 mismatch, got: ${failures.join('\n')}`);
    assert(failures.some(f => f.includes('f64 powers-of-two digest')), `expected f64 powers-of-two digest mismatch`);
    assert(failures.some(f => f.includes('f64 bulk')), `expected f64 bulk digest mismatch`);
  }, 120_000);
});
