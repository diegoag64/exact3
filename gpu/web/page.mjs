import init, { WebDevice } from './exact_gpu_web.js';
export { decodeReplies } from './shared/replies.mjs';

/** Creates the session device; the caller polls from its frame callback. */
export async function open(canvas) {
  await init();
  return WebDevice.make(canvas);
}
