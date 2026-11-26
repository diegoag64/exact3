// The worker's part of sound (LLP 1183.000 F2), fetched only by a game that registers it:
// it runs beside the session and posts each tick's batch to the audio thread.
// A ledger's keys, five words each (tick, kind, placed, source, n), as strings to compare.
const keys = (memory, at, n) => { const w = new BigUint64Array(memory.buffer, at, n); return Array.from({ length: n / 5 }, (_, i) => w.slice(5 * i, 5 * i + 5).join(':')); };

export function worker(wasm, session, hz) {
  const sound = wasm.sound_new(session);
  let port, paused = 0;
  const bytes = () => new Uint8Array(wasm.memory.buffer, wasm.sound_output(sound), wasm.sound_output_len(sound)).slice();
  const count = i => wasm.sound_count(sound, i);
  // Until the page links its output, the session keeps what is delivered (64 deliveries), for the first take after.
  // A refusal is the session's, in its message, as `invoke` reads one.
  const take = () => {
    if (!port) return;
    if (wasm.sound_take(sound, session) !== 0) throw Object.assign(Error(''), { bytes: new Uint8Array(wasm.memory.buffer, wasm.message(session), wasm.message_len(session)).slice() });
    const out = bytes(); paused = Number(count(3));
    if (out.length) port.postMessage({ end: Number(wasm.next_tick(session)), paused, bytes: out }, [out.buffer]);
  };
  return {
    take,
    message(value) {
      if (value.sounds) { wasm.sound_sounds(sound); return { sounds: bytes(), hz }; }
      if (value.port) port = value.port;
      if (value.open) { wasm.sound_open(sound, value.open); take(); }
      if (value.close) { wasm.sound_close(sound); port = undefined; }
      // Test sound seam.
      return { cues: Number(count(0)), history: Number(count(1)), dropped: Number(count(2)), paused: Number(count(3)), beyond: Number(count(4)), keys: keys(wasm.memory, wasm.sound_keys(sound), wasm.sound_keys_len(sound)) };
    },
  };
}
