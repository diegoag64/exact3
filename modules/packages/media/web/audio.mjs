// Session-scoped Web adapter for `@exact/media` (`audio` P9 slice)
// (LLP 1209.003 D1 row 9, LLP 1172.008 E2/E3/E7/E12, LLP 1172.008.000 §3.5).
// Standalone audio slice linking ZERO camera/photo code (P9). Acquires the recording lock
// synchronously before `getUserMedia`, guards `MediaRecorder.stop()` against inactive state,
// and always stops microphone tracks in `finally` and `destroy()`. Each pending start holds a
// monotonic token; `stopAudioRecording()` and `destroy()` invalidate it, so a `getUserMedia`
// stream that resolves late has its tracks stopped and never reaches a `MediaRecorder`.

export const PACKAGE_ID = "@exact/media";
export const SLICE_NAME = "audio";
export const MAX_RECORDING_DURATION_MS = 10 * 60 * 1000;
export const MAX_CAPTURE_BYTES = 64 * 1024 * 1024;

function makeError(code, message) {
  const err = new Error(message);
  err.code = code;
  return err;
}

function stopStreamTracks(stream) {
  if (!stream || typeof stream.getTracks !== "function") return;
  for (const track of stream.getTracks()) {
    if (track && typeof track.stop === "function") {
      track.stop();
    }
  }
}

function safeStopRecorder(rec) {
  if (!rec || typeof rec.stop !== "function") return;
  if (rec.state === "inactive") return;
  try {
    rec.stop();
  } catch {
    // Recorder already transitioned to inactive or errored; tracks are still stopped in finally.
  }
}

/**
 * Creates a session-scoped `@exact/media` audio-only web host adapter.
 */
export function createAudioMediaSession(context = {}) {
  const mediaDevices =
    context?.navigator?.mediaDevices ??
    context?.mediaDevices ??
    globalThis.navigator?.mediaDevices ??
    null;
  const MediaRecorderCtor = context?.MediaRecorder ?? globalThis.MediaRecorder ?? null;
  const nowFn = typeof context?.nowMs === "function" ? context.nowMs : () => Date.now();
  const maxDurationMs =
    typeof context?.maxRecordingDurationMs === "number"
      ? context.maxRecordingDurationMs
      : typeof context?.config?.maxRecordingDurationMs === "number"
        ? context.config.maxRecordingDurationMs
        : MAX_RECORDING_DURATION_MS;
  const maxBytes =
    typeof context?.maxCaptureBytes === "number"
      ? context.maxCaptureBytes
      : typeof context?.config?.maxCaptureBytes === "number"
        ? context.config.maxCaptureBytes
        : MAX_CAPTURE_BYTES;

  let destroyed = false;
  let recording = false;
  // Monotonic start token: bumped by each start, by stop and by destroy. A pending start whose
  // token no longer matches was cancelled while `getUserMedia` was outstanding.
  let startToken = 0;
  let starting = false;
  let startedAtMs = 0;
  let totalBytes = 0;
  let activeRecorder = null;
  const activeStreams = new Set();

  function ensureAlive() {
    if (destroyed) {
      throw makeError("SESSION_DESTROYED", `${PACKAGE_ID} audio session is destroyed`);
    }
  }

  function stopAllStreams() {
    for (const stream of activeStreams) {
      stopStreamTracks(stream);
    }
    activeStreams.clear();
  }

  return {
    packageId: PACKAGE_ID,
    sliceName: SLICE_NAME,

    async startAudioRecording() {
      ensureAlive();
      if (recording) {
        throw makeError("AlreadyRecording", "audio recording already active in session");
      }
      if (!mediaDevices || typeof mediaDevices.getUserMedia !== "function") {
        throw makeError("Unavailable", "navigator.mediaDevices.getUserMedia is unavailable");
      }
      // Acquire recording lock synchronously BEFORE awaiting getUserMedia (prevents TOCTOU race).
      recording = true;
      starting = true;
      const token = ++startToken;
      let stream = null;
      try {
        stream = await mediaDevices.getUserMedia({ audio: true, video: false });
        if (destroyed || token !== startToken) {
          // Cancelled by stopAudioRecording() or destroy() while getUserMedia was pending: the
          // late stream is stopped at once and no MediaRecorder is constructed. Lock state was
          // already released by whichever call invalidated the token.
          const late = stream;
          stream = null;
          stopStreamTracks(late);
          if (destroyed) {
            throw makeError("SESSION_DESTROYED", `${PACKAGE_ID} audio session is destroyed`);
          }
          throw makeError("Cancelled", "audio recording was stopped before the microphone opened");
        }
        starting = false;
        activeStreams.add(stream);
        startedAtMs = nowFn();
        totalBytes = 0;

        if (typeof MediaRecorderCtor === "function") {
          const recorder = new MediaRecorderCtor(stream);
          recorder.ondataavailable = (ev) => {
            const size = Number(ev?.data?.size ?? 0);
            totalBytes += size;
            if (totalBytes > maxBytes) {
              safeStopRecorder(recorder);
            }
          };
          if (typeof recorder.start === "function") {
            recorder.start();
          }
          activeRecorder = recorder;
        }
      } catch (err) {
        if (token === startToken) {
          recording = false;
          starting = false;
          activeRecorder = null;
        }
        if (stream) {
          activeStreams.delete(stream);
          stopStreamTracks(stream);
        }
        throw err;
      }
    },

    async stopAudioRecording() {
      ensureAlive();
      if (!recording) {
        throw makeError("NotRecording", "no active recording in session");
      }
      recording = false;
      startToken += 1;
      if (starting) {
        // getUserMedia is still pending: nothing was captured. The pending start sees its
        // invalidated token, stops the late stream's tracks and rejects with `Cancelled`.
        starting = false;
        return { durationMs: 0, fragmentedMp4: false, cancelled: true };
      }
      const rec = activeRecorder;
      activeRecorder = null;
      try {
        safeStopRecorder(rec);
      } finally {
        stopAllStreams();
      }

      const elapsed = Math.max(0, nowFn() - startedAtMs);
      if (elapsed > maxDurationMs) {
        throw makeError(
          "DurationExceeded",
          `recording duration ${elapsed} ms exceeded ${maxDurationMs} ms cap`
        );
      }
      if (totalBytes > maxBytes) {
        throw makeError(
          "PayloadTooLarge",
          `recording size ${totalBytes} exceeded ${maxBytes} byte cap`
        );
      }
      return {
        durationMs: elapsed,
        fragmentedMp4: true,
      };
    },

    destroy() {
      if (destroyed) return;
      destroyed = true;
      recording = false;
      starting = false;
      startToken += 1;
      const rec = activeRecorder;
      activeRecorder = null;
      try {
        safeStopRecorder(rec);
      } finally {
        stopAllStreams();
      }
    },

    dispose() {
      this.destroy();
    },

    isDestroyed() {
      return destroyed;
    },
  };
}

/** Web host module-loader entrypoint (`host/web-js/modules.js`). */
export function implementation(context = {}) {
  return createAudioMediaSession(context);
}
