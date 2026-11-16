import assert from 'node:assert/strict';
const normalized = value => JSON.parse(JSON.stringify(value, (_, v) =>
  v && typeof v === 'object' && !Array.isArray(v)
    ? Object.fromEntries(Object.entries(v).sort(([a], [b]) => a.localeCompare(b))) : v));
// Feed, saves and routes use this one record comparison in both carriers.
// A route record additionally contains url, address, historyAdded, allText,
// title, focus, scroll, requests and aborts. No field is projected away here.
// A disagreement names what differs: the record's differing fields, or `what` for a single value.
export function compareFrame(actual, expected, label, what) {
  const a=normalized(actual),e=normalized(expected);
  try { assert.deepEqual(a, e, label); }
  catch(error){error.comparison=true;error.message=label;
    const object=v=>v&&typeof v==='object'&&!Array.isArray(v);
    error.fields=what??(object(a)&&object(e)?[...new Set([...Object.keys(a),...Object.keys(e)])].filter(k=>JSON.stringify(a[k])!==JSON.stringify(e[k])).sort().join(','):'value');
    error.reason=error.checkpoint===undefined?error.fields:`checkpoint ${error.checkpoint}: ${error.fields}`;throw error;}
}
// A carrier names the checkpoint, so a listed disagreement reads the same in every carrier.
export function at(checkpoint,error){if(error.comparison){error.checkpoint=checkpoint;error.reason=`checkpoint ${checkpoint}: ${error.fields}`;}return error;}
// Only a record disagreement can be awaited; reference and carrier errors escape.
export async function comparisons(rows, run, awaited=[]) {
  const failures=[],seen=new Set();let frames=0;
  for(const row of rows){const key=row.name;seen.add(key);const waiting=awaited.find(w=>w.check===key);let disagreement;
    try{frames+=await run(row);}catch(error){if(!error.comparison)failures.push(`${key}: ${error.stack||error}`);else disagreement=error;}
    if(waiting){if(!disagreement||disagreement.message!==waiting.reason&&disagreement.reason!==waiting.reason)failures.push(`${key}: awaited disagreement changed or passed: ${disagreement?.reason??'passed'}`);}
    else if(disagreement)failures.push(`${key}: ${disagreement.message}: ${disagreement.reason}: actual=${JSON.stringify(disagreement.actual)} expected=${JSON.stringify(disagreement.expected)}`);
  }
  for(const row of awaited)if(!seen.has(row.check))failures.push(`${row.check}: stale awaited disagreement`);
  assert.deepEqual(failures,[]);return frames;
}
