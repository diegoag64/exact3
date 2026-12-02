import '../../web/bun-pin.mjs';

// Both clocks report their own smallest observed step. Stop after several distinct readings.
export function timerResolution() {
  let previous = performance.now(), minimum = Infinity;
  for (let changes = 0; changes < 20;) {
    const now = performance.now();
    if (now > previous) {
      minimum = Math.min(minimum, now - previous);
      previous = now;
      changes++;
    }
  }
  return Number(minimum.toPrecision(5));
}

export function instrument(timerResolution) {
  const startup = {workerStart:performance.now()};
  const resolution = timerResolution();
  const get = Object.getOwnPropertyDescriptor(WebAssembly.Instance.prototype, 'exports').get;
  const compile = WebAssembly.compileStreaming;
  let delivery, memory, firstMemory, adapter, samples, frame, restAfterDraw, input = false;
  WebAssembly.compileStreaming = async function(source, ...args) {
    const response = await source;
    if (new URL(response.url).pathname === '/fixture.wasm') delivery = response.clone();
    return compile.call(this, response, ...args);
  };
  const request = navigator.gpu.requestAdapter.bind(navigator.gpu);
  navigator.gpu.requestAdapter = async (...args) => {
    const start = performance.now();
    const chosen = await request(...args);
    startup.adapter ??= {start,end:performance.now()};
    if (chosen) {
      const device = chosen.requestDevice.bind(chosen);
      chosen.requestDevice = async (...args) => {
        const start = performance.now();
        try { return await device(...args); }
        finally { startup.device ??= {start,end:performance.now()}; }
      };
      const info = chosen.info ?? await chosen.requestAdapterInfo?.();
      adapter = Object.fromEntries(['vendor', 'architecture', 'device', 'description', 'isFallbackAdapter'].map(k => [k, info?.[k] ?? null]));
    }
    return chosen;
  };
  const submit = GPUQueue.prototype.submit;
  GPUQueue.prototype.submit = function(...args) {
    const result = submit.apply(this, args);
    startup.firstSubmit ??= performance.now();
    if (frame) {
      frame.submitMs = performance.now() - frame.at;
      frame = null;
    }
    return result;
  };
  Object.defineProperty(WebAssembly.Instance.prototype, 'exports', {get() {
    const original = get.call(this);
    if (!original.live || !original.frame) return original;
    memory = original.memory;
    const wrapped = {...original};
    for (const name of ['input', 'devices_key', 'devices_action']) if (original[name]) {
      wrapped[name] = (...args) => {
        const result = original[name](...args);
        if (result === 0) input = true;
        return result;
      };
    }
    for (const name of ['advance', 'live', 'frame']) {
      wrapped[name] = (...args) => {
        if (name !== 'frame') startup.firstTick ??= performance.now();
        if (!samples) return original[name](...args);
        const at = performance.now();
        const result = original[name](...args);
        const ms = performance.now() - at;
        if (result !== 0) return result;
        if (name === 'frame') {
          frame = {at, ms, submitMs:null, restAfter:restAfterDraw};
          restAfterDraw = false;
          samples.frames.push(frame);
        } else {
          let n = Number(args[1]), resting;
          if (name === 'live') {
            const turn = new DataView(memory.buffer, original.output(args[0]), 9);
            const flags = turn.getUint8(0);
            resting = Boolean(flags & 2);
            n = turn.getUint32(5, true);
            // A turn can request a last draw before resting, or rest between draws.
            restAfterDraw = (flags & 3) === 3;
            const previous = samples.frames.at(-1);
            if ((flags & 3) === 2 && previous) previous.restAfter = true;
          }
          samples.ticks.push({at, ms, n, input, call:name, resting});
          if (n) input = false;
        }
        return result;
      };
    }
    return wrapped;
  }});
  addEventListener('message', event => {
    if (!event.data?.phonePort) return;
    event.stopImmediatePropagation();
    const port = event.ports[0];
    port.onmessage = async ({data}) => {
      try {
        if (data === 'start') {
          samples = {ticks:[], frames:[]};
          restAfterDraw = false;
          firstMemory = memory?.buffer.byteLength;
          input = false;
          port.postMessage(true);
        } else {
          const result = samples;
          samples = frame = null;
          const hash = await crypto.subtle.digest('SHA-256', await delivery.arrayBuffer());
          const resource = performance.getEntriesByType('resource').find(e=>e.name===delivery.url);
          if (resource) startup.moduleFetch = {start:resource.startTime,end:resource.responseEnd,transferSize:resource.transferSize};
          port.postMessage({...result, startup, adapter, workerResolutionMs:resolution, workerTimeOrigin:performance.timeOrigin,
            wasmMemoryBytes:[firstMemory, memory?.buffer.byteLength],
            wasmSha256:Array.from(new Uint8Array(hash), b => b.toString(16).padStart(2,'0')).join('')});
        }
      } catch (error) { port.postMessage({error:String(error)}); }
    };
  }, true);
}
