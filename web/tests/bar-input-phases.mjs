import { mkdirSync, writeFileSync } from 'node:fs';
import { execFileSync } from 'node:child_process';
import { frames, inputPair, inputVerdict, servePublication, summarize, traceStart } from './bar-driver.mjs';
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

async function readInputs(site, output, only, sampleCount) {
  const bar = readBar();
  const routes = bar.route.filter(route => route.measures.includes('inp') && (!only || route.name === only));
  if (!routes.length) throw Error(`No input route named ${only}`);
  const { server } = servePublication(site);
  const readings = [], failures = [], input_presentation = [];
  const traceDir = output + '-traces';
  mkdirSync(traceDir, { recursive: true });
  const load = () => execFileSync('uptime', { encoding: 'utf8' }).trim();
  try {
    for (const route of routes) {
      const load_start = load();
      const byKind = new Map(inputKinds.map(kind => [kind, []]));
      const samples = Array.from({ length: sampleCount }, () => ({ interactions: [] }));
      for (let index = 0; index < sampleCount; index++) for (const keyboard of [false, true]) {
        try {
          const { interactions, after } = await inputPair(route, bar.profiles.mac, server.url, keyboard, async page => ({
            frame_intervals_ms: await readCadence(page),
            browser: (await page.browser.cdp.send('Browser.getVersion')).product,
            surface: page.surface,
          }), (kind, trace) => writeFileSync(`${traceDir}/${route.name}-${kind}-${index + 1}.json`, JSON.stringify(trace)));
          samples[index].interactions.push(...interactions);
          for (const input of interactions) {
            byKind.get(input.kind).push({ duration_ms: input.duration, ...interactionPhases(input),
              document_replaced: input.document_replaced,
              actions: input.actions, presses: input.presses, ...after });
          }
        } catch (error) { failures.push(`${route.name}/${keyboard ? 'keyboard' : 'pointer'}/${index + 1}: ${error.message}`); }
      }
      const load_end = load();
      const { failures: routeFailures, ...presentation } = inputVerdict(route, 'mac', samples);
      failures.push(...routeFailures);
      input_presentation.push({ route: route.name, ...presentation });
      const { late_work, late_presentation, allowance } = presentation;
      console.info(JSON.stringify({ route: route.name, 'LATE WORK': late_work, 'LATE PRESENTATION': late_presentation, allowance }));
      for (const [kind, samples] of byKind) {
        if (samples.length !== sampleCount) {
          failures.push(`${route.name}/${kind}: got ${samples.length} of ${sampleCount} samples`);
          continue;
        }
        const stats = Object.fromEntries(['duration_ms', 'input_delay_ms', 'processing_ms', 'presentation_wait_ms'].map(key =>
          [key, summarize(samples.map(sample => sample[key]))]));
        const intervals = samples.flatMap(sample => sample.frame_intervals_ms);
        const { median, min, max } = summarize(intervals);
        const frames_to_presentation = {};
        for (const { actions, document_replaced } of samples) {
          if (document_replaced) continue;
          for (const { boundaries } of actions ?? []) {
            frames_to_presentation[boundaries] = (frames_to_presentation[boundaries] ?? 0) + 1;
          }
        }
        readings.push({ route: route.name, kind, ...stats, frame_interval_ms: { median, min, max, count: intervals.length },
          frames_to_presentation,
          load_start, load_end, samples });
      }
      console.info(`${route.name}: ${[...byKind.values()].map(samples => samples.length).join('/')} input samples`);
    }
  } finally { server.stop(true); }
  writeFileSync(output, JSON.stringify({ readings, failures, input_presentation }, null, 2) + '\n');
  return failures;
}

if (import.meta.main) {
  const [site, output, route, samples = '11'] = process.argv.slice(2);
  if (!site || !output || process.platform !== 'darwin') throw Error('On a Mac, pass the release publication directory and the output JSON path');
  const sampleCount = Number(samples);
  if (!Number.isSafeInteger(sampleCount) || sampleCount < 1) throw Error('Pass a positive sample count');
  const failures = await readInputs(site, output, route, sampleCount);
  console.info(JSON.stringify({ output, failures }));
  process.exitCode = failures.length ? 1 : 0;
}
