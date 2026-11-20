// LLP 1172.011 §0. Counts are integer work, per trusted input and all its turns.
export const sizes = [0, 64, 256, 1024];
export const pageSize = 32;
export const samples = 5;
export const maxPresentedMs = 200;
export const unrelated = ['shown-type', 'shown-add', 'covered-type', 'covered-add'];
export const metrics = ['scheduling', 'invalidation', 'derives', 'bindings', 'writes'];
export const operations = n => ['shown-type', 'shown-add', 'tab-away', 'covered-type', 'covered-add', 'return',
  ...(n ? ['quantity', 'page', 'page-revisit'] : ['page'])];

export function inputFailures(row) {
  const failures = [];
  const {action, n, mode, counts, presentedMs} = row;
  const reject = (law, metric, value) => failures.push({mode, action, n, law, metric, value});
  if (presentedMs !== undefined && !(presentedMs >= 0 && presentedMs <= maxPresentedMs)) {
    reject('presentation', 'ms', presentedMs);
  }
  if (!counts) return failures;
  for (const metric of [...metrics, 'rows', 'copies', 'generated', 'turns', 'repeatedDerives', 'unchangedBindings']) {
    if (!Number.isSafeInteger(counts[metric]) || counts[metric] < 0) throw Error('Missing journey count: ' + metric);
  }
  const offList = unrelated.includes(action);
  const allowance = offList ? [64, 256, action.endsWith('type') ? 1 : 0, 4, 4]
    : [64 + 24 * pageSize, 256 + 128 * pageSize, 4, 16 + 12 * pageSize, 8 + 24 * pageSize];
  for (const [i, metric] of metrics.entries()) {
    if (counts[metric] > allowance[i]) reject('bound', metric, counts[metric]);
  }
  const append = action === 'page-growth' || action === 'page' && n === 0;
  if (counts.copies !== (append ? n : 0)) reject('catalogue copies', 'copies', counts.copies);
  if (counts.generated !== (append ? pageSize : 0)) reject('rows generated', 'generated', counts.generated);
  const rows = counts.rows + counts.copies + counts.generated;
  if (offList && rows !== 0) reject('unrelated rows', 'rows', rows);
  if (!offList && counts.rows > 8 * pageSize) reject('bound', 'rows', counts.rows);
  if (counts.turns !== 1) reject('one turn', 'turns', counts.turns);
  if (counts.repeatedDerives) reject('one evaluation per derive', 'repeatedDerives', counts.repeatedDerives);
  if (counts.unchangedBindings) reject('changed binding inputs', 'unchangedBindings', counts.unchangedBindings);
  return failures;
}

export function journeyFailures(rows) {
  for (const row of rows) {
    if (!row.counts || !Number.isFinite(row.presentedMs) || !Number.isFinite(row.scriptMs)) {
      throw Error('Incomplete journey reading for ' + row.mode + '/' + row.n + '/' + row.action);
    }
  }
  const failures = rows.flatMap(inputFailures);
  const indexed = new Map(rows.filter(row => row.counts).map(row => [
    JSON.stringify([row.mode, row.action, row.n, row.sample]), row.counts,
  ]));
  for (const {mode, action, n, sample, counts} of rows) {
    if (!counts || !n || !unrelated.includes(action)) continue;
    const previous = sizes[sizes.indexOf(n) - 1];
    const baseline = indexed.get(JSON.stringify([mode, action, previous, sample]));
    if (!baseline) throw Error('Missing count at ' + previous + ' rows for ' + action);
    for (const metric of metrics) {
      if (counts[metric] > baseline[metric]) {
        failures.push({mode, action, n, law: 'retained growth', metric, value: counts[metric]});
      }
    }
  }
  return failures;
}
