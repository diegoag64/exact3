import { decodeFrame } from './ring/tests/frame-codec.mjs';
import { recordedFrame } from './ring/ring.mjs';

// Counts actual device calls; the recorded frame supplies the independent bytes.
export function uploadLaw(raw) {
  let active = false, allocations = 0, fallbacks = 0, writes = [], totals = [];
  const creations = [], destinations = new Map();
  const key = handle => `${handle.generation}:${handle.index}`;
  const create = raw.createBuffer.bind(raw), encode = raw.createCommandEncoder.bind(raw);
  const write = raw.queue.writeBuffer.bind(raw.queue);
  raw.createBuffer = descriptor => {
    if (active) allocations++;
    const buffer = create({ ...descriptor, usage: descriptor.usage | 4 });
    if (!(descriptor.usage & 3)) creations.push(buffer);
    return buffer;
  };
  raw.queue.writeBuffer = (buffer, offset, data, start = 0, length = data.byteLength) => {
    if (active) {
      writes.push({ buffer, offset, length });
      if (length >= 262144 && length < 8388608) fallbacks++;
    }
    return write(buffer, offset, data, start, length);
  };
  raw.createCommandEncoder = (...args) => {
    const encoder = encode(...args), copy = encoder.copyBufferToBuffer.bind(encoder);
    encoder.copyBufferToBuffer = (source, start, buffer, offset, length) => {
      if (active) writes.push({ buffer, offset, length });
      return copy(source, start, buffer, offset, length);
    };
    return encoder;
  };
  return {
    created(bytes, arenaLength) {
      const frame = decodeFrame(recordedFrame(bytes, arenaLength));
      for (const command of frame.commands) {
        if (command.name === 'CreateBuffer') {
          const buffer = creations.shift();
          if (!buffer || buffer.size !== Number(command.desc.size)) throw Error('created destination differs from frame');
          destinations.set(key(command.handle), buffer);
        }
        if (command.name === 'Destroy' && command.kind.name === 'Buffer') destinations.delete(key(command.handle));
      }
      if (creations.length) throw Error('unmatched destination creation');
    },
    begin() { active = true; writes = []; },
    end() { active = false; totals.push(writes.map(({ offset, length }) => ({ offset, length }))); },
    async check(bytes, arenaLength) {
      const frame = decodeFrame(recordedFrame(bytes, arenaLength));
      const expected = frame.commands.filter(c => c.name === 'WriteBuffer');
      if (expected.length !== writes.length) throw Error('upload count differs from frame');
      for (let i = 0; i < expected.length; i++) {
        const c = expected[i], w = writes[i], target = destinations.get(key(c.buffer));
        if (!target || w.buffer !== target) throw Error('upload destination differs from frame');
        if (Number(c.offset) !== w.offset || c.bytes.length !== w.length) throw Error('upload range differs from frame');
        const buffer = create({ size: w.length, usage: 9 }), encoder = encode();
        encoder.copyBufferToBuffer(target, w.offset, buffer, 0, w.length);
        raw.queue.submit([encoder.finish()]); await buffer.mapAsync(1);
        const actual = new Uint8Array(buffer.getMappedRange());
        for (let at = 0; at < w.length; at++) if (actual[at] !== frame.bytes[c.bytes.offset + at]) throw Error('device bytes differ from frame');
        buffer.unmap(); buffer.destroy();
      }
      if (allocations !== 0) throw Error(`steady buffer allocations: ${allocations}`);
      if (fallbacks !== 0) throw Error(`steady upload fallbacks: ${fallbacks}`);
      return { allocations, fallbacks, frames: totals.length, writes: totals, verifiedBytes: writes.reduce((n, w) => n + w.length, 0) };
    },
  };
}
