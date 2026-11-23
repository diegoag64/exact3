// The page's part of sound (LLP 1183.000 F8), fetched only by a game that registers it:
// `page` is the one owner of the AudioContext: its gesture, visibility, suspension, closing and reopening.
import { decodeRefusal } from './refusal.mjs';
const COUNTS = ['frames', 'ticks', 'starved', 'lateBatches', 'lateCommands', 'held', 'shrunk', 'resyncs', 'skipped', 'starts', 'dropped', 'repeated', 'idle', 'refusals', 'digest', 'next', 'arrived', 'beyond'];
/** A page session's reading of refusals from the audio thread: a development build's sentence, or a code and its
 * arguments, whose sentence is the sidecar's, fetched at the session's first and kept across its reopenings. */
export const sentences = (load = () => fetch(new URL('./refusals.json', import.meta.url)).then(r => r.json())) => {
  let table;
  return async bytes => {
    if (bytes[0] !== 0) return new TextDecoder().decode(bytes);
    try { const read = await (table ??= load()); return decodeRefusal(bytes, read).replace(/0x[0-9a-f]{16}/g, id => read.names?.[id] ? `\`${read.names[id]}\`` : id); }
    catch { table = undefined; return `${new TextDecoder().decode(bytes.subarray(1, 6))}: the refusal table could not be read; fix: reload the page`; }
  };
};
/** The ticks the live clock stays behind the newest it holds: the worker's measured jitter is one tick of
 * lead, wherever in the worker's period the clock decides, and one more is the tick it renders. */
export const DELAY = 2;

/** A mixer node on a context, on the live clock or the held one, and the port its batches arrive on. */
export async function mixer(context, module, sounds, hz, held, sentence) {
  await context.audioWorklet.addModule(new URL('./worklet.mjs', import.meta.url));
  const node = new AudioWorkletNode(context, 'exact-mixer', { numberOfInputs: 0, outputChannelCount: [2],
    processorOptions: { module, sounds, rate: context.sampleRate, hz, delay: DELAY, held } });
  const channel = new MessageChannel(), asked = new Map(); let id = 0;
  node.port.postMessage({ port: channel.port1 }, [channel.port1]);
  node.connect(context.destination);
  node.port.onmessage = ({ data }) => {
    if (data.refused) sentence(data.refused.subarray(0, data.length)).then(text => node.onrefused?.(text));
    asked.get(data.count)?.(data.values); asked.delete(data.count);
  };
  /** What the player counts, read on the audio thread. */
  node.counts = () => new Promise(resolve => {
    asked.set(++id, ({ values, ...rest }) => resolve({ ...Object.fromEntries(COUNTS.map((name, i) => [name, BigInt.asUintN(64, BigInt(values[i]))])), leads: values.slice(COUNTS.length).map(Number), ...rest }));
    node.port.postMessage({ count: id });
  });
  return { node, port: channel.port2 };
}

export async function page(request, listen, held) {
  const [module, { sounds, hz }] = await Promise.all([WebAssembly.compileStreaming(fetch(new URL('./mixer.wasm', import.meta.url))), request('sound', { value: { sounds: true } })]);
  const refusals = [], openings = [], sentence = sentences();
  let context, node, reported, gestured = false, suspended = false, closed = false;
  const send = value => request('sound', { value }, value.port ? [value.port] : []);
  // The output runs after a gesture, while the page shows and the session is not suspended; nothing else runs or stops it.
  const apply = async () => {
    const run = gestured && !document.hidden && !suspended && !closed;
    node.port.postMessage({ hidden: !run });
    if (closed) return context.close();
    if (!run) return context.suspend();
    await context.resume();
    if (reported === context) return;
    // The output's latency is known once audio flows: read again after 200 ms.
    const opening = { baseLatency: context.baseLatency, outputLatency: context.outputLatency, sampleRate: context.sampleRate }, now = reported = context;
    openings.push(opening); setTimeout(() => { opening.outputLatency = now.outputLatency; }, 200);
  };
  // A context that the browser closes is opened again, with the sounds it holds; once gestured, each
  // opening begins the stream's history, whether or not the page shows.
  const open = async () => {
    const opened = context = new AudioContext({ latencyHint: 'interactive', sampleRate: 48000 });
    if (opened.state === 'running') await opened.suspend();
    let port; ({ node, port } = await mixer(opened, module, sounds, hz, held, sentence));
    node.onrefused = text => { refusals.push(text); console.error(text); };
    opened.onstatechange = () => { if (opened.state === 'closed' && !closed) open(); };
    await send({ port });
    if (gestured) await send({ open: opened.sampleRate });
    await apply();
  };
  await open();
  const gesture = async () => { if (!gestured) { gestured = true; await send({ open: context.sampleRate }); await apply(); } };
  for (const name of ['pointerdown', 'keydown']) listen(window, name, gesture);
  listen(document, 'visibilitychange', apply);
  listen(navigator.mediaDevices ?? window, 'devicechange', () => openings.push({ baseLatency: context.baseLatency, outputLatency: context.outputLatency, device: true }));
  return {
    refusals, openings, send, mixer: (on, held) => mixer(on, module, sounds, hz, held, sentence),
    get context() { return context; }, get node() { return node; },
    clock: value => node.port.postMessage({ held: value }),
    suspend: value => { suspended = value; return apply(); },
    close: () => { closed = true; return apply(); },
  };
}
