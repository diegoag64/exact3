import { record } from './record.mjs';
/** Owns page input and size; all world and device work belongs to the worker. */
export async function open(canvas, options = {}) {
  const worker = new Worker(new URL('./worker.mjs', import.meta.url), { type: 'module' });
  const pending = new Map(), held = new Set(), contacts = new Map(), abort = new AbortController();
  const keys = { ArrowRight: 'right', KeyD: 'right', ArrowLeft: 'left', KeyA: 'left', Space: 'gust' };
  let sequence = 0, failed = false, facts, media;
  const request = (type, data = {}, transfer = []) => new Promise((resolve, reject) => {
    const id = ++sequence, message = record(type, { id, ...data });
    pending.set(id, { resolve, reject }); worker.postMessage(message, transfer);
  });
  const failure = reason => {
    if (!failed) { failed = true; options.onError?.(reason); }
    for (const p of pending.values()) p.reject(Error(reason)); pending.clear();
  };
  worker.onmessage = ({ data }) => {
    try { data = record(data.type, data); } catch (error) { failure(String(error)); return; }
    if (data.type === 'failure') failure(data.error);
    const p = pending.get(data.id); if (!p) return;
    pending.delete(data.id); if (data.error) p.reject(Error(data.error)); else p.resolve(data.result);
  };
  worker.onerror = event => failure(`${event.message}; fix: reload the game`);
  const listen = (target, name, fn) => target.addEventListener(name, fn, { signal: abort.signal });
  const postInput = kind => request('input', { kind }).catch(failure);
  const cancel = id => { const pointer = contacts.get(id); if (!pointer) return; contacts.delete(id); postInput({ name: 'Pointer', 0: { ...pointer, phase: { name: 'Cancel' } } }); };
  const release = () => { for (const id of contacts.keys()) cancel(id); for (const action of new Set([...held].map(code => keys[code]))) postInput({ name: 'Released', 0: action }); held.clear(); };
  listen(canvas, 'keydown', event => {
    const action = keys[event.code]; if (!action) return; event.preventDefault();
    if (!held.has(event.code)) { const already = [...held].some(code => keys[code] === action); held.add(event.code); if (!already) postInput({ name: 'Pressed', 0: action }); }
  });
  listen(canvas, 'keyup', event => {
    const action = keys[event.code]; if (!action || !held.delete(event.code)) return; event.preventDefault();
    if (![...held].some(code => keys[code] === action)) postInput({ name: 'Released', 0: action });
  });
  listen(canvas, 'blur', release); listen(window, 'blur', release);
  listen(canvas, 'lostpointercapture', e => cancel(e.pointerId));
  for (const [event, phase] of [['pointerdown', 'Down'], ['pointermove', 'Move'], ['pointerup', 'Up'], ['pointercancel', 'Cancel']]) listen(canvas, event, e => {
    if (event === 'pointerdown') { canvas.focus(); canvas.setPointerCapture(e.pointerId); }
    if (['Up', 'Cancel'].includes(phase) && !contacts.has(e.pointerId)) return;
    const box = canvas.getBoundingClientRect();
    const pointer = { position: [Math.round((e.clientX - box.left) * 64), Math.round((e.clientY - box.top) * 64)],
      view_size: [Math.round(box.width * 64), Math.round(box.height * 64)], view: 0, phase: { name: phase }, ray: null };
    if (phase === 'Down' || (phase === 'Move' && contacts.has(e.pointerId))) contacts.set(e.pointerId, pointer);
    if (['Up', 'Cancel'].includes(phase)) contacts.delete(e.pointerId);
    postInput({ name: 'Pointer', 0: pointer });
  });
  const pixels = ({ width, height, ratio }) => {
    ratio = Math.fround(ratio);
    const extents = [width * ratio, height * ratio];
    if (!Number.isFinite(ratio) || ratio <= 0 || !extents.every(n => Number.isFinite(n) && n >= 1 && n <= 8192)
      || !extents.every(n => Number.isFinite(Math.fround(Math.round(n) / ratio)))) throw Error('invalid size; fix: use finite dimensions within 1 through 8192 pixels');
    return { width: Math.round(extents[0]), height: Math.round(extents[1]), ratio };
  };
  const size = () => { const box = canvas.getBoundingClientRect(); return pixels({ width: box.width, height: box.height, ratio: devicePixelRatio }); };
  const resize = value => request('resize', { facts: pixels(value) });
  facts = size(); const offscreen = canvas.transferControlToOffscreen();
  const { onError: _, ...workerOptions } = options;
  const started = await request('start', { canvas: offscreen, facts, options: workerOptions }, [offscreen]);
  // `SOUND` is the build's: true for a game that registers sound, so a silent game bundles none of this.
  const sound = SOUND && started.sound ? import('./sound.mjs').then(m => m.page(request, listen, !!options.held)) : null;
  const resized = () => {
    const next = size(); if (JSON.stringify(next) === JSON.stringify(facts) || !next.width || !next.height) return;
    request('resize', { facts: next }).then(() => { facts = next; }).catch(failure);
  };
  const observer = new ResizeObserver(resized); observer.observe(canvas);
  const ratioChanged = () => {
    media?.removeEventListener('change', ratioChanged); media = matchMedia(`(resolution: ${devicePixelRatio}dppx)`);
    media.addEventListener('change', ratioChanged); resized();
  }; ratioChanged();
  listen(document, 'visibilitychange', () => { if (document.hidden) release(); request('suspend', { value: document.hidden }).catch(failure); });
  return {
    firstFrame: performance.now(),
    advance: n => request('advance', { n }), draw: phase => request('draw', { phase }),
    clock: value => { SOUND && sound?.then(s => s.clock(value === 'held')); return request('clock', { value }); },
    suspend: value => { if (value) release(); SOUND && sound?.then(s => s.suspend(value)); return request('suspend', { value }); },
    state: () => request('state'), save: () => request('save'), load: bytes => request('load', { bytes }),
    barrier: () => request('barrier'),
    // Test control seam.
    close: async () => { release(); SOUND && await sound?.then(s => s.close()); abort.abort(); observer.disconnect(); media.removeEventListener('change', ratioChanged); await request('stop'); worker.terminate(); },
  };
}
