import { open } from './wasm.mjs';

let module;
const time = () => performance.timeOrigin + performance.now();
self.onmessage = async ({ data }) => {
  const { id, op, payload, argument } = data;
  try {
    if (op === 'load') {
      module = await open(payload);
      self.postMessage({ id });
      return;
    }
    if (op === 'spin' || op === 'long') self.postMessage({ id, started: time() });
    if (op === 'spin') module.exports.spin();
    if (op === 'trap') module.exports.trap();
    if (op === 'oom') module.exports.alloc(64 * 1024 * 1024);
    if (op === 'grow') {
      const memory = module.exports.memory;
      const before = memory.buffer.byteLength;
      const wasm = module.exports.beyond_max(argument);
      let js;
      try {
        js = memory.grow(argument);
      } catch (error) {
        js = error.name;
      }
      self.postMessage({ id, growth: { before, wasm, js, after: memory.buffer.byteLength } });
      return;
    }
    const work = op === 'long' ? module.exports.burn(argument) >>> 0 : undefined;
    const bytes = module.invoke(new Uint8Array(payload)).buffer;
    self.postMessage({ id, payload: bytes, work, finished: time() }, [bytes]);
  } catch (error) {
    self.postMessage({ id, fatal: { name: error.name, message: error.message } });
    self.close();
  }
};
