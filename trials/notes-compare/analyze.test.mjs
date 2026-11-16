import {test,expect} from 'bun:test';
import {spread,validate,blocking} from './analyze.mjs';
test('spread retains the full range and middle pair',()=>{expect(spread([8,1,3,2])).toEqual({median:2.5,min:1,max:8,n:4});expect(()=>spread([NaN])).toThrow()});
const fixtures=()=>['exact2','exact3'].flatMap(side=>['fast','slow'].flatMap(profile=>['/','/notes/2'].flatMap(route=>Array.from({length:15},(_,repeat)=>({side,profile,route,repeat,fcp:1,lcp:1,content:1,tbt:0,longTasks:0,cls:0,scriptEvaluationMs:0,errors:[]})))));
test('the acceptance path refuses a dropped repetition and a missing paint',()=>{const rows=fixtures();expect(validate(rows,'loads')).toEqual([]);rows.pop();rows[0].fcp=null;expect(validate(rows,'loads')).toEqual(['exact2 fast fcp: missing reading','exact3 slow /notes/2: 14/15'])});
test('the acceptance path refuses a runtime error',()=>{const rows=fixtures();rows[0].errors=['seeded runtime failure'];expect(validate(rows,'loads')).toEqual(['exact2 fast 0: seeded runtime failure'])});
test('blocking excludes tasks before first contentful paint and after the observation window',()=>{const tasks=[{startTime:40,duration:90},{startTime:100,duration:70},{startTime:300,duration:80}];expect(blocking(tasks,90,250)).toBe(20);expect(blocking(tasks,0,250)).toBe(60)});
