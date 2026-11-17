import {test,expect} from 'bun:test';
import {replaceOnce} from './publish.mjs';
test('content hooks refuse absent and repeated anchors',()=>{
 expect(replaceOnce('one','one','two')).toBe('two');
 expect(()=>replaceOnce('absent','one','two')).toThrow();
 expect(()=>replaceOnce('one one','one','two')).toThrow();
});

import {conditionsOf,run} from './browser.mjs';
const conditions={widths:[320,390,768,1280],root_font_px:[16,53],directions:['ltr','rtl'],height:844};
test('conditions retain every fixed axis',()=>{
 expect(conditionsOf({conditions}).length).toBe(16);
 expect(()=>conditionsOf({conditions:{...conditions,widths:[390]}})).toThrow();
});
test('every failed publication is reported and no refused case is compared',async()=>{
 const failures=await run([{id:'first',conditions},{id:'second',conditions}],{publisher:()=>{throw Error('seeded publication refusal');}});
 expect(failures.readings.map(r=>r.conditions)).toEqual([0,0]);
 expect(failures.failures.filter(r=>r.failure==='seeded publication refusal').length).toBe(8);
 expect(failures.failures.some(r=>r.failure.includes('required 64'))).toBe(true);
});
