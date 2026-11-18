export const findingKey = row => [row.cause, row.fixture, row.mode].join('/');
export const identical = (actual, expected) => JSON.stringify(actual) === JSON.stringify(expected);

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

// Preserve the seed of the shortest prefix for each distinct observable.
export function shortest(rows) {
  const found = new Map();
  for (const row of rows) {
    const key = findingKey(row);
    const previous = found.get(key);
    if (!previous || row.step < previous.step) found.set(key, row);
  }
  return [...found.values()].sort((a, b) => findingKey(a).localeCompare(findingKey(b)));
}

export const findings = (traces, answers) => shortest(differences(traces, answers));

export const signature = ({cause, fixture, mode, seed, step}) => [cause, fixture, mode, seed, step];

export function audit(observed, awaited) {
  const found = new Set(observed.map(row => JSON.stringify(row)));
  const expected = new Set(awaited.map(row => JSON.stringify(row)));
  const problems = [];
  if (expected.size !== awaited.length) problems.push('Duplicate awaited control prefixes');
  for (const key of found) if (!expected.has(key)) problems.push(`Unexpected control prefix ${key}`);
  for (const key of expected) if (!found.has(key)) problems.push(`Stale awaited control prefix ${key}`);
  return problems;
}
