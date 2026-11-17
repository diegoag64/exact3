import seeds from './saves-seeds.json';
import awaited from './saves-awaited.json';
import {sample,sampleSeed} from './browser-sample.mjs';
export const mutateSeed=row=>Object.assign(s=>row.edits.reduce((s,e)=>{if(e.count!==undefined&&s.split(e.from).length-1!==e.count)throw Error('seed hook count: '+e.from);return s.replace(e.flags?new RegExp(e.from,e.flags):e.from,e.to);},s),{seed:row.name});
// All browser observations use the feed's comparison function.
export function savesTests({test,expect,compare,site}) {
  async function product(){return await(await fetch(`${site()}/saves-product`)).json();}
  const base=s=>s.case===''&&s.mode==='queue'&&s.continuation&&!s.trap&&!s.reverse&&s.outcomes.every(x=>x===200)&&!s.assign&&!s.deferred&&!s.gap&&!s.bound&&s.input===1&&!s.hide&&s.refresh===0;
  async function run(rows){const failures=[],start=performance.now(),before={...compare.timing};for(const scenario of rows){try{await compare({...scenario,kind:'saves'});if(awaited.includes(scenario.case))throw Error('awaited comparison unexpectedly passed');}catch(error){if(!awaited.includes(scenario.case)||String(error).includes('unexpectedly passed'))failures.push({name:scenario.name,error:String(error)});else console.info(`awaited ${scenario.case}: ${String(error)}`);}}console.info(`saves: ${rows.length} schedules in ${performance.now()-start} ms`);console.info(`saves timing ms: ${JSON.stringify(Object.fromEntries(Object.keys(before).map(k=>[k,Math.round(compare.timing[k]-before[k])])))}`);expect(failures).toEqual([]);}
  test('saves publication prerequisite',async()=>{await compare({...((await product()).find(base)),kind:'saves'});},30000);
  test('saves slow server recorder',async()=>{const scenario={...((await product()).find(base)),kind:'saves',slowRecorder:true};await expect(compare({...scenario,skipRecorder:true}),'reading before the server record must fail').rejects.toThrow();await compare(scenario);},30000);
  test('saves unhandled input',async()=>{await run((await product()).filter(s=>s.case==='unhandled-input'));},30000);
  test('saves pass6c shapes',async()=>{await run((await product()).filter(s=>['send-order','equal-record','equal-list','equal-option','equal-depth-0','equal-depth-1','equal-depth-2','equal-depth-3','unhandled-input','derive-stall','removed-row'].includes(s.case)||s.case.startsWith('composition')||s.case.startsWith('json-')));},120000);
  test.skipIf(!process.env.EXACT_WEB_SAVES_PRODUCT)('saves widened witnesses',async()=>{await run((await product()).filter(s=>s.case!==''));},120000);
  test.skipIf(!process.env.EXACT_WEB_SAVES_PRODUCT)('saves hourly seeded engine and web product',async()=>{const all=await product(),rows=sample(all.filter(s=>s.bound===0),256);console.info(`saves sample seed=${sampleSeed}: ${rows.length}/${all.length}`);await run(rows);},3600000);
  test('saves seeds mutate emitted behavior',async()=>{
    const rows=await product();for(const row of seeds.filter(s=>s.browser)){const {name,fixture}=row,mutate=mutateSeed(row);if(process.env.EXACT_WEB_SAVES_SEED&&process.env.EXACT_WEB_SAVES_SEED!==name)continue;const scenario={...rows.find(s=>s.case===fixture&&!s.automatic),kind:'saves'};await compare(scenario);mutate.seed=name;await expect(compare(scenario,mutate),name).rejects.toThrow();expect(mutate.applied,name).toBe(true);console.info(`saves seed refused: ${name}`);}
  },60000);
  test.skipIf(!process.env.EXACT_WEB_SAVES_PRODUCT)('saves hourly widened behavioral seeds',async()=>{
    const rows=await product();for(const row of seeds.filter(s=>!s.browser)){const scenario={...rows.find(s=>s.case===row.fixture&&s.automatic===!!row.automatic),kind:'saves'},mutate=mutateSeed(row);await compare(scenario);await expect(compare(scenario,mutate),row.name).rejects.toThrow();expect(mutate.applied,row.name).toBe(true);}
  },120000);

}
