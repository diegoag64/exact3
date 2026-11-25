import { bindEncoder } from './ring/ring.mjs';
import { decodeReplies } from './ring/shared/replies.mjs';
import { ordinary } from './ordinary.mjs';

onmessage = async ({ data: { canvas, args, warm, frames, seed, idle, stationary } }) => {
  let device, wasm, pointer;
  try {
    const adapter = await navigator.gpu.requestAdapter();
    if (!adapter || adapter.info.isFallbackAdapter) throw Error('hardware adapter required');
    const raw = await adapter.requestDevice();
    const module = await WebAssembly.compileStreaming(fetch('./fixture.wasm'));
    const bound = bindEncoder(raw, module);
    ({ device, wasm, pointer } = bound);
    const invoke = (name, ...args) => {
      if (wasm[name](pointer, ...args)) throw Error(`${name} refused`);
    };
    const at = wasm.allocate(pointer, args.length);
    new Uint8Array(wasm.memory.buffer, at, args.length).set(args);
    invoke('make'); invoke('attach', 0, 1280, 720, 1);
    await device.attach(0, canvas);
    const drain = async () => {
      while (device.pending()) {
        for (const { body } of decodeReplies(device.poll())) {
          if (['Refused', 'Fault', 'DeviceLost'].includes(body.name)) throw Error(JSON.stringify(body));
        }
        if (device.pending()) await new Promise(resolve => setTimeout(resolve, 0));
      }
    };
    bound.draw(1n, 0, 1); await drain();
    if (stationary) {
      const output = () => new Uint8Array(wasm.memory.buffer, wasm.output(pointer), wasm.output_len(pointer));
      const camera = () => { invoke('state'); return JSON.parse(new TextDecoder().decode(output())).game.camera; };
      let submitted = 0, scheduled = 0;
      const turn = ordinary({ output, invoke, draw: async phase => { bound.draw(BigInt(++submitted + 1), 0, phase); await drain(); } });
      for (let i = 0; i < warm; i++) await turn(i * 1000 / 60);
      const cameraBefore = camera(), before = submitted;
      // Reset only the instrument's scheduling count after warming the session.
      const settled = ordinary({ output, invoke, draw: async phase => { bound.draw(BigInt(++submitted + 1), 0, phase); await drain(); } });
      const start = performance.now();
      for (let i = 0; i < frames; i++) scheduled = await settled((i + warm) * 1000 / 60);
      const us = (performance.now() - start) * 1000 / frames;
      postMessage({ rows: [[us, 0, 0, us]], turnsPerBlock: frames, submitted: submitted - before, scheduled, cameraBefore, cameraAfter: camera(), adapter: adapter.info.description });
      return;
    }
    const rows = [], first = wasm.next_tick(pointer);
    for (let i = 0; i < warm + frames; i++) {
      await new Promise(resolve => requestAnimationFrame(resolve));
      const t0 = performance.now();
      if (seed !== 'skip-advance') {
        if (idle && i >= warm) invoke('live', 0); else invoke('advance', 1n);
      }
      const t1 = performance.now();
      bound.draw(BigInt(i + 2), 0, 1);
      const t2 = performance.now(), frame = globalThis.frameMicros;
      if (i >= warm) rows.push([(t1 - t0) * 1000, frame, (t2 - t1) * 1000 - frame, (t2 - t0) * 1000]);
      await drain();
    }
    if (wasm.next_tick(pointer) !== first + BigInt(warm + (idle ? 0 : frames))) throw Error('tick count differs');
    if (rows.length !== frames || rows.some(row => row.some(n => !Number.isFinite(n) || n < 0))) throw Error('incomplete timing');
    postMessage({ rows, adapter: adapter.info.description });
  } catch (error) { postMessage({ error: String(error) }); }
  finally { device?.free(); if (wasm && pointer) wasm.session_free(pointer); }
};
