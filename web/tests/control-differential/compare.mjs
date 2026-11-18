import { identical, shortest } from '../support/differential.mjs';

export function* differences(traces, answers) {
  for (const [index, trace] of traces.entries()) {
    for (const [step, actual] of trace.actual.entries()) {
      const expected = answers[index][step];
      for (const cause of Object.keys(expected)) {
        if (cause === 'rebuild' || trace.observed === false && ['turns', 'reads'].includes(cause)) continue;
        if (identical(actual[cause], expected[cause])) continue;
        yield {
          cause, fixture: trace.fixture, mode: trace.mode, seed: trace.seed, step,
          prefix: trace.steps.slice(0, step), expected: expected[cause], actual: actual[cause],
        };
      }
    }
  }
}

export const findings = (traces, answers) => shortest(differences(traces, answers));
