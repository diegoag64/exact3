// An upload trial: every variant is checked against its source by GPU readback.
export async function uploads(canvas, { warm = 12, frames = 40, main = false, seed = '', middle = false, spritePoses = false } = {}) {
  const adapter = await navigator.gpu.requestAdapter();
  if (!adapter || adapter.info.isFallbackAdapter) throw Error('hardware adapter required');
  const raw = await adapter.requestDevice();
  const errors = [];
  raw.addEventListener('uncapturederror', e => errors.push(e.error.message));
  const context = canvas.getContext('webgpu');
  context.configure({ device: raw, format: 'rgba8unorm', usage: 18 });
  const sizes = middle ? [1048576] : spritePoses ? [160040, 192040, 320040, 1280040, 1536040, 2560040] : [65536, 262144, 1048576, 2560040, 8388608];
  const offset = middle ? 4194304 : 0;
  const capacity = middle ? 10 * 1024 * 1024 : sizes.at(-1) + 256;
  const memory = new WebAssembly.Memory({ initial: Math.ceil(capacity / 65536) });
  const sources = [['wasm', memory.buffer], ['plain', new ArrayBuffer(capacity)]];
  for (const [, buffer] of sources) {
    const bytes = new Uint8Array(buffer);
    for (let i = 0; i < bytes.length; i++) bytes[i] = (i * 37 + (i >>> 8)) & 255;
  }
  const destination = raw.createBuffer({ size: capacity, usage: 12 });
  const readback = raw.createBuffer({ size: capacity, usage: 9 });
  const results = [];
  const median = values => {
    const ordered = [...values].sort((a, b) => a - b);
    return (ordered[(ordered.length - 1) >> 1] + ordered[ordered.length >> 1]) / 2;
  };
  async function check(size, source) {
    const encoder = raw.createCommandEncoder();
    encoder.copyBufferToBuffer(destination, 0, readback, 0, middle ? capacity : size);
    raw.queue.submit([encoder.finish()]);
    await readback.mapAsync(1);
    const bytes = new Uint8Array(readback.getMappedRange(0, middle ? capacity : size));
    for (let i = 0; i < bytes.length; i++) if (bytes[i] !== (i >= offset && i < offset + size ? source[i - offset] : 0)) throw Error(`upload bytes differ at ${i}`);
    readback.unmap();
    if (errors.length) throw Error(errors.join('\n'));
  }
  async function measure(name, size, source, send, cleanup = () => {}, paced = false) {
    source[0] = results.length + 1;
    const rows = [];
    for (let i = 0; i < warm + frames; i++) {
      if (paced) await new Promise(resolve => requestAnimationFrame(resolve));
      const start = performance.now();
      const parts = send();
      const whole = (performance.now() - start) * 1000;
      if (i >= warm) rows.push({ whole, ...parts });
      if (!paced) await raw.queue.onSubmittedWorkDone();
    }
    await check(size, source);
    const us = Object.fromEntries(Object.keys(rows[0]).map(key => [key, median(rows.map(row => row[key]))]));
    results.push({ name, size, us, rows });
    await cleanup();
  }
  try {
    for (const size of sizes) {
      for (const [kind, buffer] of sources) {
        if (main && kind !== 'wasm') continue;
        for (const Type of main ? [Uint8Array] : [Uint8Array, Float32Array]) {
          const unit = Type.BYTES_PER_ELEMENT;
          const full = new Type(buffer), sub = full.subarray(64 / unit, (64 + size) / unit);
          const expected = new Uint8Array(buffer, 64, size);
          for (const form of main ? ['offset'] : ['offset', 'subarray']) {
            await measure(`${kind}-${Type.name}-${form}`, size, expected, () => {
              if (seed !== 'skip-write') {
                if (form === 'offset') raw.queue.writeBuffer(destination, offset, full, 64 / unit, size / unit);
                else raw.queue.writeBuffer(destination, offset, sub);
              }
              return {};
            });
          }
        }
      }
    }
    if (!main) {
      const size = middle ? 1048576 : 2560040, source = new Uint8Array(memory.buffer, 64, size);
      for (const chunk of [65536, 262144, 1048576]) {
        await measure(`chunks-${chunk}`, size, source, () => {
          for (let at = 0; at < size; at += chunk) raw.queue.writeBuffer(destination, offset + at, source, at, Math.min(chunk, size - at));
          return {};
        });
      }
      for (const size of sizes) {
        const source = new Uint8Array(memory.buffer, 64, size);
        const pool = Array.from({ length: 3 }, () => {
          const buffer = raw.createBuffer({ size, usage: 6, mappedAtCreation: true });
          return { buffer, mapped: new Uint8Array(buffer.getMappedRange()), remapUs: 0, pending: null };
        });
        let cursor = 0, fallbacks = 0;
        await measure('mapped-pool', size, source, () => {
          const slot = pool[cursor++ % pool.length];
          if (!slot.mapped) {
            fallbacks++;
            raw.queue.writeBuffer(destination, offset, source);
            return { copy: 0, unmap: 0, command: 0, submit: 0, request: 0, remap: 0, fallback: 1 };
          }
          const t0 = performance.now();
          slot.mapped.set(source);
          const t1 = performance.now();
          slot.buffer.unmap(); slot.mapped = null;
          const t2 = performance.now();
          const encoder = raw.createCommandEncoder();
          encoder.copyBufferToBuffer(slot.buffer, 0, destination, offset, size);
          const t3 = performance.now();
          raw.queue.submit([encoder.finish()]);
          const t4 = performance.now();
          const remap = slot.remapUs;
          slot.pending = slot.buffer.mapAsync(2).then(() => {
            slot.mapped = new Uint8Array(slot.buffer.getMappedRange());
            slot.remapUs = (performance.now() - t4) * 1000;
          });
          const t5 = performance.now();
          return { copy: (t1 - t0) * 1000, unmap: (t2 - t1) * 1000, command: (t3 - t2) * 1000,
            submit: (t4 - t3) * 1000, request: (t5 - t4) * 1000, remap, fallback: 0 };
        }, async () => {
          await Promise.all(pool.map(slot => slot.pending));
          results.at(-1).fallbacks = fallbacks;
          // Exhaustion is deliberate: a frame may arrive before remapping completes.
          for (const slot of pool) { slot.buffer.unmap(); slot.mapped = null; }
          raw.queue.writeBuffer(destination, offset, source);
          await check(size, source);
          results.at(-1).exhaustedFallbackVerified = true;
          for (const slot of pool) slot.buffer.destroy();
        }, true);
        await measure('mapped-at-creation', size, source, () => {
          const t0 = performance.now();
          const buffer = raw.createBuffer({ size, usage: 4, mappedAtCreation: true });
          const mapped = new Uint8Array(buffer.getMappedRange());
          const t1 = performance.now();
          mapped.set(source);
          const t2 = performance.now();
          buffer.unmap();
          const t3 = performance.now();
          const encoder = raw.createCommandEncoder();
          encoder.copyBufferToBuffer(buffer, 0, destination, offset, size);
          raw.queue.submit([encoder.finish()]);
          buffer.destroy();
          return { allocation: (t1 - t0) * 1000, copy: (t2 - t1) * 1000, unmap: (t3 - t2) * 1000 };
        });
      }
    }
    return { results, shared: memory.buffer instanceof SharedArrayBuffer, adapter: adapter.info.description };
  } finally { readback.destroy(); destination.destroy(); context.unconfigure(); raw.destroy(); }
}
if (typeof WorkerGlobalScope !== 'undefined' && self instanceof WorkerGlobalScope) {
  onmessage = async ({ data: { canvas, options } }) => {
    try { postMessage(await uploads(canvas, options)); }
    catch (error) { postMessage({ error: String(error) }); }
  };
}
