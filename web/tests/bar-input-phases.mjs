import { writeFileSync } from 'node:fs';
import { frames, inputPair, servePublication, summarize, traceStart } from './bar-driver.mjs';
import { presentedFrames } from './bar-moves.mjs';
import { inputKinds, interactionPhases, readBar } from './bar-readings.mjs';

const cadenceMark = 'bar-frame-cadence';

export function frameIntervals(trace) {
  const clock = trace.find(event => event.name === cadenceMark);
  if (!clock) throw Error('missing cadence clock mark');
  const renderer = trace.filter(event => event.pid === clock.pid && event.tid === clock.tid && event.ts >= clock.ts);
  const presented = presentedFrames(renderer);
  const intervals = presented.slice(1).flatMap((frame, index) => {
    const last = presented[index];
    return frame.source === last.source && frame.sequence === last.sequence + 1 && frame.shown > last.shown
      ? [(frame.shown - last.shown) / 1000] : [];
  });
  if (!intervals.length) throw Error('missing consecutive presentation feedback');
  return intervals;
}

export async function readCadence(page) {
  const finish = await traceStart(page, ['blink.user_timing', 'cc', 'viz']);
  let trace;
  try {
    // Calibrate after both timed inputs. The patch makes each frame paint.
    await page.evaluate(`new Promise(done => {
      const patch = document.createElement('div');
      patch.style.cssText = 'position:fixed;left:0;top:0;width:16px;height:16px;pointer-events:none;z-index:2147483647';
      document.body.append(patch);
      performance.mark(${JSON.stringify(cadenceMark)});
      let frame = 0;
      const paint = () => {
        patch.style.background = ++frame % 2 ? 'black' : 'white';
        if (frame < 24) requestAnimationFrame(paint);
        else done();
      };
      requestAnimationFrame(paint);
    })`);
    await frames(page);
    trace = await finish();
  } finally { if (!trace) await finish(); }
  const intervals = frameIntervals(trace);
  if (intervals.length < 5) throw Error(`Only ${intervals.length} consecutive frame intervals; need five`);
  return intervals;
}

const sampleCount = 11;

async function readInputs(site, output) {
  const bar = readBar();
  const { server } = servePublication(site);
  const readings = [], failures = [];
  try {
    for (const route of bar.route.filter(route => route.measures.includes('inp'))) {
      const byKind = new Map(inputKinds.map(kind => [kind, []]));
      for (let index = 0; index < sampleCount; index++) for (const keyboard of [false, true]) {
        try {
          const { interactions, after: frame_intervals_ms } = await inputPair(route, bar.profiles.mac, server.url, keyboard, readCadence);
          for (const input of interactions) {
            if (!input.outcome || !input.event_count || !Number.isFinite(input.duration)) throw Error(`missing timed outcome: ${input.kind}`);
            byKind.get(input.kind).push({ duration_ms: input.duration, ...interactionPhases(input), frame_intervals_ms });
          }
        } catch (error) { failures.push(`${route.name}/${keyboard ? 'keyboard' : 'pointer'}/${index + 1}: ${error.message}`); }
      }
      for (const [kind, samples] of byKind) {
        if (samples.length !== sampleCount) {
          failures.push(`${route.name}/${kind}: got ${samples.length} of ${sampleCount} samples`);
          continue;
        }
        const stats = Object.fromEntries(['duration_ms', 'input_delay_ms', 'processing_ms', 'presentation_wait_ms'].map(key =>
          [key, summarize(samples.map(sample => sample[key]))]));
        const intervals = samples.flatMap(sample => sample.frame_intervals_ms);
        const { median, min, max } = summarize(intervals);
        readings.push({ route: route.name, kind, ...stats, frame_interval_ms: { median, min, max, count: intervals.length }, samples });
      }
      console.info(`${route.name}: ${[...byKind.values()].map(samples => samples.length).join('/')} input samples`);
    }
  } finally { server.stop(true); }
  writeFileSync(output, JSON.stringify({ readings, failures }, null, 2) + '\n');
  return failures;
}

if (import.meta.main) {
  const [site, output] = process.argv.slice(2);
  if (!site || !output || process.platform !== 'darwin') throw Error('On a Mac, pass the release publication directory and the output JSON path');
  const failures = await readInputs(site, output);
  console.info(JSON.stringify({ output, failures }));
  process.exitCode = failures.length ? 1 : 0;
}
