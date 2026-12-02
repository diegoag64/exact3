import {readFileSync} from 'node:fs';
import {isDeepStrictEqual} from 'node:util';

const rows = JSON.parse(readFileSync(process.argv[2], 'utf8'));
const normalize = x => [typeof x, Object.is(x, -0) ? '-0' : x];

function run(row) {
  if (row.script.refusal) return {refusal: row.script.refusal};
  const match = /^<script>([^]*?)<\/script>$/.exec(row.script.html);
  if (!match) throw new Error('expected one standalone script');
  // The control door asks whether the field is connected, enabled and as the document parsed it.
  const cold = row.fieldBefore ?? '';
  const field = {value: cold, defaultValue: cold, isConnected: true, matches: () => false, addEventListener() {}};
  const values = new Map(row.probes.map((id, index) => {
    const [type, value] = row.before[index];
    return [id, {firstChild: {data: type === 'number' && value === '-0' ? -0 : value}}];
  }));
  values.set(row.inputNode, field);
  const root = {isConnected: true, contains: () => true, querySelector: selector => values.get(+selector.match(/"([0-9]+)"/)[1])};
  const document = {currentScript: {parentElement: root}};
  const reasons = [];
  const observeError = message => {
    const finite = /^NonFiniteValue \{ name: (".*") \}$/.exec(message);
    reasons.push(finite ? {reason: 'NonFiniteValue', name: JSON.parse(finite[1])} : {reason: message});
    return new Error(message);
  };
  new Function('document', 'Error', match[1])(document, observeError);
  field.value = row.input ?? 'a'.repeat(row.inputLen);
  field.oninput({target: field, stopPropagation() {}});
  return {
    values: row.probes.map(id => normalize(values.get(id).firstChild.data)),
    field: row.fieldWant === null ? null : field.value,
    reasons
  };
}

const started = performance.now();
let emitted = 0;
let differences = 0;
const smallest = new Map();
const refusals = rows.filter(row => row.runnerRefusal).length;
for (const row of rows) {
  let found;
  try {
    found = run(row);
    if (found.values) emitted++;
  } catch (error) {
    found = {exception: String(error)};
  }
  if (isDeepStrictEqual(found.values, row.want) && found.field === row.fieldWant
      && isDeepStrictEqual(found.reasons, row.reason ? [row.reason] : [])) continue;
  differences++;
  const previous = smallest.get(row.kind);
  if (!previous || row.code.length < previous.code.length) {
    const {i, kind, code, inputLen, want, fieldWant, runnerRefusal} = row;
    smallest.set(kind, {i, kind, code, inputLen, want, fieldWant, runnerRefusal, found});
  }
}
console.log(`${rows.length} bodies, ${emitted} evaluated in JavaScript, ${refusals} runner refusals, ${differences} differences, ${Math.round(performance.now() - started)} ms in JavaScript`);
for (const example of smallest.values()) console.error(JSON.stringify(example));
if (rows.length < 2000 || emitted !== rows.length || refusals === 0 || differences !== 0) process.exitCode = 1;
