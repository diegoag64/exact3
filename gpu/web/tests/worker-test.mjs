// Instrument the same worker entry and device; no alternate scheduling implementation.
const inbox = []; onmessage = e => inbox.push(e);
const devices = [];
const request = GPUAdapter.prototype.requestDevice;
GPUAdapter.prototype.requestDevice = async function(...args) { const d = await request.apply(this, args); devices.push(d); return d; };
const seed = new URL(location.href).searchParams.get('seed');
let polls = 0, throwPoll = false, throwPost = false, paused = false, empty;
const send = postMessage.bind(globalThis);
globalThis.postMessage = (data, transfer = []) => {
  if (data.replies) {
    if (throwPost) { throwPost = false; throw Error('forced posting exception'); }
    data.pollsAtReply = polls;
  }
  return send(data, transfer);
};
const m = await import('./check/exact_gpu_web.js'); await m.default();
const originalPoll = m.WebDevice.prototype.poll;
m.WebDevice.prototype.poll = function() { polls++; if (paused) return empty.slice(); if (throwPoll) { throwPoll = false; throw Error('forced poll exception; fix: recover or restart'); } return originalPoll.call(this); };
const { serve } = await import('./worker.mjs?library');
serve(async canvas => {
  const session = await m.WebDevice.make(canvas);
  empty = originalPoll.call(session);
  if (seed === 'idle-poll') session.pending = () => true;
  return session;
});
const handler = onmessage;
onmessage = event => {
  if (event.data.test === 'stats') { postMessage({ polls }); return; }
  if (event.data.test === 'pausePoll') { paused = true; return; }
  if (event.data.test === 'throwPost') { paused = false; throwPost = true; return; }
  if (event.data.test === 'throwPoll') { paused = false; throwPoll = true; return; }
  if (event.data.test === 'destroy') { devices.at(-1).destroy(); return; }
  if (seed === 'early-drop' && event.data.id === 1n) return;
  handler(event);
};

for (const event of inbox) onmessage(event);
