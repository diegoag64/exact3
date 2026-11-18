import { identical, once, shortest } from '../support/differential.mjs';
import { compare } from './compare.mjs';
import { modes, schedules } from './generate.mjs';

const faults = [
  {
    name:'scope pruning parses an empty derive key',
    mutate: html => once(html,
      'for(const key of old.entries)if(!within(path(path(key)),cachePaths))',
      "for(const key of old.entries)if(!within((key.startsWith('d|')&&JSON.parse(path(path(key))),path(path(key))),cachePaths))"),
    cause:'refused accepted turn',
    matches:(row,before,after) => /Unexpected end of JSON input/.test(row.actual)
      && after.exceptions === before.exceptions + 1 && identical(after.state,before.state),
  },
  {
    name:'section cache omits the query slot',
    mutate: html => once(html,
      /kept\('n\d+',k,\[(?:(?:items\[\d+\]|s\d+|hostStyles),)*s1\],\(\)=>\(\{tag:'section',key:'n\d+'\+k,attrs:\{'data-testid':"section-search"/,
      match => once(match, ',s1]', ']')),
    cause:'search section membership',
    matches:(row,before) => row.expected.length === 4 && row.actual.length === 8
      && identical(row.actual,before.sections['section-search']),
  },
  {
    name:'navigation frame cache omits the selected route',
    mutate: html => once(html, /('aria-label':kept\("binding:\d+",k,)\[routeTop\(\)\?\.\[1\]\]/,'$1[]'),
    cause:'navigation frame binding',
    matches:row => row.expected.frame?.['aria-label'] === 'other' && row.actual.frame?.['aria-label'] === 'home',
  },
];

export function seedJobs(fixtures) {
  const f = fixtures.find(f=>f.tabs === 2 && f.rows === 8 && !f.retired);
  if (!f) throw Error('The seeded faults need a covered two-tab fixture');
  const trials = [...schedules(f,0)].filter(s=>['single:type','single:refuse','single:tab-other','scope:other'].includes(s.seed));
  return modes.flatMap(mode=>trials.flatMap(trial=>[
    {...trial,fixture:f.id,mode,instrument:true,diagnosticTrial:true},
    ...faults.map(({name,mutate})=>({...trial,scenario:trial.seed,seed:`${name}/${trial.seed}`,
      fault:name,fixture:f.id,mode,instrument:true,diagnosticTrial:true,mutate})),
  ]));
}

export function verifySeeds(traces, answers) {
  const evidence = [];
  const clean = new Map();
  const differences = traces.map((trace,i)=>{
    const rows = trace.diagnosticTrial ? [...compare(trace,answers[i])] : [];
    if (trace.diagnosticTrial && !trace.fault) clean.set(`${trace.mode}/${trace.seed}`, rows);
    return rows;
  });
  for (const {name,cause,matches} of faults) for (const mode of modes) {
    const candidates = traces.flatMap((trace,i)=>{
      if (trace.fault !== name || trace.mode !== mode || trace.errors.length) return [];
      const controls = clean.get(`${mode}/${trace.scenario}`);
      if (!controls || controls.some(row=>row.cause === cause)) return [];
      return differences[i].filter(row=>row.cause === cause
        && matches(row,trace.frames[row.step-1],trace.frames[row.step]));
    });
    const first = candidates.reduce((best,row)=>!best || row.step < best.step ? row : best,null);
    if (!first) {
      evidence.push({name,mode,cause,problem:`${mode}: seed "${name}" did not fail as "${cause}"`});
      continue;
    }
    evidence.push({name,mode,cause,step:first.step,prefix:first.prefix,expected:first.expected,actual:first.actual});
  }
  const probe = shortest([...clean.values()].flat());
  if (probe.length) evidence.push(...probe.map(row=>({...row,problem:`Clean diagnostic page disagrees on ${row.cause} at ${row.seed}`})));
  return evidence;
}
