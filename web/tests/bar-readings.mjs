import { mkdirSync, mkdtempSync, readFileSync, renameSync, rmSync, writeFileSync } from 'node:fs';
import { dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { withLock } from '../../host/web/build-lock.mjs';

export const barPath = fileURLToPath(new URL('../../apps/web-fixture/bar.toml', import.meta.url));
export const readingsPath = fileURLToPath(new URL('../../apps/web-fixture/bar-readings.toml', import.meta.url));
export const inputKinds = ['keyboard-cold', 'pointer-cold', 'keyboard-warm', 'pointer-warm'];
export const loadMetrics = ['lcp', 'cls', 'parse_ms', 'evaluation_ms'];

export function readBar(path = barPath) {
  return Bun.TOML.parse(readFileSync(path, 'utf8'));
}

export function writeAtomically(path, content) {
  const target = path instanceof URL ? fileURLToPath(path) : resolve(path);
  const temporary = mkdtempSync(resolve(dirname(target), '.bar-write-'));
  try {
    const file = resolve(temporary, 'reading');
    writeFileSync(file, content);
    renameSync(file, target);
  } finally { rmSync(temporary, { recursive: true, force: true }); }
}

export function replaceReadingTables(path, replacements) {
  const lock = fileURLToPath(new URL('../../target/bar-readings.lock', import.meta.url));
  mkdirSync(dirname(lock), { recursive: true });
  withLock(lock, () => {
    const source = readFileSync(path, 'utf8');
    const pending = new Map(replacements);
    const header = /^\[\[?([\w.]+)\]\]?$/;
    const blocks = source.split(/(?=^\[\[?[\w.]+\]\]?$)/m);
    const next = blocks.map(block => {
      const name = header.exec(block.split('\n', 1)[0])?.[1];
      if (!replacements.has(name)) return block;
      const replacement = pending.get(name);
      pending.delete(name);
      return replacement === undefined ? '' : replacement.trimEnd() + '\n\n';
    });
    const result = [next.join('').trimEnd(), ...pending.values()].filter(Boolean).join('\n\n') + '\n';
    Bun.TOML.parse(result);
    if (result !== source) writeAtomically(path, result);
  });
}

function toml(value) {
  if (typeof value !== 'object') return JSON.stringify(value);
  if (Array.isArray(value)) return '[' + value.map(toml).join(', ') + ']';
  return '{ ' + Object.entries(value).map(([key, value]) => `${JSON.stringify(key)} = ${toml(value)}`).join(', ') + ' }';
}

function lines(record) {
  return Object.entries(record).map(([key, value]) => `${JSON.stringify(key)} = ${toml(value)}`);
}

const rounded = value => Math.round(value * 1000) / 1000;

function eventPhases(input) {
  const event = input.events.reduce((last, current) =>
    current.duration > last.duration || current.duration === last.duration && current.processingEnd > last.processingEnd
      ? current : last);
  return [rounded(event.processingEnd - event.processingStart),
    rounded(Math.max(0, event.timeStamp + event.duration - event.processingEnd))];
}

function labRow(row, retained) {
  const { route, profile, samples, repeats } = row;
  const record = { route, profile };
  for (const metric of loadMetrics) {
    record[metric] = { ...row[metric], samples: samples.map(sample => sample[metric]), ceiling: retained[metric].ceiling };
  }
  for (const kind of inputKinds.filter(kind => row[kind])) {
    const inputs = samples.map(sample => sample.interactions.find(input => input.kind === kind));
    const phases = inputs.map(eventPhases);
    record[kind] = { ...row[kind], samples: inputs.map(input => input.duration), ceiling: retained[kind].ceiling,
      event_counts: inputs.map(input => input.event_count), outcomes: inputs.map(input => input.outcome),
      processing_ms: phases.map(phase => phase[0]), presentation_wait_ms: phases.map(phase => phase[1]) };
  }
  record.repeat = {
    http_cache: repeats.map(reading => reading.second.cache),
    cache_lookup_ms: repeats.map(reading => reading.second.request_ms),
    network_requests: repeats.map(reading => reading.second.network_requests),
    transfer_bytes: repeats.map(reading => reading.second.transfer),
    bfcache: repeats.map(reading => reading.back.restored),
    persisted: repeats.map(reading => !!reading.back.persisted),
    browser_reasons: repeats.map(reading => (reading.back.cdp_reasons ?? []).map(item => item.reason).join(' ')),
    exact_owned_reasons: repeats.map(reading => reading.back.exact_owned_reasons.map(item => item.reason).join(' ')),
  };
  record.declared_checks = samples.map(sample => sample.declared_checks);
  record.route_code_requests = samples.map(sample => sample.code_requests.length);
  return ['[[reading]]', ...lines(record)].join('\n');
}

export function recordLab(path, receipt, revision) {
  if (receipt.failures.length) throw Error('Cannot record a lab run with failures');
  const previous = readBar(path);
  const { date, browser, os, hardware, build_digest, samples_per_route_profile, documents, code, app_closure, readings } = receipt;
  const meta = { ...previous.record, date, browser, os, hardware, build_digest, revision, samples_per_route_profile,
    byte_documents: documents.length, repeat_samples_per_route_profile: samples_per_route_profile,
    timing_margin: 'The driver uses retained timing ceilings and the paired mobile evaluation limits in bar.toml.',
    hourly_validation: `${readings.reduce((n, row) => n + row.samples.length, 0)} lab samples, ` +
      `${readings.reduce((n, row) => n + row.samples.reduce((sum, sample) => sum + sample.interactions.length, 0), 0)} input readings and ` +
      `${readings.reduce((n, row) => n + row.repeats.length, 0)} repeat/Back pairs pass the lab bar.`,
  };
  const bytes = ({ raw, brotli, script, script_brotli }) => ({ raw, brotli, script, script_brotli });
  const byteRows = ['[byte_reading]', 'app = ' + toml(bytes(app_closure)), 'documents = [',
    ...documents.map(row => '  ' + toml({ document: row.document, ...bytes(row) }) + ','), ']', 'code = [',
    ...code.map(row => '  ' + toml({ name: row.name, ...bytes(row) }) + ','), ']'].join('\n');
  const labRows = readings.map(row => {
    const retained = previous.reading.find(old => old.route === row.route && old.profile === row.profile);
    if (!retained) throw Error(`Declare ceilings for ${row.route}/${row.profile} before recording`);
    return labRow(row, retained);
  });
  replaceReadingTables(path, new Map([
    ['record', ['[record]', ...lines(meta)].join('\n')],
    ['reading', labRows.join('\n\n')],
    ['byte_reading', byteRows],
  ]));
}
