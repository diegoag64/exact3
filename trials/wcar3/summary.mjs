import assert from 'node:assert/strict';

const path = process.argv[2];
if (!path) throw Error('Pass a JSON reading from run.mjs');
const receipt = await Bun.file(path).json();
assert.deepEqual(receipt.findings ?? [], [], 'browser findings');

function distribution(samples) {
  assert.ok(samples.length > 0 && samples.every(Number.isFinite));
  const sorted = samples.toSorted((a, b) => a - b);
  const percentile = fraction => +sorted[Math.ceil(fraction * sorted.length) - 1].toFixed(2);
  return { n: sorted.length, min: percentile(1 / sorted.length), p50: percentile(0.5),
    p75: percentile(0.75), p99: percentile(0.99), max: percentile(1) };
}

const summary = {
  details: receipt.details, variants: receipt.variants, refusals: receipt.refusals,
  deploy: receipt.deploy, history: receipt.history,
  bytes: Object.fromEntries(Object.entries(receipt.bytes).filter(([route]) => route.startsWith('/caltrain/'))
    .map(([route, artifacts]) => [route, {
      ...artifacts, total: Object.values(artifacts).reduce((sum, { raw, brotli }) =>
        ({ raw: sum.raw + raw, brotli: sum.brotli + brotli }), { raw: 0, brotli: 0 }),
    }])),
  profiles: {},
};
for (const [profile, modes] of Object.entries(receipt.timing)) {
  const selected = {};
  summary.profiles[profile] = selected;
  for (const [mode, rows] of Object.entries(modes)) {
    const competing = receipt.competing[profile][mode];
    const overlap = competing.filter(x => x.overlap);
    assert.ok(overlap.length >= Math.ceil(rows.length / 2), profile + '/' + mode + ' overlap floor');
    selected[mode] = {
      startup: Object.fromEntries(['cold', 'warm'].map(leg => [leg, Object.fromEntries(
        ['total', 'createdToAnswer', 'navigationToAnswer'].map(key => [key, distribution(rows.map(r => r[leg][key]))]),
      )])),
      calls: Object.fromEntries(Object.keys(rows[0].calls).map(name => {
        const samples = rows.flatMap(row => row.calls[name]);
        const { requestBytes, replyBytes } = samples[0];
        assert.ok(samples.every(sample => sample.requestBytes === requestBytes && sample.replyBytes === replyBytes));
        return [name, { requestBytes, replyBytes, ...Object.fromEntries(
          ['elapsed', 'codecIn', 'codecOut', 'codec'].map(k => [k, distribution(samples.map(x => x[k]))]),
        ) }];
      })),
      competing: {
        overlappingOffset: distribution(overlap.map(row => row.offset)),
        keyHandled: distribution(overlap.map(row => row.search.handled - row.search.key)),
        keyToFrame: distribution(overlap.map(row => row.driverToFrame)),
        longCompute: distribution(competing.map(row => row.longCompute)),
      },
    };
  }
  const failures = receipt.faults[profile];
  selected.pairedDemandDelta = Object.fromEntries(['cold', 'warm'].map(leg => [
    leg, distribution(modes.worker.map((row, i) => row[leg].total - modes.main[i][leg].total)),
  ]));
  selected.fault = {
    echo: distribution(failures.map(row => row.echo)),
    watchdog: distribution(failures.map(row => row.watchdog)),
    replacement: distribution(failures.map(row => row.replacement.total)),
    replacementCreated: distribution(failures.map(row => row.replacement.createdToAnswer)),
    replacementTransferBytes: 0, failedCalls: failures.map(({ ended, trapEnded }) => [ended, trapEnded]),
    growth: failures[0].growth, trap: failures[0].trap, oom: failures[0].oom,
  };
}
console.log(JSON.stringify(summary, null, 2));
