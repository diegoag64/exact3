import assert from 'node:assert/strict';
import { frameSchema } from '../../../../gpu/ring/frame-schema.mjs';
import { encodeWire } from '../../../../gpu/ring/ring.mjs';
import { decodeFrame } from '../../../../gpu/ring/tests/frame-codec.mjs';

const record = JSON.parse(JSON.stringify(frameSchema.record), (key, value) =>
  key === 'record' ? value.filter(([name]) => !['bias_constant', 'bias_slope'].includes(name)) : value);

/** Projects a current recording to version four; refuses any nonzero depth bias. */
export function versionFour(bytes) {
  assert.equal(frameSchema.version, 5);
  const frame = decodeFrame(bytes, true);
  for (const command of frame.commands) {
    if (command.name === 'CreateRenderPipeline' && command.desc.depth) {
      assert.deepEqual([command.desc.depth.bias_constant, command.desc.depth.bias_slope], [0, 0], 'version four has no depth bias');
    }
  }
  return encodeWire(frame, { ...frameSchema, version: 4 }, record);
}
