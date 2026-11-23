import { open } from './page.mjs';
import * as runtime from './ring.mjs';
import * as reader from './command-reader.mjs';
import { WebDevice, fixture } from './check/exact_gpu_web.js';
import { testAccess } from './tests/ring-test.mjs';
import { decodeFrame, encodeFrame } from './tests/frame-codec.mjs';
import { terminal } from './encoded.mjs';
const assert = (ok, why) => { if (!ok) throw Error(why); };
const accepted = replies => assert(replies.some(r => r.tag === 0) && !replies.some(r => [1, 6].includes(r.tag)), `frame must commit without faults: ${replies.filter(r => [1, 6].includes(r.tag)).map(r => r.reason)}`);
const handle = index => ({index, generation: 1});
function localToken(d, frame, access = testAccess) {
  const token = Object.freeze({});
  access(d).encoded.set(token, {bytes: encodeFrame(frame), arenaLength: frame.bytes.length, staging: frame.commands.some(c => c.name.startsWith('Create'))});
  return token;
}
export async function destroyCheck(makeRing = () => WebDevice.make(), access = testAccess) {
  const {open: openWeb} = await import('/web/page.mjs'), results = [];
  for (const order of [['Buffer', 'Texture'], ['Texture', 'Buffer']]) {
    const frame = decodeFrame(fixture(1, 0, 0));
    const texture = frame.commands.find(c => c.name === 'CreateTexture');
    const resolve = structuredClone(texture); resolve.handle = handle(100);
    for (const c of frame.commands) if (c.name === 'CreateTexture') c.desc.samples = {name: 'Four'};
    texture.desc.usage = 8;
    const view = frame.commands.find(c => c.name === 'CreateTextureView');
    frame.commands.splice(frame.commands.indexOf(view) + 1, 0, resolve, {name: 'CreateTextureView', handle: handle(100), texture: resolve.handle});
    frame.commands.find(c => c.name === 'CreateRenderPipeline').desc.samples = {name: 'Four'};
    frame.commands.find(c => c.name === 'BeginRenderPass').desc.colors[0].resolve = handle(100);
    const buffer = frame.commands.find(c => c.name === 'SetVertexBuffer').buffer;
    const destroys = order.map(name => ({name: 'Destroy', kind: {name}, handle: name === 'Buffer' ? buffer : texture.handle}));
    frame.commands.splice(frame.commands.findIndex(c => c.name === 'EndRenderPass') + 1, 0, ...destroys);
    frame.commands = frame.commands.filter(c => c.name !== 'Present');
    frame.commands.find(c => c.name === 'ReadTexture').texture = resolve.handle;
    let expected;
    for (const entry of ['wasm', 'bytes', 'encoded']) {
      const d = entry === 'wasm' ? await openWeb() : await makeRing();
      try {
        if (entry === 'encoded') d.submit_encoded(1n, localToken(d, frame, access)); else d.submit(1n, encodeFrame(frame));
        const replies = await terminal(d, 1n); accepted(replies);
        const picture = replies.find(r => r.tag === 2)?.bytes;
        assert(picture?.length === 256 * 256 * 4, 'destroy frame readback');
        const counts = [0, 0, 0];
        for (let i = 0; i < picture.length; i += 4) { assert(picture[i + 2] === 0 && picture[i + 3] === 255, 'destroy picture channels'); counts[picture[i] ? 1 : picture[i + 1] ? 2 : 0]++; }
        assert(String(counts) === '52736,9600,3200', 'destroy retains the drawn picture');
        if (expected) assert(picture.every((v, i) => v === expected[i]), 'destroy picture agrees with wasm'); else expected = picture;
        results.push({order, entry, counts});
      } finally { d.free(); }
    }
  }
  return results;
}
export async function readerAttack(attack, modules = {runtime, reader}, make = open) {
  const d = await make(); let captured, restore = () => {};
  try {
    d.submit_encoded(1n, await d.encode_fixture(1, 15, 0)); accepted(await terminal(d, 1n));
    const token = await d.encode_fixture(1, 16, 1);
    if (attack === 'prototype' && modules.runtime.FrameReader) {
      const p = modules.runtime.FrameReader.prototype, blob = p.blob;
      try { p.blob = function(...args) { captured = this.bytes; return blob.apply(this, args); }; restore = () => { p.blob = blob; }; } catch (e) { assert(e instanceof TypeError, 'prototype patch refuses explicitly'); }
    }
    if (attack === 'dispatch' && modules.reader.commandReaders) {
      const table = modules.reader.commandReaders, tag = decodeFrame(fixture(1, 16, 1)).commands[0].tag, read = table[tag];
      try { table[tag] = function(r, s) { captured = r.bytes; return read(r, s); }; restore = () => { table[tag] = read; }; } catch (e) { assert(e instanceof TypeError, 'dispatch patch refuses explicitly'); }
    }
    d.submit_encoded(2n, token); accepted(await terminal(d, 2n)); restore(); restore = () => {};
    if (captured) {
      const frame = decodeFrame(captured); frame.commands.find(c => c.name === 'Draw').vertices.end = 0;
      captured.set(encodeFrame(frame));
    }
    const draw = GPURenderPassEncoder.prototype.draw, calls = [];
    GPURenderPassEncoder.prototype.draw = function(...args) { calls.push(args); return draw.apply(this, args); };
    try { d.submit_encoded(3n, token); accepted(await terminal(d, 3n)); }
    finally { GPURenderPassEncoder.prototype.draw = draw; }
    assert(calls.length === 1 && calls[0][0] === 6, `${attack} patch changes a resubmitted encoder token`);
    assert(!captured, `${attack} patch captures private encoder bytes`);
    return {attack, vertices: calls[0][0], captured: false};
  } finally { restore(); d.free(); }
}
export async function publicationCheck(excess = false) {
  const readings = [];
  // The bound is exact before running: publication visits = creations, independent of draws.
  for (const draws of [100, 1000]) for (const created of [0, 3]) {
    const d = await WebDevice.make();
    try {
      d.submit_encoded(1n, await d.encode_fixture(1, 15, 0)); accepted(await terminal(d, 1n));
      const frame = decodeFrame(fixture(1, 16, draws)), setup = decodeFrame(fixture(1, 15, 0));
      const pipeline = setup.commands.find(c => c.name === 'CreateRenderPipeline');
      frame.bytes = setup.bytes;
      for (let i = 0; i < created; i++) frame.commands.unshift({...structuredClone(pipeline), handle: handle(100 + i)});
      const access = testAccess(d), finish = access.finish; let visits = 0;
      access.finish = work => {
        if (!work.counted) {
          work.counted = true;
          const commands = work.frame.commands, objects = work.objects;
          commands[Symbol.iterator] = function*() { for (let i = 0; i < this.length; i++) { visits++; yield this[i]; } };
          objects[Symbol.iterator] = function*() {
            for (const [kind, entries] of Map.prototype.entries.call(this)) yield [kind, { *[Symbol.iterator]() { for (const entry of entries) { visits++; yield entry; } } }];
          };
        }
        const result = finish(work);
        if (excess) for (const c of work.frame.commands) void c;
        return result;
      };
      const start = performance.now(); d.submit_encoded(2n, localToken(d, frame)); const replies = await terminal(d, 2n);
      accepted(replies);
      assert(visits === created, `publication visits ${visits} != ${created} creations at ${draws} draws`);
      assert(String(replies.filter(r => r.tag === 3).map(r => r.pipeline)) === (created ? '102,101,100' : ''), 'publication emits each pipeline once in creation order');
      for (let i = 0; i < created; i++) assert(access.objects.get('RenderPipeline').get(100 + i)?.value, 'created handle is published');
      readings.push({draws, created, visits, bound: created, elapsedMs: performance.now() - start});
    } finally { d.free(); }
  }
  return readings;
}
export async function fix2Checks() {
  const results = [];
  for (const [name, check] of [['destroy', destroyCheck], ['reader-prototype', () => readerAttack('prototype')], ['reader-dispatch', () => readerAttack('dispatch')], ['publication', publicationCheck]]) {
    try { results.push({name, status: 'PASS', result: await check()}); }
    catch (e) { results.push({name, status: 'FAIL', reason: e.message}); }
  }
  return results;
}

export async function fix2SeedChecks() {
  const refusals = [];
  for (const seed of ['prototype', 'dispatch', 'destroy-buffer', 'destroy-texture', 'publication']) {
    let reason;
    try {
      if (seed === 'publication') await publicationCheck(true);
      else {
        const runtime = await import(`./fix2-${seed}/ring.mjs`), reader = await import(`./fix2-${seed}/command-reader.mjs`);
        const make = async () => new runtime.RingDevice(await (await navigator.gpu.requestAdapter()).requestDevice());
        if (seed.startsWith('destroy-')) await destroyCheck(make, runtime.testAccess);
        else await readerAttack(seed, {runtime, reader}, make);
      }
    } catch (e) { reason = e.message; }
    const expected = seed === 'publication' ? /publication visits/ : seed.startsWith('destroy-') ? /used in submit while destroyed|Destroyed texture .* used in a submit/ : /patch changes a resubmitted encoder token/;
    assert(reason && expected.test(reason), `${seed} must be refused by its acceptance assertion: ${reason}`);
    refusals.push({seed, status: 'REFUSED', reason});
  }
  return refusals;
}
